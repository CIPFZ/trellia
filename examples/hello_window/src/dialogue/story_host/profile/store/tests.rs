//! UC-86。所有读写只涉及本用例独占的临时目录。
use super::*;
use std::{collections::BTreeSet, fs};
use trellia::story::{Action, Reading, Session, Snapshot};
mod faults;
mod process;
mod reachability;

struct Sandbox(PathBuf);
impl std::ops::Deref for Sandbox {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn sandbox(label: &str) -> Sandbox {
    let root = std::env::temp_dir();
    #[cfg(unix)]
    let root = fs::canonicalize(root).unwrap();
    for i in 0..128 {
        let p = root.join(format!("profile-{label}-{}-{i}", std::process::id()));
        if fs::create_dir(&p).is_ok() {
            return Sandbox(p);
        }
    }
    panic!("无法创建专用测试目录")
}
fn fixture() -> (Arc<Chapter>, Vec<u8>) {
    let ch = Arc::new(Chapter::from_ron(super::super::super::FOG).unwrap());
    let b = Session::start(ch.clone())
        .unwrap()
        .0
        .snapshot()
        .encode()
        .unwrap();
    (ch, b)
}
fn create(path: &Path, ch: Arc<Chapter>, bytes: Vec<u8>) -> Result<(Store, State)> {
    let empty = inspect(path)?.ok_or(Error::Conflict)?;
    let permit = empty.permit();
    Store::create(empty, ch, bytes, &permit)
}
#[test]
fn l1_cancel_and_directory_swap_before_creation_write_nothing() {
    let root = sandbox("start");
    let path = root.join("new");
    fs::create_dir(&path).unwrap();
    let (ch, b) = fixture();
    let empty = inspect(&path).unwrap().unwrap();
    let permit = empty.permit();
    assert!(permit.cancel());
    assert_eq!(
        Store::create(empty, ch.clone(), b.clone(), &permit).unwrap_err(),
        Error::Cancelled
    );
    assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    let empty = inspect(&path).unwrap().unwrap();
    let permit = empty.permit();
    let old = root.join("old");
    match fs::rename(&path, &old) {
        Ok(()) => {
            fs::create_dir(&path).unwrap();
            assert_eq!(
                Store::create(empty, ch, b, &permit).unwrap_err(),
                Error::Conflict
            );
            assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
        }
        Err(e) => assert!(
            cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)),
            "{e}"
        ),
    }
    assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
}
fn session(ch: &Arc<Chapter>, s: &State) -> Session {
    Session::resume(ch.clone(), &Snapshot::decode(ch, &s.current).unwrap()).unwrap()
}
fn name(ch: &Arc<Chapter>, s: &State) -> String {
    session(ch, s).view().point().node().to_string()
}
fn action(ch: &Arc<Chapter>, old: &State, restart: bool) -> State {
    let mut s = session(ch, old);
    let node = s.view().point().node().to_owned();
    let kind = if restart {
        s = Session::start(ch.clone()).unwrap().0;
        Kind::Restart
    } else {
        let a = match node.as_str() {
            "C1" => Action::Choose("light".into()),
            "C2" => Action::Choose("signal".into()),
            _ => Action::Advance,
        };
        let ticket = s.view().ticket();
        let seen = BTreeSet::new();
        let c = s
            .apply(
                &ticket,
                a,
                &Reading {
                    language: "zh",
                    variant: "",
                    seen: &seen,
                },
            )
            .unwrap();
        if node == "S5" {
            assert_eq!(c.stop, trellia::story::Stop::End);
            assert_eq!(c.events, [trellia::story::Event::Ending("E1".into())]);
            assert_eq!(c.read.unwrap().line, "S5");
            Kind::Confirm
        } else {
            Kind::Step
        }
    };
    old.next(kind, s.snapshot().encode().unwrap()).unwrap()
}
#[test]
fn unowned_temporary_is_never_deleted() {
    let (ch, b) = fixture();
    let mut erased = Vec::new();
    for case in [
        "unknown",
        "different_player",
        "half",
        "fake_link",
        "foreign_link",
    ] {
        let p = sandbox(case);
        let (store, first) = create(&p, ch.clone(), b.clone()).unwrap();
        drop(store);
        let mut candidate = action(&ch, &first, false);
        let tmp = p.join(TEMP);
        let external = sandbox("external");
        match case {
            "unknown" => fs::write(&tmp, b"unowned bytes").unwrap(),
            "different_player" => {
                candidate.player = !candidate.player;
                fs::write(&tmp, candidate.encode().unwrap()).unwrap();
            }
            "half" => fs::write(&tmp, &candidate.encode().unwrap()[..55]).unwrap(),
            "fake_link" => fs::hard_link(p.join(ANCHOR), &tmp).unwrap(),
            _ => {
                let foreign = external.join("other");
                fs::write(&foreign, candidate.encode().unwrap()).unwrap();
                fs::hard_link(&foreign, &tmp).unwrap();
            }
        }
        let initial = fs::read(&tmp).unwrap();
        if let Ok((mut store, recovered)) = Store::open(&p, ch.clone()) {
            assert_eq!(first, recovered);
            let _ = store.maintain();
            if store.writable() || fs::read(&tmp).ok() != Some(initial) {
                erased.push(case);
            }
        } else {
            assert_eq!(case, "fake_link");
        }
    }
    assert!(erased.is_empty(), "unowned temp not guarded: {erased:?}");
}
#[test]
fn only_current_link_or_valid_next_can_be_cleaned() {
    let (ch, b) = fixture();
    let dir = sandbox("link");
    let (mut s, first) = create(&dir, ch.clone(), b).unwrap();
    let second = action(&ch, &first, false);
    s.commit(&first, &second, &Permit::new(&s.lock)).unwrap();
    drop(s);
    let tmp = dir.join(TEMP);
    fs::hard_link(dir.join("profile.1"), &tmp).unwrap();
    let (mut s, read) = Store::open(&dir, ch.clone()).unwrap();
    assert_eq!(read, second);
    assert!(!s.writable());
    assert_eq!(s.maintain(), Err(Error::ReadOnly));
    assert_eq!(fs::read(&tmp).unwrap(), first.encode().unwrap());
    drop(s);
    // The following unlink belongs to our test fixture only.
    fs::remove_file(&tmp).unwrap();
    fs::hard_link(dir.join("profile.2"), &tmp).unwrap();
    let (mut s, _) = Store::open(&dir, ch.clone()).unwrap();
    assert!(s.writable());
    s.maintain().unwrap();
    assert!(!tmp.exists());
    assert_eq!(s.verify().unwrap(), second);
    drop(s);
    fs::write(&tmp, action(&ch, &second, false).encode().unwrap()).unwrap();
    let (mut s, _) = Store::open(&dir, ch).unwrap();
    s.maintain().unwrap();
    assert!(!tmp.exists());
    assert_eq!(s.verify().unwrap(), second);
}

