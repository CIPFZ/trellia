use super::*;
use std::process::Command;
use trellia::story::Session;

struct Scratch(PathBuf);

fn scratch_path(id: &str) -> PathBuf {
    let root = std::env::temp_dir();
    // macOS 的系统临时目录可能通过 /var 链接。只解析测试根目录。
    #[cfg(unix)]
    let root = root.canonicalize().unwrap();
    root.join(format!("trellia-fog-{id}"))
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, SeqCst));
        let path = scratch_path(&id);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn progress() -> (Arc<Chapter>, Snapshot) {
    let chapter = Arc::new(Chapter::from_ron(super::super::FOG).unwrap());
    let (session, _) = Session::start(chapter.clone()).unwrap();
    (chapter, session.snapshot())
}

#[test]
fn p2_publish_only_after_authorization_and_verify_bytes() {
    let scratch = Scratch::new();
    let dir = &scratch.0;
    let (chapter, snap) = progress();
    let (store, empty) = Store::open(dir).unwrap();
    assert!(fs::read_dir(dir).unwrap().next().is_none());
    if !empty.writable {
        assert_eq!(
            store
                .save(&chapter, &snap, &empty, &Permit::default())
                .unwrap_err(),
            Error::ReadOnly
        );
        assert!(!dir.join(LOCK).exists());
        return;
    }
    let permit = Permit::default();
    assert!(permit.clone().cancel());
    assert_eq!(
        store.save(&chapter, &snap, &empty, &permit).unwrap_err(),
        Error::Cancelled
    );
    assert!(store.scan().unwrap().generations.is_empty());
    assert!(!dir.join(LOCK).exists());
    assert_eq!(permit.publishing(), None);
    let permit = Permit::default();
    let saved = store.save(&chapter, &snap, &empty, &permit).unwrap();
    assert!(!permit.cancel());
    assert_eq!(permit.publishing(), Some(1));
    assert_eq!(saved.generation, 1);
    assert!(saved.writable && !saved.temp_left);
    assert_eq!(saved.listing, store.scan().unwrap());
    assert_eq!(
        fs::read(dir.join(formal(1))).unwrap(),
        snap.encode().unwrap()
    );
    let bad = Chapter::from_ron(
        std::str::from_utf8(super::super::FOG)
            .unwrap()
            .replace("river", "other")
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        store
            .save(&bad, &snap, &saved.listing, &Permit::default())
            .unwrap_err(),
        Error::Invalid
    );
    assert_eq!(store.scan().unwrap(), saved.listing);
    assert_eq!(
        fs::read(dir.join(formal(1))).unwrap(),
        snap.encode().unwrap()
    );
}

