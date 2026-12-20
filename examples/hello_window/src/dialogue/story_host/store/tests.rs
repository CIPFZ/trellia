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

#[cfg(any(unix, windows))]
#[test]
fn p4_slot_lock_releases_despite_duplicate_handle() {
    let scratch = Scratch::new();
    let dir = &scratch.0;
    let held = lock(dir).unwrap();
    // 同进程内复制的句柄不负责持锁，只有 held 负责释放这次独占。
    let duplicate = held.file.try_clone().unwrap();
    assert_eq!(lock(dir).unwrap_err(), Error::Busy);
    drop(held);
    let fresh = lock(dir).expect("短锁释放后应能立即重开");
    drop(duplicate);
    assert_eq!(lock(dir).unwrap_err(), Error::Busy);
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
    use io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem, StorageFull, TimedOut, Unsupported};
    for (kind, permanent) in [
        (Unsupported, true),
        (ReadOnlyFilesystem, true),
        (PermissionDenied, true),
        (StorageFull, false),
        (TimedOut, false),
    ] {
        let scratch = Scratch::new();
        let (store, before) = Store::open(&scratch.0).unwrap();
        let worker = store.clone();
        // 临时名已消失，清理无法确认。检查上层只收到 Cleanup 时槽仍记住禁写。
        let mut temp = Temp {
            store: &worker,
            path: scratch.0.join(temporary(1)),
            key: worker.key,
            armed: true,
        };
        let failure = write_error(kind.into());
        assert_eq!(
            failure,
            if permanent {
                Error::ReadOnly
            } else {
                Error::Unavailable
            }
        );
        assert_eq!(temp.finish(Err(failure)), Err(Error::Cleanup));
        assert_eq!(
            store.scan().unwrap().writable,
            before.writable && !permanent
        );
        assert!(!scratch.0.join(LOCK).exists());
    }
}