#[test]
fn l5_permit_revocation_and_old_access_same_version() {
    let (ch, b) = fixture();
    let p = sandbox("permit");
    let (mut s, first) = create(&p, ch.clone(), b).unwrap();
    assert_eq!(
        s.lease().usage(),
        (first.encode().unwrap().len() as u64 + 40, 2, 3)
    );
    let stale = Permit::new(&s.lock);
    let veto = Permit::new(&s.lock);
    let new = action(&ch, &first, false);
    assert!(veto.cancel());
    assert_eq!(s.commit(&first, &new, &veto), Err(Error::Cancelled));
    assert!(!veto.publishing());
    assert_eq!(s.verify().unwrap(), first);
    drop(s);
    let (mut s, still_first) = Store::open(&p, ch).unwrap();
    assert_eq!(first, still_first);
    assert_eq!(s.commit(&first, &new, &stale), Err(Error::Cancelled));
    let token = Permit::new(&s.lock);
    assert_eq!(s.commit(&first, &new, &token), Ok(()));
    assert!(token.publishing());
    assert!(!token.cancel());
    assert_eq!(s.commit(&first, &new, &token), Err(Error::Conflict));
    assert_eq!(s.verify().unwrap(), new);
}

#[test]
fn reject_damaged_newest_gap_and_isolated_noninitial() {
    let (ch, b) = fixture();
    for failure in [
        "bit",
        "short",
        "wrong-slot",
        "missing-new",
        "v-gap",
        "malformed-source",
        "too-large",
        "seventh",
        "n-drop",
        "anchor",
    ] {
        let p = sandbox(failure);
        let (mut s, mut state) = create(&p, ch.clone(), b.clone()).unwrap();
        for _ in 0..3 {
            let next = action(&ch, &state, false);
            s.commit(&state, &next, &Permit::new(&s.lock)).unwrap();
            state = next;
        }
        drop(s);
        let latest = p.join("profile.1");
        let stable = p.join("profile.0");
        let mut raw = fs::read(&latest).unwrap();
        let older = fs::read(&stable).unwrap();
        match failure {
            "bit" => {
                raw[90] ^= 2;
                fs::write(&latest, raw).unwrap();
            }
            "short" => {
                fs::write(&latest, &raw[..78]).unwrap();
            }
            "wrong-slot" => fs::rename(&latest, p.join("profile.2")).unwrap(),
            "missing-new" => fs::remove_file(&latest).unwrap(),
            "v-gap" => {
                state.v = 7;
                fs::write(&latest, state.encode().unwrap()).unwrap();
            }
            "malformed-source" => {
                state.player = !state.player;
                fs::write(&latest, state.encode().unwrap()).unwrap();
            }
            "too-large" => File::create(&latest)
                .unwrap()
                .set_len(codec::RECORD as u64 + 1)
                .unwrap(),
            "seventh" => {
                for n in ["profile.2", TEMP, "extra"] {
                    fs::write(p.join(n), &raw).unwrap();
                }
            }
            "n-drop" => {
                state.n = 1;
                state.first = 1;
                fs::write(&latest, state.encode().unwrap()).unwrap();
            }
            _ => File::create(p.join(ANCHOR)).unwrap().set_len(4097).unwrap(),
        }
        assert!(Store::open(&p, ch.clone()).is_err(), "{failure}");
        assert_eq!(fs::read(stable).unwrap(), older);
    }
}