#[test]
fn p3_budget_names_links_and_corrupt_head() {
    let scratch = Scratch::new();
    let dir = &scratch.0;
    let (chapter, snap) = progress();
    assert!(Store::open(Path::new("relative")).is_err());
    assert!(Store::open(&dir.join("..")).is_err());
    assert!(Store::open(dir.ancestors().last().unwrap()).is_err());
    for name in [
        formal(0),
        temporary(0),
        "fog-v1-g1.ron".into(),
        "fog-v1-g18446744073709551616.ron".into(),
        "foreign".into(),
        LOCK.into(),
    ] {
        let bad = Scratch::new();
        fs::write(bad.0.join(&name), b"foreign").unwrap();
        assert!(Store::open(&bad.0).is_err());
        assert_eq!(fs::read(bad.0.join(name)).unwrap(), b"foreign");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let bad = Scratch::new();
        symlink(dir, bad.0.join(formal(1))).unwrap();
        assert!(Store::open(&bad.0).is_err());
        assert!(Store::open(&bad.0.join(formal(1))).is_err());
    }
    let bytes = snap.encode().unwrap();
    fs::write(dir.join(formal(99)), vec![0; LIMIT + 2]).unwrap();
    fs::write(dir.join(formal(7)), &bytes).unwrap();
    fs::write(dir.join(temporary(1)), &bytes).unwrap();
    let (store, idx) = Store::open(dir).unwrap();
    assert_eq!(idx.generations, [99, 7]);
    assert_eq!(store.load(&chapter, 99).unwrap_err(), Error::Invalid);
    assert!(store.load(&chapter, 1).is_err());
    assert_eq!(store.load(&chapter, 7).unwrap().encode().unwrap(), bytes);
    for n in 2..=16 {
        fs::write(dir.join(temporary(n)), []).unwrap();
    }
    let full = store.scan().unwrap();
    assert!(full.full && !full.writable);
    assert_eq!(
        store
            .save(&chapter, &snap, &full, &Permit::default())
            .unwrap_err(),
        Error::ReadOnly
    );
    assert!(!dir.join(LOCK).exists());
    for n in 8..70 {
        fs::write(dir.join(formal(n)), []).unwrap();
    }
    fs::write(dir.join(LOCK), []).unwrap();
    assert_eq!(store.scan().unwrap().generations.len(), 64);
    fs::write(dir.join(formal(70)), []).unwrap();
    assert!(store.scan().is_err());
    let max = Scratch::new();
    fs::write(max.0.join(formal(u64::MAX)), &bytes).unwrap();
    let (store, idx) = Store::open(&max.0).unwrap();
    assert!(idx.full && !idx.writable);
    assert_eq!(
        store.load(&chapter, idx.head()).unwrap().encode().unwrap(),
        bytes
    );
}

fn lock(dir: &Path) -> Result<Lease> {
    Directory::open(dir)
        .map_err(fault)?
        .try_lock(&name(LOCK)?, LockMode::OpenOrCreate)
        .map_err(fault)
}

#[cfg(any(unix, windows))]
#[test]
fn p4_slot_lock_releases_despite_duplicate_handle() {
    let scratch = Scratch::new();
    let dir = &scratch.0;
    let (store, listing) = Store::open(dir).unwrap();
    let (held, auth, _) = store.acquire(&listing).unwrap();
    // 这里复制额外的读写授权句柄。真正的锁句柄副本由 trellia-storage
    // 的 b5_duplicates_do_not_own_exclusion 直接验证。
    let duplicate = auth.try_clone().unwrap();
    drop(auth);
    assert!(matches!(lock(dir), Err(Error::Busy)));
    drop(held);
    let fresh = lock(dir).expect("短锁释放后应能立即重开");
    drop(duplicate);
    assert!(matches!(lock(dir), Err(Error::Busy)));
    drop(fresh);
    assert!(lock(dir).is_ok());
}

#[test]
fn p4_process_lock_crash_conflict_and_restart() {
    let (chapter, snap) = progress();
    const CHILD: &str = "TRELLIA_TEST_FOG_WRITER";
    if let Ok(mode) = std::env::var(CHILD) {
        let path = std::env::current_dir().unwrap();
        let id = path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("trellia-fog-")
            .unwrap();
        assert!(id.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
        assert_eq!(path, scratch_path(id));
        let (store, index) = Store::open(&path).unwrap();
        match mode.as_str() {
            "blocked" => assert_eq!(
                store
                    .save(&chapter, &snap, &index, &Permit::default())
                    .unwrap_err(),
                Error::Busy
            ),
            "crash" => {
                let _held = lock(&path).unwrap();
                std::process::exit(42)
            }
            "save" => {
                assert_eq!(
                    store
                        .save(&chapter, &snap, &index, &Permit::default())
                        .unwrap()
                        .generation,
                    1
                );
            }
            "restart" => {
                assert_eq!(index.generations, [1]);
                let loaded = store.load(&chapter, index.head()).unwrap();
                assert_eq!(loaded.encode().unwrap(), snap.encode().unwrap());
                let _ = Session::resume(chapter, &loaded).unwrap();
            }
            _ => unreachable!(),
        }
        std::process::exit(43);
    }
    let scratch = Scratch::new();
    let path = &scratch.0;
    let (store, index) = Store::open(path).unwrap();
    if !index.writable {
        assert!(!path.join(LOCK).exists());
        return;
    }
    let child = |mode: &str, code| {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    module_path!(),
                    "::p4_process_lock_crash_conflict_and_restart"
                )
                .split_once("::")
                .unwrap()
                .1,
            ])
            .env(CHILD, mode)
            .current_dir(path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{mode} {output:?}");
    };
    let held = lock(path).unwrap();
    child("blocked", 43);
    drop(held);
    child("crash", 42);
    child("save", 43);
    assert_eq!(
        store
            .save(&chapter, &snap, &index, &Permit::default())
            .unwrap_err(),
        Error::Conflict
    );
    child("restart", 43);
}

