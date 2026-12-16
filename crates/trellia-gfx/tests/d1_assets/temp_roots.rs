use super::support::Root;
use std::collections::HashSet;
use std::sync::Barrier;
use std::thread;
use std::{
    fs, io,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

#[test]
fn released_paths_are_not_reissued() {
    let first = Root::new().path("");
    assert!(!first.exists());
    let second = Root::new();
    assert_ne!(first, second.path(""));
}

#[test]
fn concurrent_allocations_stay_unique_across_drops() {
    const WORKERS: usize = 8;
    const ROUNDS: usize = 8;
    let start = Barrier::new(WORKERS);
    let paths = thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    (0..ROUNDS)
                        .map(|_| Root::new().path(""))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect::<HashSet<_>>()
    });
    assert_eq!(paths.len(), WORKERS * ROUNDS);
    assert!(paths.iter().all(|p| !p.exists()));
}

#[test]
fn collision_preserves_the_existing_directory_and_sentinel() {
    let parent = Root::new();
    let taken = parent.path(&format!("trellia-d1-{}-0", std::process::id()));
    fs::create_dir(&taken).unwrap();
    let sentinel = taken.join("sentinel");
    fs::write(&sentinel, b"keep").unwrap();
    let seq = AtomicUsize::new(0);
    let other = Root::allocate(&parent.path(""), &seq, |p| fs::create_dir(p)).unwrap();
    assert_ne!(other.path(""), taken);
    assert_eq!(seq.load(Relaxed), 2);
    let path = other.path("");
    drop(other);
    assert!(!path.exists());
    assert_eq!(fs::read(sentinel).unwrap(), b"keep");
}

#[test]
fn permission_failure_reports_the_attempt_without_retry_or_cleanup() {
    let parent = Root::new();
    let seq = AtomicUsize::new(0);
    let mut attempted = None;
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    let result = Root::allocate(&parent.path(""), &seq, |path| {
        assert!(attempted.replace(path.to_owned()).is_none());
        fs::create_dir(path).unwrap(); // 模拟其他所有者抢先创建，当前调用没有所有权。
        Err(io::ErrorKind::PermissionDenied.into())
    });
    let message = result.err().unwrap();
    let path = attempted.unwrap();
    assert!(path.is_dir());
    assert!(message.contains("create_dir"));
    assert!(message.contains(&path.display().to_string()));
    assert!(message.contains(&denied.to_string()));
}

#[test]
fn conflicts_are_bounded_and_sequence_never_wraps() {
    let parent = Root::new();
    let seq = AtomicUsize::new(0);
    assert!(
        Root::allocate(&parent.path(""), &seq, |_| {
            assert!(seq.load(Relaxed) <= 128);
            Err(io::ErrorKind::AlreadyExists.into())
        })
        .is_err()
    );
    assert_eq!(seq.load(Relaxed), 128);
    let end = AtomicUsize::new(usize::MAX);
    assert!(Root::allocate(&parent.path(""), &end, |_| unreachable!()).is_err());
    assert_eq!(end.load(Relaxed), usize::MAX);
}