#[test]
fn l8_canonical_bytes_limits_and_no_counter_wrap() {
    assert_eq!(codec::checksum(b"hello"), 0xa430d84680aabd0b);
    let (ch, b) = fixture();
    let p = sandbox("limits");
    let (s, mut state) = create(&p, ch, b).unwrap();
    let raw = state.encode().unwrap();
    assert_eq!(State::decode(&raw).unwrap(), state);
    for i in [
        0usize,
        8,
        16,
        24,
        32,
        40,
        48,
        56,
        64,
        72,
        76,
        80,
        raw.len() - 1,
    ] {
        let mut changed = raw.clone();
        changed[i] ^= 1;
        assert!(State::decode(&changed).is_err());
    }
    let mut extra = raw.clone();
    extra.push(0);
    assert!(State::decode(&extra).is_err());
    for i in [0usize, 8, 64, 72, 76] {
        let mut changed = raw.clone();
        changed[i] ^= 0x80;
        let check = codec::checksum(&changed[..raw.len() - 8]).to_le_bytes();
        changed[raw.len() - 8..].copy_from_slice(&check);
        assert!(State::decode(&changed).is_err());
    }
    state.v = u64::MAX;
    assert_eq!(
        state.next(Kind::Restart, state.current.clone()),
        Err(Error::Invalid)
    );
    state.v = 2;
    state.n = u64::MAX;
    assert_eq!(
        state.next(Kind::Confirm, state.current.clone()),
        Err(Error::Invalid)
    );
    state.n = 0;
    state.current = vec![0; codec::LIMIT];
    state.bookmark = Some(vec![0; codec::LIMIT]);
    let max = state.encode().unwrap();
    assert_eq!(max.len(), codec::RECORD);
    assert_eq!(State::decode(&max).unwrap(), state);
    assert!(codec::validate(&s.chapter, &state, s.id).is_err());
    state.current.push(0);
    assert!(state.encode().is_err());
    state.current.pop();
    state.bookmark.as_mut().unwrap().push(0);
    assert!(state.encode().is_err());
}

