//! UC-86 L10。注错发生在真实存储边界，验证每种命令失败后的前台和冷启。
use super::*;

impl Demo {
    pub(super) fn probe(
        &mut self,
        f: impl Fn(&'static str) -> Result<(), Error> + Send + Sync + 'static,
    ) {
        self.mutable()
            .resources
            .expect_mut::<Game>()
            .store
            .as_mut()
            .unwrap()
            .set_probe(f);
    }
}
fn action(d: &mut Demo, which: &str) -> ProfileCmd {
    match which {
        "advance" => advance(),
        "choose" => {
            d.step(advance());
            choose("light")
        }
        "skip" => {
            d.c2();
            d.back("S2");
            Apply(Action::SkipRead)
        }
        "back" => {
            d.step(advance());
            let id = d.host().session.view().checkpoints().next().unwrap().0;
            Apply(Action::Back(id))
        }
        "restart" => {
            d.step(advance());
            Restart
        }
        "save" => Save,
        "load" => {
            d.step(Save);
            d.step(advance());
            d.begin(Preview);
            Load
        }
        "first" => {
            d.c2();
            d.step(choose("signal"));
            confirm()
        }
        "bottle" => {
            d.c2();
            d.step(choose("bottle"));
            advance()
        }
        _ => unreachable!(),
    }
}
fn check(which: &str) {
    for (stage, failure) in [
        ("create", Error::ReadOnly),
        ("half", Error::Failed),
        ("written", Error::Failed),
        ("before_link", Error::Cancelled),
        ("permit", Error::Failed),
        ("reopened", Error::Failed),
        ("confirmed", Error::Failed),
        ("linked", Error::Unknown),
    ] {
        let dir = Directory::new(&format!("l10-{which}-{stage}"));
        let mut d = Demo::open(&dir, true);
        let cmd = action(&mut d, which);
        let old = d.game().current.clone();
        let seen = d.host().seen.clone();
        let before = d.view().node.clone();
        d.probe(move |at| {
            if at != stage {
                return Ok(());
            }
            if at == "linked" {
                panic!("测试工作线程异常")
            }
            Err(failure)
        });
        d.begin(cmd);
        assert_eq!(d.view().phase, ProfilePhase::Busy, "{stage}");
        let new = d.game().plan.as_ref().unwrap().new.clone();
        assert_eq!(d.view().node, before);
        assert_eq!(d.host().seen, seen);
        assert_eq!(d.game().current, old);
        d.finish();
        if matches!(stage, "permit" | "reopened") {
            assert_eq!(d.view().phase, ProfilePhase::Unknown, "{stage}");
            assert_eq!(d.game().current, old);
            d.begin(Check);
            d.finish();
        }
        let published = matches!(stage, "confirmed" | "reopened" | "linked");
        let expected = match stage {
            "create" | "linked" | "confirmed" => ProfilePhase::Stopped,
            "reopened" => ProfilePhase::Idle,
            _ if which == "save" => ProfilePhase::Idle,
            _ => ProfilePhase::Reset,
        };
        assert_eq!(d.view().phase, expected, "{stage}");
        if stage == "confirmed" {
            assert!(d.view().message.contains("进度已保存"));
        }
        if stage == "linked" {
            assert!(d.view().message.contains("尚未核实"));
        }
        if published && stage != "linked" {
            assert_eq!(d.game().current, new, "{stage}");
        } else {
            assert_eq!(d.game().current, old, "{stage}");
            assert_eq!(d.host().seen, seen);
        }
        drop(d);
        let cold = Demo::open(&dir, false);
        assert_eq!(
            cold.game().current,
            if published { new } else { old },
            "{stage}"
        );
        assert!(cold.host().seen.is_empty());
    }
}
#[test]
fn l10_advance() {
    check("advance")
}
#[test]
fn l10_choose() {
    check("choose")
}
#[test]
fn l10_skip() {
    check("skip")
}
#[test]
fn l10_back() {
    check("back")
}
#[test]
fn l10_restart() {
    check("restart")
}
#[test]
fn l10_save() {
    check("save")
}
#[test]
fn l10_load() {
    check("load")
}
#[test]
fn l10_confirm() {
    check("first")
}
#[test]
fn l10_bottle() {
    check("bottle")
}
