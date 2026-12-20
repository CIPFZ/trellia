use super::*;
use std::{
    env,
    process::{self, Command},
};

struct Scratch(PathBuf);

fn scratch_root() -> PathBuf {
    let cwd = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = cwd.parent().unwrap().parent().unwrap().join("target");
    fs::create_dir_all(&root).unwrap();
    root
}

impl Scratch {
    fn new(label: &str) -> Self {
        let path = scratch_root().join(format!("存储-{label}-{}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn open(&self) -> Directory {
        Directory::open(&self.0).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn name(s: &str) -> Name {
    Name::parse(s).unwrap()
}

fn failure<T>(result: Result<T, Fault>) -> Fault {
    result.err().expect("应拒绝")
}

#[test]
fn b1_names_and_root() {
    for valid in [".x", "a_B-9.dat", &"a".repeat(128), "COM10", "null"] {
        name(valid);
    }
    for bad in [
        "",
        ".",
        "..",
        "x.",
        "a/b",
        "x\\y",
        "x:y",
        "x\0",
        "文",
        "a b",
        "NUL",
        "prn.txt",
        "Con",
        "aUx",
        "lPt0",
        "com9.txt",
        "COM¹",
        "foo~1",
        &"x".repeat(129),
    ] {
        assert_eq!(failure(Name::parse(bad)).reason, Reason::InvalidName);
    }
    let s = Scratch::new("root");
    s.open();
    for invalid in [
        Path::new("."),
        Path::new("//remote/path"),
        s.0.ancestors().last().unwrap(),
        &s.0.join(".."),
    ] {
        assert_eq!(
            failure(Directory::open(invalid)).reason,
            Reason::InvalidPath
        );
    }
    assert_eq!(
        failure(Directory::open(&s.0.join("missing"))).reason,
        Reason::Missing
    );
    assert_eq!(s.open().list(0).unwrap(), Vec::<OsString>::new());
    fs::create_dir(s.0.join("dir")).unwrap();
    assert_eq!(
        failure(s.open().inspect(&name("dir"))).reason,
        Reason::InvalidType
    );
}

#[cfg(windows)]
#[test]
fn b1_devices_and_streams() {
    for bad in [
        r"C:\NUL.ext",
        r"C:\test:stream",
        r"C:\LPT¹",
        r"C:\path. ",
        r"\\?\C:\path",
        r"\\server\path",
    ] {
        assert_eq!(
            failure(Directory::open(Path::new(bad))).reason,
            Reason::InvalidPath
        );
    }
}

#[cfg(unix)]
#[test]
fn b1_reject_links_and_fifo_before_open() {
    use std::os::unix::fs::symlink;
    let s = Scratch::new("special");
    symlink(&s.0, s.0.join("link")).unwrap();
    fs::create_dir(s.0.join("sub")).unwrap();
    for path in ["link/", "link/.", "link/sub"] {
        assert_eq!(
            failure(Directory::open(&s.0.join(path))).reason,
            Reason::InvalidType
        );
    }
    fs::write(s.0.join("file"), []).unwrap();
    symlink("file", s.0.join("alias")).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(s.0.join("fifo"))
            .status()
            .unwrap()
            .success()
    );
    for bad in [name("alias"), name("fifo")] {
        assert_eq!(failure(s.open().read(&bad, 0)).reason, Reason::InvalidType);
        assert_eq!(
            failure(s.open().try_lock(&bad, LockMode::OpenOrCreate)).reason,
            Reason::InvalidType
        );
    }
}

#[test]
fn b2_raw_names_and_budgets() {
    let s = Scratch::new("budget");
    let d = s.open();
    d.sync().unwrap();
    let missing = failure(d.read(&name("a"), 1));
    assert_eq!(missing.io_kind, Some(io::ErrorKind::NotFound));
    assert!(missing.raw_os_error.is_some());
    assert!(d.list(0).unwrap().is_empty());
    fs::write(s.0.join("a"), b"abc").unwrap();
    fs::write(s.0.join("empty"), []).unwrap();
    #[cfg(target_os = "linux")]
    let unknown = {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![0xff])
    };
    #[cfg(not(target_os = "linux"))]
    let unknown = OsString::from("未知");
    fs::write(s.0.join(&unknown), []).unwrap();
    assert!(d.list(3).unwrap().contains(&unknown));
    for cap in [2, isize::MAX as usize, usize::MAX] {
        assert_eq!(failure(d.list(cap)).reason, Reason::Limit);
        assert_eq!(failure(d.read(&name("a"), cap)).reason, Reason::Limit);
    }
    assert!(d.read(&name("empty"), 0).unwrap().object().is_empty());
    let r = d.read(&name("a"), 3).unwrap();
    assert_eq!(r.bytes(), b"abc");
    assert_eq!(r.object().len(), 3);
    assert!(!r.object().is_readonly());
}

#[test]
fn b3_root_and_live_identity() {
    fn send<T: Send>() {}
    send::<(Directory, Lease, Record, Object)>();
    let s = Scratch::new("identity");
    let other = Scratch::new("other");
    let a = name("a");
    let p = s.0.join("a");
    fs::write(&p, b"old").unwrap();
    let d = s.open();
    let original = d.inspect(&a).unwrap();
    assert_eq!(original.links().unwrap(), 1);
    fs::hard_link(&p, s.0.join("b")).unwrap();
    assert_eq!(original.links().unwrap(), 2);
    assert!(original.same_file(&s.open().inspect(&name("b")).unwrap()));
    fs::hard_link(&p, other.0.join("a")).unwrap();
    assert!(!original.same_file(&other.open().inspect(&a).unwrap()));
    assert_eq!(
        failure(other.open().recheck(&a, &original)).reason,
        Reason::Changed
    );
    fs::rename(&p, s.0.join("old")).unwrap();
    fs::write(&p, b"old").unwrap();
    assert_eq!(failure(d.recheck(&a, &original)).reason, Reason::Changed);
    assert!(!original.same_file(d.read(&a, 3).unwrap().object()));
}

#[test]
fn b3_root_replacement() {
    let s = Scratch::new("swap");
    let root = s.0.join("data");
    fs::create_dir(&root).unwrap();
    let d = Directory::open(&root).unwrap();
    let lease = d.try_lock(&name("lock"), LockMode::CreateNew).unwrap();
    let old = s.0.join("old");
    // Windows 上打开的子文件会阻止目录改名。保持租约，暂时移出锁文件再放回原目录。
    #[cfg(windows)]
    fs::rename(root.join("lock"), s.0.join("lock")).unwrap();
    fs::rename(&root, &old).unwrap();
    #[cfg(windows)]
    fs::rename(s.0.join("lock"), old.join("lock")).unwrap();
    fs::create_dir(&root).unwrap();
    assert_eq!(failure(d.list(0)).reason, Reason::Changed);
    assert!(lease.check().is_err());
    assert!(d.sync().is_err());
    assert!(d.try_lock(&name("lock"), LockMode::OpenOrCreate).is_err());
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn b4_lock_modes_and_identity() {
    use LockMode::*;
    let s = Scratch::new("lock");
    let d = s.open();
    let n = name("lock");
    let p = s.0.join("lock");
    assert_eq!(failure(d.try_lock(&n, Existing)).reason, Reason::Missing);
    let lease = d.try_lock(&n, CreateNew).unwrap();
    drop(d);
    let d = lease.directory();
    assert_eq!(failure(d.try_lock(&n, CreateNew)).reason, Reason::Conflict);
    for mode in [Existing, OpenOrCreate] {
        let e = failure(d.try_lock(&n, mode));
        assert_eq!(e.reason, Reason::Busy);
        assert!(!e.lock_created);
    }
    fs::hard_link(&p, s.0.join("alias")).unwrap();
    assert!(lease.check().is_err());
    lease.release().unwrap();
    assert!(s.open().try_lock(&n, Existing).is_err());
    fs::remove_file(s.0.join("alias")).unwrap();
    let lease = s.open().try_lock(&n, OpenOrCreate).unwrap();
    fs::rename(&p, s.0.join("moved")).unwrap();
    fs::write(&p, []).unwrap();
    assert!(lease.check().is_err());
    drop(lease);
    fs::write(&p, b"x").unwrap();
    assert!(s.open().try_lock(&n, OpenOrCreate).is_err());
    assert_eq!(fs::read(&p).unwrap(), b"x");
}

#[test]
fn b4_created_then_busy_keeps_evidence_and_exclusion() {
    let s = Scratch::new("created");
    let d = s.open();
    let n = name("lock");
    let f = File::create_new(s.0.join("lock")).unwrap();
    let lease = d.try_lock(&n, LockMode::Existing).unwrap();
    let e = failure(d.acquire(&n, f, true));
    assert!(e.lock_created);
    assert_eq!(e.reason, Reason::Busy);
    assert_eq!(
        failure(d.try_lock(&n, LockMode::Existing)).reason,
        Reason::Busy
    );
    lease.check().unwrap();
}

#[test]
fn b5_duplicates_do_not_own_exclusion() {
    let s = Scratch::new("duplicate");
    let d = s.open();
    let n = name("lock");
    for explicit in [false, true] {
        let lease = d.try_lock(&n, LockMode::OpenOrCreate).unwrap();
        let copy = lease.file.try_clone().unwrap();
        if explicit {
            lease.release().unwrap()
        } else {
            drop(lease)
        }
        let next = d.try_lock(&n, LockMode::Existing).unwrap();
        drop(copy);
        assert_eq!(
            failure(d.try_lock(&n, LockMode::Existing)).reason,
            Reason::Busy
        );
        next.check().unwrap();
    }
}

#[test]
fn b5_process_contention_and_exit() {
    const FLAG: &str = "TRELLIA_STORAGE_CHILD_PID";
    let n = name("lock");
    if let Ok(id) = env::var(FLAG) {
        let id = id.parse::<u32>().unwrap();
        let path = scratch_root().join(format!("存储-process-{id}"));
        let d = Directory::open(&path).unwrap();
        match d.try_lock(&n, LockMode::Existing) {
            Err(e) if e.reason == Reason::Busy => process::exit(41),
            Ok(_held) => process::exit(42),
            _ => panic!("意外的子进程锁状态"),
        }
    }
    let s = Scratch::new("process");
    let d = s.open();
    let child = || {
        Command::new(env::current_exe().unwrap())
            .args(["--exact", "tests::b5_process_contention_and_exit"])
            .env(FLAG, process::id().to_string())
            .output()
            .unwrap()
            .status
            .code()
    };
    let lease = d.try_lock(&n, LockMode::CreateNew).unwrap();
    assert_eq!(child(), Some(41));
    assert_eq!(child(), Some(41));
    drop(lease);
    assert_eq!(child(), Some(42));
    d.try_lock(&n, LockMode::Existing)
        .unwrap()
        .release()
        .unwrap();
}

#[test]
fn b2_probe_stops_at_first_extra_byte() {
    let data = [0; 9000];
    let mut source = &data[..];
    assert_eq!(failure(bounded(&mut source, 8192)).reason, Reason::Limit);
    assert_eq!(source.len(), data.len() - 8193);
}

#[test]
fn b4_invalid_files_are_rejected_before_competing() {
    let s = Scratch::new("invalid");
    let n = name("lock");
    let p = s.0.join("lock");
    fs::write(&p, b"x").unwrap();
    for linked in [false, true] {
        if linked {
            fs::write(&p, []).unwrap();
            fs::hard_link(&p, s.0.join("alias")).unwrap();
        }
        let file = File::open(&p).unwrap();
        file.try_lock().unwrap();
        for mode in [LockMode::Existing, LockMode::OpenOrCreate] {
            let error = failure(s.open().try_lock(&n, mode));
            assert_eq!(error.reason, Reason::Changed);
        }
        file.unlock().unwrap();
    }
}

#[test]
fn b3_identity_is_not_content() {
    let s = Scratch::new("content");
    let d = s.open();
    let n = name("data");
    let p = s.0.join("data");
    fs::write(&p, b"old").unwrap();
    let old = d.read(&n, 3).unwrap();
    fs::write(&p, b"new").unwrap();
    d.recheck(&n, old.object()).unwrap();
    let new = d.read(&n, 3).unwrap();
    assert!(old.object().same_file(new.object()));
    assert_ne!(old.bytes(), new.bytes());
}

#[test]
fn b4_post_acquisition_failure_releases_own_lock() {
    let s = Scratch::new("post");
    let d = s.open();
    let n = name("lock");
    let p = s.0.join("lock");
    let file = File::create_new(&p).unwrap();
    let copy = file.try_clone().unwrap();
    let alias = s.0.join("alias");
    fs::hard_link(&p, &alias).unwrap();
    let failure = failure(d.acquire(&n, file, true));
    assert_eq!(failure.reason, Reason::Changed);
    assert!(failure.lock_created);
    fs::remove_file(alias).unwrap();
    d.try_lock(&n, LockMode::Existing)
        .unwrap()
        .release()
        .unwrap();
    drop(copy);
}

mod publish;
