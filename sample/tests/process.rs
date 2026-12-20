#![forbid(unsafe_code)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
};

fn fixture(case: &str) -> PathBuf {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&base).unwrap();
    let path = base.join(format!("fixture-{}-{case}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

fn command(root: &PathBuf, action: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_noval-sample"));
    cmd.arg(action).arg(root);
    cmd
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn rejected(out: Output, reason: &str) {
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
}

fn pause(root: &PathBuf, stage: &str, ready: &str) -> Child {
    let mut child = command(root, "save")
        .args(["event", stage])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), ready);
    child
}

fn go(mut child: Child) -> Output {
    child.stdin.take().unwrap().write_all(b"go\n").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn save_cold_load_compete() {
    let dir = fixture("race");
    let save = |mode| command(&dir, "save").arg(mode).output().unwrap();
    let load = || ok(command(&dir, "load").output().unwrap());
    rejected(command(&dir, "load").output().unwrap(), "Empty");
    let old = pause(&dir, "wait", "OBSERVED 0");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let first = pause(&dir, "hold", "LOCKED 0");
    rejected(save("none"), "Busy");
    rejected(command(&dir, "load").output().unwrap(), "Busy");
    assert!(ok(go(first)).contains("Confirmed"));
    assert_eq!(
        load(),
        "v1 1 grove-v1 10 41 grove-v1:10:gift-paid\neffects=0\n"
    );
    rejected(go(old), "Conflict");
    assert!(!dir.join("g2.txt").exists());
    ok(save("none"));
    assert_eq!(load(), "v1 2 grove-v1 20 42 -\neffects=0\n");
    ok(save("event"));
    rejected(save("event"), "Capacity");
    assert_eq!(
        load(),
        "v1 3 grove-v1 30 43 grove-v1:30:gift-paid\neffects=0\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reject_old_record_changes() {
    let dir = fixture("identity");
    for _ in 0..2 {
        ok(command(&dir, "save").arg("event").output().unwrap());
    }
    let path = dir.join("g1.txt");
    let bytes = fs::read(&path).unwrap();
    let old = pause(&dir, "wait", "OBSERVED 2");
    fs::remove_file(&path).unwrap();
    fs::write(&path, bytes).unwrap();
    rejected(go(old), "Conflict");
    let old = pause(&dir, "wait", "OBSERVED 2");
    fs::write(&path, "v1 1 grove-v1 10 41 -\n").unwrap();
    rejected(go(old), "Conflict");
    assert!(!dir.join("g3.txt").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reject_invalid_input_without_fallback() {
    let dir = fixture("invalid");
    ok(command(&dir, "save").arg("none").output().unwrap());
    let path = dir.join("g1.txt");
    for (text, why) in [
        ("v2 1 grove-v1 10 41 -\n", "UnknownVersion"),
        ("v1 1 grove-v2 10 41 -\n", "ChapterMismatch"),
        (
            "v1 1 grove-v1 10 41 grove-v1:11:gift-paid\n",
            "EventMismatch",
        ),
        ("v1 1 grove-v1 10 40 -\n", "Corrupt"),
        ("v1 1 grove-v1 10 41 -", "Corrupt"),
        (&"x".repeat(129), "Capacity"),
    ] {
        fs::write(&path, text).unwrap();
        rejected(command(&dir, "load").output().unwrap(), why);
        rejected(command(&dir, "save").arg("none").output().unwrap(), why);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert!(!dir.join("g2.txt").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cancelled_or_abandoned() {
    let dir = fixture("cancel");
    let waiting = pause(&dir, "wait", "OBSERVED 0");
    rejected(waiting.wait_with_output().unwrap(), "Cancelled");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let remnant = dir.join("state.tmp");
    fs::write(&remnant, "").unwrap();
    rejected(
        command(&dir, "save").arg("none").output().unwrap(),
        "InvalidLayout",
    );
    assert_eq!(fs::read_to_string(remnant).unwrap(), "");
    assert!(!dir.join("state.lock").exists());
    fs::remove_dir_all(dir).unwrap();
}
