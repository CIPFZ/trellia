use super::*;
#[test]
fn l5_lease_survives_owner_until_receipt() {
    let dir = sandbox("lease");
    let (ch, b) = fixture();
    let (store, initial) = create(&dir, ch.clone(), b).unwrap();
    let lease = store.lease();
    drop(store);
    assert_eq!(Store::open(&dir, ch.clone()).unwrap_err(), Error::Busy);
    drop(lease);
    assert_eq!(Store::open(&dir, ch).unwrap().1, initial);
}

use std::{
    env,
    io::{self, BufRead, BufReader, Write},
    process::{Child, ChildStdout, Command, Stdio},
};

// 只在测试二进制中运行。管道作屏障，不以时间推断子进程状态。
const TEST_CASE: &str = "TRELLIA_TEST_PROFILE_SUBPROCESS";

fn report(message: &str) {
    println!("\n|{message}");
    io::stdout().flush().unwrap();
}
fn barrier(message: &str) {
    report(message);
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "go");
}

#[test]
fn child() {
    let Ok(mode) = env::var(TEST_CASE) else {
        return;
    };
    let dir = env::current_dir().unwrap();
    let (ch, b) = fixture();
    match mode.as_str() {
        "race" => {
            let empty = inspect(&dir).unwrap().unwrap();
            let permit = empty.permit();
            barrier("ready");
            match Store::create(empty, ch, b, &permit) {
                Ok((store, state)) => {
                    assert_eq!(store.verify().unwrap(), state);
                    report("won")
                }
                Err(Error::Conflict | Error::Busy) => report("lost"),
                e => panic!("建档竞争异常 {e:?}"),
            }
        }
        "cold" => {
            let (mut store, state) = Store::open(&dir, ch.clone()).unwrap();
            store.maintain().unwrap();
            assert_eq!(store.verify().unwrap(), state);
            report(&format!(
                "{} {} {} {}",
                state.v,
                state.n,
                state.first,
                name(&ch, &state)
            ));
        }
        _ => {
            let (op, stage) = mode.split_once('/').unwrap();
            let target = stage.to_owned();
            let probe = Some(Probe(Arc::new(move |at| {
                if at == target {
                    barrier(at)
                }
                Ok(())
            })));
            if op == "create" {
                let mut empty = inspect(&dir).unwrap().unwrap();
                let permit = empty.permit();
                empty.probe = probe;
                Store::create(empty, ch, b, &permit).unwrap();
            } else {
                let (mut store, state) = Store::open(&dir, ch.clone()).unwrap();
                store.probe = probe;
                if op == "maintain" {
                    store.maintain().unwrap()
                } else {
                    let next = action(&ch, &state, false);
                    store
                        .commit(&state, &next, &Permit::new(&store.lease()))
                        .unwrap();
                    let lease = store.lease();
                    drop(store);
                    if stage == "receipt" {
                        barrier(stage)
                    }
                    drop(lease);
                }
            }
        }
    }
}
struct Worker {
    process: Child,
    output: BufReader<ChildStdout>,
}
impl Worker {
    fn start(path: &Path, case: &str) -> Self {
        let mut process = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "dialogue::story_host::profile::store::tests::process::child",
                "--nocapture",
                "--test-threads=1",
            ])
            .current_dir(path)
            .env(TEST_CASE, case)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Self { process, output }
    }
    fn read(&mut self) -> String {
        loop {
            let mut line = String::new();
            assert_ne!(
                self.output.read_line(&mut line).unwrap(),
                0,
                "子进程提前退出"
            );
            if let Some(reply) = line.strip_prefix('|') {
                return reply.trim().into();
            }
        }
    }
    fn go(&mut self) {
        self.process
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"go\n")
            .unwrap()
    }
    fn finish(mut self) -> String {
        let answer = self.read();
        assert!(self.process.wait().unwrap().success());
        answer
    }
    fn interrupt(path: &Path, case: &str) {
        let mut child = Self::start(path, case);
        assert_eq!(child.read(), case.split_once('/').unwrap().1);
        assert_eq!(Store::open(path, fixture().0).unwrap_err(), Error::Busy);
        child.process.kill().unwrap();
        assert!(!child.process.wait().unwrap().success())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
#[test]
fn l1_eight_creators_share_one_winner_and_cold_start() {
    let root = sandbox("race");
    let mut workers: Vec<_> = (0..8).map(|_| Worker::start(&root, "race")).collect();
    for w in &mut workers {
        assert_eq!(w.read(), "ready")
    }
    for w in &mut workers {
        w.go()
    }
    let outcomes: Vec<_> = workers.into_iter().map(Worker::finish).collect();
    assert_eq!(outcomes.iter().filter(|s| *s == "won").count(), 1);
    assert_eq!(outcomes.iter().filter(|s| *s == "lost").count(), 7);
    assert_eq!(Worker::start(&root, "cold").finish(), "1 0 0 S1");
}
#[test]
fn l6_kill_during_creation_never_reinitializes() {
    for stage in [
        "lock",
        "anchor_half",
        "anchor_synced",
        "anchor",
        "half",
        "synced",
        "before_link",
        "permit",
        "linked",
        "confirmed",
    ] {
        let root = sandbox("interrupted");
        Worker::interrupt(&root, &format!("create/{stage}"));
        assert!(inspect(&root).unwrap().is_none());
        if matches!(stage, "linked" | "confirmed") {
            assert_eq!(Worker::start(&root, "cold").finish(), "1 0 0 S1");
        } else {
            let files = fs_io::layout(&root).unwrap();
            assert_eq!(
                Store::open(&root, fixture().0).unwrap_err(),
                Error::Incomplete
            );
            assert_eq!(fs_io::layout(&root).unwrap(), files);
        }
    }
}
fn ready(dir: &Path) -> State {
    let (ch, b) = fixture();
    let (mut store, mut s) = create(dir, ch.clone(), b).unwrap();
    for _ in 0..5 {
        let next = action(&ch, &s, false);
        store
            .commit(&s, &next, &Permit::new(&store.lease()))
            .unwrap();
        s = next;
    }
    assert_eq!(name(&ch, &s), "S5");
    s
}
#[test]
fn l6_kill_before_after_link_and_during_maintenance() {
    for stage in [
        "half",
        "synced",
        "before_link",
        "permit",
        "linked",
        "reopened",
        "confirmed",
        "temp_removed",
        "pruned",
        "cleaned",
        "receipt",
    ] {
        let root = sandbox("kill");
        let s = ready(&root);
        Worker::interrupt(&root, &format!("publish/{stage}"));
        match stage {
            "half" => {
                let tmp = root.join(TEMP);
                let bytes = fs::read(&tmp).unwrap();
                let (mut store, read) = Store::open(&root, fixture().0).unwrap();
                assert_eq!(read, s);
                assert!(!store.writable());
                assert!(store.maintain().is_err());
                assert_eq!(fs::read(tmp).unwrap(), bytes);
                continue;
            }
            "synced" | "before_link" | "permit" => {
                assert_eq!(Worker::start(&root, "cold").finish(), "6 0 0 S5")
            }
            _ => {
                if stage == "linked" {
                    Worker::interrupt(&root, "maintain/temp_removed");
                    Worker::interrupt(&root, "maintain/pruned");
                }
                assert_eq!(Worker::start(&root, "cold").finish(), "7 1 1 E1")
            }
        }
        assert_eq!(fs_io::layout(&root).unwrap().len(), 4);
        assert!(!root.join(TEMP).exists());
    }
}

#[test]
fn l5_last_lease_releases_lock_despite_duplicate_handle() {
    let dir = sandbox("duplicate-lock");
    let (ch, b) = fixture();
    let (store, initial) = create(&dir, ch.clone(), b).unwrap();
    let lease = store.lease();
    // 模拟启动其他进程时短暂继承的描述符。它没有资料访问凭据。
    let duplicate = lease.file.try_clone().unwrap();
    drop(store);
    assert_eq!(Store::open(&dir, ch.clone()).unwrap_err(), Error::Busy);
    drop(lease);
    let (reopened, current) = Store::open(&dir, ch.clone()).unwrap();
    assert_eq!(current, initial);
    drop(duplicate);
    assert_eq!(Store::open(&dir, ch).unwrap_err(), Error::Busy);
    assert_eq!(reopened.verify().unwrap(), initial);
}