#[test]
fn invalid_step_and_foreign_bookmark_never_publish() {
    let (ch, b) = fixture();
    let p = sandbox("source");
    let (mut store, old) = create(&p, ch.clone(), b).unwrap();
    let one = action(&ch, &old, false);
    let two = action(&ch, &one, false);
    let mut skipped = two.clone();
    skipped.v = old.v + 1;
    assert_eq!(
        store.commit(&old, &skipped, &Permit::new(&store.lock)),
        Err(Error::Invalid)
    );
    for kind in [Kind::Back, Kind::Confirm, Kind::Load, Kind::Save] {
        let wrong = State {
            kind,
            ..one.clone()
        };
        assert!(
            store
                .commit(&old, &wrong, &Permit::new(&store.lock))
                .is_err()
        );
    }
    assert!(!p.join(TEMP).exists());
    assert_eq!(store.verify().unwrap(), old);
    let mut state = old;
    for _ in 0..5 {
        let new = action(&ch, &state, false);
        store
            .commit(&state, &new, &Permit::new(&store.lock))
            .unwrap();
        state = new;
    }
    let e1 = action(&ch, &state, false);
    let fake = state.next(Kind::Step, e1.current.clone()).unwrap();
    assert_eq!(
        store.commit(&state, &fake, &Permit::new(&store.lock)),
        Err(Error::Invalid)
    );
    assert_eq!(store.verify().unwrap(), state);
}

#[test]
fn physical_identity() {
    let dir = sandbox("ids");
    let first = dir.join("first");
    let second = dir.join("second");
    let link = dir.join("linked");
    let f = File::create_new(&first).unwrap();
    let g = File::create_new(&second).unwrap();
    let key = fs_io::key(&fs_io::by_handle(&f, false).unwrap()).unwrap();
    assert_ne!(
        key,
        fs_io::key(&fs_io::by_handle(&g, false).unwrap()).unwrap()
    );
    assert_eq!(key, fs_io::key(&fs_io::stat(&first).unwrap()).unwrap());
    assert_eq!(
        fs_io::links(&fs_io::by_handle(&f, false).unwrap()).unwrap(),
        1
    );
    fs::hard_link(&first, &link).unwrap();
    let m = fs_io::stat(&link).unwrap();
    assert_eq!(key, fs_io::key(&m).unwrap());
    assert_eq!(fs_io::links(&m).unwrap(), 2);
    drop(f);
    fs::remove_file(&link).unwrap();
    assert_eq!(fs_io::links(&fs_io::stat(&first).unwrap()).unwrap(), 1);
}