#[test]
fn p6_shared_read_only_state_keeps_old_generation_readable() {
    let scratch = Scratch::new();
    let (chapter, snap) = progress();
    fs::write(scratch.0.join(formal(3)), snap.encode().unwrap()).unwrap();
    let (store, observed) = Store::open(&scratch.0).unwrap();
    store.clone().disable();
    assert!(!store.scan().unwrap().writable);
    assert_eq!(
        store
            .save(&chapter, &snap, &observed, &Permit::default())
            .unwrap_err(),
        Error::ReadOnly
    );
    assert!(!scratch.0.join(LOCK).exists());
    assert_eq!(
        store.load(&chapter, 3).unwrap().encode().unwrap(),
        snap.encode().unwrap()
    );
}

#[test]
fn p3_directory_changes_before_first_lock_never_create_a_lock() {
    let (chapter, snap) = progress();
    for count in [0, 1, GENERATIONS] {
        let dir = Scratch::new();
        let (store, observed) = Store::open(&dir.0).unwrap();
        if count == 0 {
            fs::write(dir.0.join("unknown"), b"foreign").unwrap();
        } else {
            for n in 1..=count {
                fs::write(dir.0.join(formal(n as u64)), []).unwrap();
            }
        }
        assert!(
            store
                .save(&chapter, &snap, &observed, &Permit::default())
                .is_err()
        );
        assert!(!dir.0.join(LOCK).exists());
    }
}

#[test]
fn p6_cleanup_warning_does_not_restore_missing_write_capability() {
    for error in [
        Error::ReadOnly,
        Error::Unavailable,
        Error::Cancelled,
        Error::Unconfirmed(5),
    ] {
        let scratch = Scratch::new();
        let (store, _) = Store::open(&scratch.0).unwrap();
        let worker = store.clone();
        let result = worker.finish(Err(cleanup_error(error, Cleanup::Retained)));
        assert_eq!(
            result.unwrap_err(),
            if error == Error::Unconfirmed(5) {
                Error::UnconfirmedCleanup(5)
            } else {
                Error::Cleanup
            }
        );
        assert!(!store.scan().unwrap().writable);
        assert!(!scratch.0.join(LOCK).exists());
    }
}

#[test]
fn p3_reject_same_bytes_replacement_of_every_reviewed_object() {
    let (chapter, snap) = progress();
    for target in [formal(1), temporary(2), LOCK.to_owned()] {
        let scratch = Scratch::new();
        let spare = Scratch::new();
        let path = scratch.0.join(&target);
        let contents = if target == LOCK {
            vec![]
        } else {
            snap.encode().unwrap()
        };
        fs::write(&path, &contents).unwrap();
        let (store, seen) = Store::open(&scratch.0).unwrap();
        if !seen.writable {
            continue;
        }
        fs::rename(&path, spare.0.join("before")).unwrap();
        fs::write(&path, &contents).unwrap();
        let permit = Permit::default();
        assert_eq!(
            store.save(&chapter, &snap, &seen, &permit).unwrap_err(),
            Error::Conflict
        );
        assert_eq!(permit.publishing(), None);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        assert_eq!(fs::read(path).unwrap(), contents);
    }
}

