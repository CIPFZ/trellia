//! ADR-036：通过真实二进制核对参数解析、退出码、控制顺序和边界值。
use std::path::Path;
use std::process::{Command, Output};

use character_player::{Action, Budget, Samples, Script, open, replay};

fn run(mode: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_character_player"))
        .arg(mode)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"))
        .args(flags)
        .output()
        .unwrap()
}

fn reject(mode: &str, flags: &[&str], reason: &str) {
    let out = run(mode, flags);
    assert_eq!(out.status.code(), Some(2), "{flags:?}: {out:?}");
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.lines().next().unwrap().contains(reason),
        "{flags:?}: {err}"
    );
}

#[test]
fn reverse_order_is_rejected_by_cli_parse_validate_and_replay() {
    let args = ["--until", "120", "--op", "120:click", "--op", "0:click"];
    reject("replay", &args, "按时刻排列");
    let s = Script {
        steps: vec![120],
        until: 120,
        ops: vec![(120, Action::Click), (0, Action::Click)],
        samples: Samples::All,
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let pkg = open(&dir, &Budget::default()).unwrap();
    let err = s.validate().unwrap_err();
    assert_eq!(Script::parse(&args.map(str::to_owned)).unwrap_err(), err);
    assert_eq!(replay(&pkg, &s).unwrap_err(), err);
}

#[test]
fn same_time_preserves_both_orders_with_zero_increments() {
    for (a, b, first, second) in [
        ("0:click", "0:cancel", "Trigger(100)", "Cancel"),
        ("0:cancel", "0:click", "Cancel", "Trigger(100)"),
    ] {
        let out = run(
            "replay",
            &["--until", "120", "--steps", "0,120", "--op", a, "--op", b],
        );
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let mut ops = text.lines().filter(|l| l.contains(" 操作 "));
        assert!(ops.next().unwrap().contains(&format!("1@0 {first}")));
        assert!(ops.next().unwrap().contains(&format!("2@0 {second}")));
        assert!(ops.next().is_none());
        assert!(text.contains("# 结束 t=120 帧 2 "));
    }
}

#[test]
fn single_values_and_step_sources_are_unique() {
    for (key, value) in [
        ("--until", "120"),
        ("--sample", "all"),
        ("--budget", "side=4096"),
    ] {
        let mut args = vec![key, value, key, value];
        if key != "--until" {
            args.extend(["--until", "120"]);
        }
        reject("replay", &args, key);
    }
    let sources = [("--step", "120"), ("--steps", "0,120"), ("--hz", "60")];
    for (a, x) in sources {
        for (b, y) in sources {
            reject("replay", &["--until", "120", a, x, b, y], b);
        }
    }
    reject("check", &["--budget", "side=1,side=4096"], "side");
}

#[cfg(feature = "window")]
#[test]
fn invalid_window_flags_fail_before_opening_a_window() {
    for flag in ["--log", "--capture", "--font"] {
        reject(
            "play",
            &[flag, "unused", flag, "unused", "--font", "missing.ttf"],
            flag,
        );
        reject("play", &[flag, ""], flag);
    }
}

#[test]
fn invalid_numeric_input_is_a_usage_error() {
    for args in [
        &["--until", ""][..],
        &["--until", "-1"],
        &["--until", "18446744073709551616"],
        &["--until", "1", "--sample", "1,"],
        &["--until", "1", "--step"],
        &["--until", "1", "--steps", "0,,1"],
        &["--until", "1", "--hz", "0"],
        &["--until", "1", "--hz", "18446744073709551615"],
        &["--until", "18446744073709551615", "--steps", "0,1"],
        &["--until", "1", "--op", "0:trigger=4294967296"],
    ] {
        reject("replay", args, "--");
    }
    assert!(Script::hz(u64::MAX).is_empty());
}

#[test]
fn large_steps_clip_without_overflow_and_hz_keeps_the_remainder() {
    let out = run(
        "replay",
        &["--until", "120", "--steps", "1,18446744073709551615"],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("# 结束 t=120 帧 2 ")
    );
    for hz in [30, 60, 144, 7201] {
        let steps = Script::hz(hz);
        assert_eq!(steps.len() as u64, hz);
        assert_eq!(steps.iter().sum::<u64>(), 7200);
    }
}

#[test]
fn frame_budget_counts_zero_steps_and_the_partial_final_cycle() {
    let mut s = Script {
        steps: vec![1, 0, 2],
        until: 1_000_000,
        ops: Vec::new(),
        samples: Samples::At(Vec::new()),
    };
    s.validate().unwrap();
    s.until += 1;
    assert!(s.validate().unwrap_err().contains("1000000"));
    s.steps = vec![u64::MAX, 1];
    s.until = u64::MAX;
    s.validate().unwrap();
    reject("replay", &["--until", "1", "--op", "2:click"], "晚于终点");
}