#[test]
fn outside_aliases() {
    fn inventory(dir: &Path) -> Vec<(String, fs_io::Key, u64, Vec<u8>)> {
        fs_io::layout(dir)
            .unwrap()
            .into_iter()
            .map(|name| {
                let p = dir.join(&name);
                let stat = fs_io::stat(&p).unwrap();
                // layout already verifies the locked file is empty.
                let bytes = if name == LOCK {
                    Vec::new()
                } else {
                    fs::read(&p).unwrap()
                };
                (
                    name,
                    fs_io::key(&stat).unwrap(),
                    fs_io::links(&stat).unwrap(),
                    bytes,
                )
            })
            .collect()
    }
    let (ch, start) = fixture();
    for (name, tmp) in [
        (LOCK, false),
        (ANCHOR, false),
        ("profile.2", false),
        ("profile.1", false),
        ("profile.2", true),
    ] {
        let dir = sandbox("alias");
        let sibling = sandbox("sibling");
        let outside = sibling.join("other");
        let (mut db, first) = create(&dir, ch.clone(), start.clone()).unwrap();
        let second = action(&ch, &first, false);
        db.commit(&first, &second, &Permit::new(&db.lock)).unwrap();
        let third = action(&ch, &second, false);
        let target = dir.join(name);
        if tmp {
            fs::hard_link(&target, dir.join(TEMP)).unwrap();
        }
        fs::hard_link(&target, &outside).unwrap();
        let frozen = inventory(&dir);
        let usage = db.lock.usage();
        assert!(
            db.commit(&second, &third, &Permit::new(&db.lock)).is_err(),
            "online write through {name}"
        );
        assert!(db.maintain().is_err(), "online cleanup through {name}");
        assert_eq!(db.lock.usage().0, usage.0);
        assert_eq!(inventory(&dir), frozen);
        drop(db);
        if let Ok((mut db, read)) = Store::open(&dir, ch.clone()) {
            assert_eq!(read, second);
            assert!(!db.writable(), "writable reopen through {name}");
            assert!(db.commit(&second, &third, &Permit::new(&db.lock)).is_err());
            assert!(db.maintain().is_err());
        }
        assert_eq!(inventory(&dir), frozen);
        assert_eq!(
            fs_io::key(&fs_io::stat(&outside).unwrap()).unwrap(),
            fs_io::key(&fs_io::stat(&target).unwrap()).unwrap()
        );
        // Only the fixture removes the foreign name. A valid head+tmp pair can now be cleaned.
        fs::remove_file(outside).unwrap();
        let (mut db, read) = Store::open(&dir, ch.clone()).unwrap();
        assert_eq!(read, second);
        db.maintain().unwrap();
        db.commit(&second, &third, &Permit::new(&db.lock)).unwrap();
        assert_eq!(db.verify().unwrap(), third);
    }
}

#[test]
fn l8_fixed_vectors_reencode_and_match_three_rotations() {
    let (ch, b) = fixture();
    let dir = sandbox("vectors");
    let (mut store, mut state) = create(&dir, ch.clone(), b).unwrap();
    assert_eq!(
        codec::anchor((1, 2)).unwrap(),
        include_bytes!("tests/format/anchor.bin")
    );
    for v in 1..=14 {
        if v > 1 {
            let next = match v {
                6 => state.next(Kind::Save, state.current.clone()).unwrap(),
                9 | 12 => state
                    .next(Kind::Load, state.bookmark.clone().unwrap())
                    .unwrap(),
                10 => choice(&ch, &state, "bottle"),
                _ => action(&ch, &state, false),
            };
            store
                .commit(&state, &next, &Permit::new(&store.lease()))
                .unwrap();
            state = next;
        }
        assert_eq!(state.v, v);
        assert_eq!(store.verify().unwrap(), state);
        assert_eq!(
            fs::read_dir(&*dir).unwrap().count(),
            if v == 1 { 3 } else { 4 }
        );
        let vector: &[u8] = match v {
            1 => include_bytes!("tests/format/v01-S1.bin"),
            6 => include_bytes!("tests/format/v06-C2.bin"),
            8 => include_bytes!("tests/format/v08-E1.bin"),
            11 => include_bytes!("tests/format/v11-E2.bin"),
            14 => include_bytes!("tests/format/v14-E1.bin"),
            _ => continue,
        };
        let normalized = State {
            player: 1,
            generation: 2,
            ..state.clone()
        };
        assert_eq!(State::decode(vector).unwrap(), normalized);
        assert_eq!(normalized.encode().unwrap(), vector);
        codec::validate(&ch, &normalized, (1, 2)).unwrap();
    }
}
fn choice(ch: &Arc<Chapter>, state: &State, key: &str) -> State {
    let mut s = session(ch, state);
    s.apply(
        &s.view().ticket(),
        Action::Choose(key.into()),
        &Reading {
            language: "zh",
            variant: "",
            seen: &Default::default(),
        },
    )
    .unwrap();
    state
        .next(Kind::Step, s.snapshot().encode().unwrap())
        .unwrap()
}