#[test]
fn p6_extra_lock_link_stops_writes_but_data_alias_is_readable() {
    let scratch = Scratch::new();
    let spare = Scratch::new();
    let (chapter, snap) = progress();
    let bytes = snap.encode().unwrap();
    let dir = &scratch.0;
    fs::write(dir.join(formal(1)), &bytes).unwrap();
    fs::hard_link(dir.join(formal(1)), dir.join(temporary(2))).unwrap();
    let (_, first) = Store::open(dir).unwrap();
    fs::write(dir.join(LOCK), []).unwrap();
    fs::hard_link(dir.join(LOCK), spare.0.join("alias")).unwrap();
    let (store, index) = Store::open(dir).unwrap();
    assert!(!index.writable);
    assert_eq!(store.load(&chapter, 1).unwrap().encode().unwrap(), bytes);
    fs::remove_file(spare.0.join("alias")).unwrap();
    assert!(!store.scan().unwrap().writable);
    let (reopened, fresh) = Store::open(dir).unwrap();
    assert_eq!(fresh.writable, first.writable);
    if fresh.writable {
        assert_eq!(
            reopened
                .save(&chapter, &snap, &fresh, &Permit::default())
                .unwrap()
                .generation,
            2
        );
        assert_eq!(fs::read(dir.join(temporary(2))).unwrap(), bytes);
    }
}

#[test]
fn p2_cancellation_while_holding_lease_aborts_private_temp_only() {
    let scratch = Scratch::new();
    let (chapter, snap) = progress();
    let dir = &scratch.0;
    fs::write(dir.join(temporary(1)), b"prior").unwrap();
    let (store, before) = Store::open(dir).unwrap();
    if !before.writable {
        return;
    }
    let (mut lease, auth, mark) = store.acquire(&before).unwrap();
    let permit = Permit::default();
    assert!(permit.cancel());
    let result = store.publish(
        &chapter,
        snap.encode().unwrap(),
        &before,
        &permit,
        (&mut lease, auth, mark),
    );
    assert_eq!(result.unwrap_err(), Error::Cancelled);
    assert_eq!(permit.publishing(), None);
    assert!(lease.check().is_ok());
    assert_eq!(fs::read(dir.join(temporary(1))).unwrap(), b"prior");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    assert!(!dir.join(formal(1)).exists());
}

#[test]
fn p3_last_available_names_are_writable_exactly_once() {
    let scratch = Scratch::new();
    let (chapter, snap) = progress();
    for i in 1..GENERATIONS {
        fs::write(scratch.0.join(formal(i as u64)), b"old").unwrap();
    }
    for i in 1..TEMPORARIES {
        fs::write(scratch.0.join(temporary(i as u64)), b"old").unwrap();
    }
    let (store, before) = Store::open(&scratch.0).unwrap();
    assert_eq!(before.remaining(), (1, 1));
    if !before.writable {
        return;
    }
    let saved = store
        .save(&chapter, &snap, &before, &Permit::default())
        .unwrap();
    assert_eq!(saved.generation, 64);
    assert!(saved.listing.full && !saved.writable && !saved.temp_left);
    assert_eq!(saved.listing.remaining(), (0, 1));
    assert_eq!(store.scan().unwrap(), saved.listing);
    assert_eq!(
        store.load(&chapter, 64).unwrap().encode().unwrap(),
        snap.encode().unwrap()
    );
    assert_eq!(
        store
            .save(&chapter, &snap, &saved.listing, &Permit::default())
            .unwrap_err(),
        Error::ReadOnly
    );
}

#[test]
fn p6_confirmed_save_with_cleanup_warning_stops_this_access() {
    let scratch = Scratch::new();
    let (store, before) = Store::open(&scratch.0).unwrap();
    if !before.writable {
        return;
    }
    let worker = store.clone();
    // 这里只验证回执到访问状态的转换，双名清理故障由存储库另测。
    let result = worker
        .finish(Ok(Saved {
            generation: 1,
            temp_left: true,
            writable: true,
            listing: before,
        }))
        .unwrap();
    assert_eq!(result.generation, 1);
    assert!(result.temp_left && !result.writable && !result.listing.writable);
    assert!(!store.scan().unwrap().writable);
    assert!(Store::open(&scratch.0).unwrap().1.writable);
}