type Observer = dyn Fn(&'static str) -> Result<()> + Send + Sync;
#[derive(Clone)]
pub(super) struct Probe(pub(super) Arc<Observer>);
impl std::fmt::Debug for Probe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Probe")
    }
}
pub(super) fn hit(probe: &Option<Probe>, stage: &'static str) -> Result<()> {
    if let Some(p) = probe {
        p.0(stage)?
    }
    Ok(())
}
#[test]
fn l1_reject_aliases_unknown_files_and_mixed_slots() {
    let root = sandbox("paths");
    assert!(valid_path(&root));
    assert!(!valid_path(Path::new("")));
    assert!(!valid_path(Path::new("relative")));
    assert!(!valid_path(&root.join("../other")));
    assert!(!valid_path(Path::new("//host/share")));
    assert!(!valid_path(root.ancestors().last().unwrap()));
    #[cfg(windows)]
    for path in [
        r"C:\a\AUX.txt",
        r"C:\con.",
        r"C:\a ",
        r"C:\foo:bar",
        r"C:\com¹",
        r"\\?\C:\x",
        r"\\host\share",
        r"\\.\C:\x",
        r"C:\NUL .old",
    ] {
        assert!(!valid_path(Path::new(path)), "{path}")
    }
    for name in ["fog-v1.lock", "PROFILE.LOCK", ".DS_Store", "note"] {
        let file = root.join(name);
        fs::write(&file, b"unknown").unwrap();
        assert!(inspect(&root).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"unknown");
        fs::remove_file(file).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::{ffi::OsStringExt, fs::symlink};
        let invalid = std::ffi::OsString::from_vec(b"profile.\xff".to_vec());
        assert_eq!(fs_io::filename(invalid), Err(Error::Invalid));
        let child = root.join("actual");
        fs::create_dir_all(child.join("empty")).unwrap();
        symlink(&child, root.join("alias")).unwrap();
        for alias in ["alias", "alias/empty"] {
            assert!(inspect(&root.join(alias)).is_err())
        }
        symlink(root.join("other"), child.join(LOCK)).unwrap();
        assert!(inspect(&child).is_err());
    }
}
#[test]
fn l8_resealed_identity_failures_and_wrong_back_path() {
    for (a, b) in [(0u64, 1u64), (1, 0), (2, 2)] {
        assert!(codec::anchor((a, b)).is_err());
        for mut raw in [
            include_bytes!("tests/format/anchor.bin").to_vec(),
            include_bytes!("tests/format/v01-S1.bin").to_vec(),
        ] {
            raw[16..24].copy_from_slice(&a.to_le_bytes());
            raw[24..32].copy_from_slice(&b.to_le_bytes());
            let n = raw.len() - 8;
            let check = codec::checksum(&raw[..n]);
            raw[n..].copy_from_slice(&check.to_le_bytes());
            assert!(if n == 32 {
                codec::identity(&raw).is_err()
            } else {
                State::decode(&raw).is_err()
            });
        }
    }
    let root = sandbox("back");
    let (ch, b) = fixture();
    let (mut store, s) = create(&root, ch.clone(), b).unwrap();
    let c1 = action(&ch, &s, false);
    let left = choice(&ch, &c1, "light");
    let right = choice(&ch, &c1, "leave");
    for (from, to) in [(&s, &c1), (&c1, &left)] {
        store
            .commit(from, to, &Permit::new(&store.lease()))
            .unwrap();
    }
    let wrong = left.next(Kind::Back, right.current).unwrap();
    assert_eq!(
        store.commit(&left, &wrong, &Permit::new(&store.lease())),
        Err(Error::Invalid)
    );
    drop(store);
    fs::write(root.join("profile.1"), wrong.encode().unwrap()).unwrap();
    assert_eq!(Store::open(&root, ch).unwrap_err(), Error::Invalid);
}

fn copy_profile(from: &Path, to: &Path) {
    for file in fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}
#[test]
fn l4_anchor_exchange_copy_move_and_full_backup_rollback() {
    let (ch, b) = fixture();
    let root = sandbox("movement");
    let original = root.join("original");
    let moved = root.join("moved");
    fs::create_dir(&original).unwrap();
    let (mut store, mut state) = create(&original, ch.clone(), b.clone()).unwrap();
    for _ in 0..5 {
        let next = action(&ch, &state, false);
        store
            .commit(&state, &next, &Permit::new(&store.lease()))
            .unwrap();
        state = next;
    }
    drop(store);
    fs::rename(original, &moved).unwrap();
    let backup = sandbox("backup");
    copy_profile(&moved, &backup);
    let other = sandbox("another");
    let (_, second) = create(&other, ch.clone(), b).unwrap();
    assert_ne!(
        (state.player, state.generation),
        (second.player, second.generation)
    );
    fs::copy(moved.join(ANCHOR), other.join(ANCHOR)).unwrap();
    assert!(Store::open(&other, ch.clone()).is_err());
    let (mut store, s) = Store::open(&moved, ch.clone()).unwrap();
    assert_eq!(s, state);
    let next = action(&ch, &s, false);
    store
        .commit(&s, &next, &Permit::new(&store.lease()))
        .unwrap();
    assert_eq!(next.first, 1);
    if fs::rename(&moved, root.join("archive")).is_ok() {
        fs::create_dir(&moved).unwrap();
        copy_profile(&backup, &moved);
        assert!(store.verify().is_err());
        assert!(store.maintain().is_err());
    } else {
        assert_eq!(store.verify().unwrap(), next);
        drop(store);
        fs::rename(&moved, root.join("archive")).unwrap();
        fs::create_dir(&moved).unwrap();
        copy_profile(&backup, &moved);
    }
    // 无外部权威时，完整的旧备份会重新获得首次点亮资格。
    let (mut restored, old) = Store::open(&moved, ch.clone()).unwrap();
    assert_eq!(old, state);
    assert_eq!((old.n, old.first), (0, 0));
    restored
        .commit(&old, &next, &Permit::new(&restored.lease()))
        .unwrap();
    assert_eq!(restored.verify().unwrap(), next);
}

#[test]
fn l1_failed_entropy_keeps_real_directory_empty() {
    let root = sandbox("entropy");
    let (ch, b) = fixture();
    let failures: [identity::Fill; 4] = [
        |buf| {
            buf[0] = 1;
            buf[8] = 2;
            Err(std::io::ErrorKind::Interrupted.into())
        },
        |buf| {
            buf[0] = 1;
            buf[8] = 2;
            Ok(15)
        },
        |buf| Ok(buf.len()),
        |buf| {
            buf.fill(42);
            Ok(buf.len())
        },
    ];
    for fill in failures {
        let mut empty = inspect(&root).unwrap().unwrap();
        empty.fill = Some(fill);
        let permit = empty.permit();
        assert_eq!(
            Store::create(empty, ch.clone(), b.clone(), &permit).unwrap_err(),
            Error::Entropy
        );
        assert!(!permit.publishing());
        assert_eq!(fs::read_dir(&*root).unwrap().count(), 0);
    }
}

#[test]
fn l11_resealed_bookmark_change_does_not_start_or_replace_anything() {
    let root = sandbox("bookmark");
    let (ch, b) = fixture();
    let (mut store, initial) = create(&root, ch.clone(), b).unwrap();
    let saved = initial.next(Kind::Save, initial.current.clone()).unwrap();
    store
        .commit(&initial, &saved, &Permit::new(&store.lease()))
        .unwrap();
    let next = action(&ch, &saved, false);
    store
        .commit(&saved, &next, &Permit::new(&store.lease()))
        .unwrap();
    let mut altered = next.clone();
    altered.bookmark = Some(next.current.clone());
    let latest = root.join("profile.0");
    let bytes = altered.encode().unwrap();
    fs::write(&latest, &bytes).unwrap();
    assert_eq!(store.verify(), Err(Error::Invalid));
    let intended = next
        .next(Kind::Load, next.bookmark.clone().unwrap())
        .unwrap();
    assert_eq!(
        store.commit(&next, &intended, &Permit::new(&store.lease())),
        Err(Error::Invalid)
    );
    drop(store);
    assert_eq!(Store::open(&root, ch).unwrap_err(), Error::Invalid);
    assert_eq!(fs::read(&latest).unwrap(), bytes);
    assert!(!root.join(TEMP).exists());
}
