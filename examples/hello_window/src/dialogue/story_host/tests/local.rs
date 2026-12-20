//! UC-85。只在本次测试独占的临时目录内启动本地槽。
use super::*;
use LocalAction::*;
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir();
        #[cfg(unix)]
        let path = path.canonicalize().unwrap();
        let dir = path.join(format!("trellia-host-{}-{tag}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn demo(&self) -> Demo {
        self.demo_with(KeyboardPolicy::Exclusive)
    }
    fn demo_with(&self, keyboard: KeyboardPolicy) -> Demo {
        let mut app = assemble(
            Arc::new(Chapter::from_ron(FOG).unwrap()),
            DialogueConfig {
                keyboard,
                ..DialogueConfig::default()
            },
        )
        .unwrap();
        attach_local(&mut app, &self.0).unwrap();
        let mut d = Demo(trellia::run_headless(app));
        for _ in 0..3 {
            d.idle();
        }
        d
    }
    fn put(&self, g: u64, bytes: &[u8]) {
        fs::write(self.0.join(format!("fog-v1-g{g:020}.ron")), bytes).unwrap();
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
impl Demo {
    fn local(&self) -> &LocalView {
        self.world()
            .resources
            .expect::<StoryMailbox>()
            .local
            .as_ref()
            .unwrap()
    }
    fn intent(&mut self, action: LocalAction) {
        assert!(self.mailbox().local_action(action));
        self.idle();
    }
    fn finish_io(&mut self) {
        let h = self.0.app_mut().world_mut().resources.expect_mut::<Host>();
        h.local.as_mut().unwrap().join();
        self.idle();
        assert_ne!(self.local().phase, LocalPhase::Busy);
    }
    fn io(&mut self, action: LocalAction) {
        self.intent(action);
        self.finish_io();
    }
    fn bytes(&self) -> Vec<u8> {
        self.world()
            .resources
            .expect::<Host>()
            .session
            .snapshot()
            .encode()
            .unwrap()
    }
}

#[test]
fn p1_preview_confirm_keeps_exact_snapshot_and_no_read_profile() {
    let dir = Temp::new("p1");
    let mut d = dir.demo();
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    let start = d.bytes();
    d.advance();
    d.op(Key::Enter);
    d.check("S2");
    let second = d.bytes();
    dir.put(1, &second);
    let mut next = dir.demo();
    next.io(List);
    next.io(Select(1));
    assert!(matches!(&next.local().phase,LocalPhase::Preview{node,..} if node=="S2"));
    next.check("S1");
    dir.put(1, &start);
    next.intent(Confirm);
    next.check("S2");
    assert_eq!(next.bytes(), second);
    assert_eq!(next.view().checkpoints().count(), 1);
    let h = next.world().resources.expect::<Host>();
    assert!(h.seen.is_empty() && h.slot.is_none());
    assert!(next.0.take_audio_log().is_empty());
}

#[test]
fn p4_busy_cancellation_and_cover_preserve_original_ticket() {
    let dir = Temp::new("p4");
    let mut d = dir.demo();
    dir.put(1, &d.bytes());
    d.advance();
    let prior = d.view().ticket();
    d.io(List);
    d.intent(Select(1));
    assert!(!d.mailbox().local_action(Save));
    assert!(d.mailbox().submit(Op::Restart).is_err());
    d.mailbox().covered = true;
    d.idle();
    assert_eq!(d.local().phase, LocalPhase::Busy);
    d.mailbox().covered = false;
    d.intent(Cancel);
    d.finish_io();
    assert_eq!(d.local().phase, LocalPhase::Idle);
    assert_eq!(prior, d.view().ticket());
    d.check("C1");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn p5_corruption_needs_explicit_selection_and_fresh_head() {
    let dir = Temp::new("p5");
    let mut d = dir.demo();
    dir.put(1, &d.bytes());
    dir.put(3, b"broken");
    d.advance();
    let old = d.bytes();
    if d.local().writable {
        d.io(Save);
        assert!(!d.local().writable);
        assert!(d.local().message.contains("刷新"));
    }
    d.io(List);
    assert_eq!(d.local().generations, [3, 1]);
    d.io(Select(3));
    assert_eq!(d.local().phase, LocalPhase::List);
    assert!(d.local().message.contains('3'));
    assert_eq!(d.bytes(), old);
    d.io(Select(1));
    d.intent(Confirm);
    d.check("S1");
    if d.local().writable {
        d.io(Save);
        d.io(Publish);
        assert_eq!(d.local().generations, [4, 3, 1]);
        assert!(d.local().message.contains("第 4 代"));
    }
}

#[test]
fn p4_list_refresh_discovers_other_instance_without_advancing() {
    let dir = Temp::new("refresh");
    let mut d = dir.demo();
    let token = d.view().ticket();
    d.io(List);
    let epoch = d.local().epoch;
    let mut other = dir.demo();
    if other.local().writable {
        other.io(Save);
        other.io(Publish);
    } else {
        dir.put(1, &other.bytes());
    }
    assert!(d.local().generations.is_empty());
    d.io(List);
    assert_eq!(d.local().generations, [1]);
    assert!(d.local().epoch > epoch);
    assert_eq!(d.local().phase, LocalPhase::List);
    assert_eq!(d.view().ticket(), token);
    d.intent(Cancel);
    assert!(d.world().resources.expect::<Host>().slot.is_none());
}

#[test]
fn p4_same_frame_save_captures_only_committed_reading() {
    let dir = Temp::new("capture");
    let mut d = dir.demo();
    if !d.local().writable {
        return;
    }
    d.advance();
    d.frame([key(Key::S), key(Key::S), key(Key::Enter)].concat());
    d.idle();
    d.finish_io();
    d.check("S2");
    assert!(matches!(&d.local().phase, LocalPhase::Plan {generation:1,node,..} if node == "S2"));
    d.io(Publish);
    assert_eq!(d.local().generations, [1]);
    assert!(d.local().message.contains("S2"));
    let host = d.world().resources.expect::<Host>();
    assert!(host.slot.is_none());
    assert_eq!(
        fs::read(dir.0.join("fog-v1-g00000000000000000001.ron")).unwrap(),
        d.bytes()
    );
    d.frame([key(Key::S), key(Key::L)].concat());
    d.idle();
    d.finish_io();
    assert_eq!(d.local().phase, LocalPhase::List);
    d.intent(Cancel);
    assert_eq!(d.local().generations, [1]);
}

#[test]
fn p4_lost_receipt_cannot_report_cancel_or_retry() {
    let dir = Temp::new("lost");
    let mut d = dir.demo();
    if !d.local().writable {
        return;
    }
    d.io(Save);
    d.intent(Publish);
    let h = d.0.app_mut().world_mut().resources.expect_mut::<Host>();
    h.local.as_mut().unwrap().lose_receipt();
    d.intent(Cancel);
    assert_eq!(d.local().phase, LocalPhase::Idle);
    assert_eq!(d.local().message, "保存未能确认，请核对第 1 代");
    assert!(!d.mailbox().local_action(Save));
    d.io(List);
    assert_eq!(d.local().generations, [1]);
    assert!(!d.local().writable);
    d.intent(Cancel);
    assert!(!d.mailbox().local_action(Save));
}

#[test]
fn p4_rejected_reading_cannot_save_old_position() {
    let dir = Temp::new("reject");
    let mut d = dir.demo();
    if !d.local().writable {
        return;
    }
    let original = d.view().ticket();
    let token = d
        .mailbox()
        .submit(Op::Apply(Action::Choose("not-an-option".into())))
        .unwrap();
    assert!(!d.mailbox().local_action(List));
    d.intent(Save);
    assert!(d.local().message.contains("阅读未完成"));
    assert!(matches!(
        d.mailbox().take(Some(&token)),
        Some(Reply::Reject(_))
    ));
    assert_eq!(d.view().ticket(), original);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn p1_save_requires_separate_confirmation_and_unchanged_observation() {
    let dir = Temp::new("review");
    let mut d = dir.demo();
    if !d.local().writable {
        return;
    }
    d.io(Save);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    assert!(!d.mailbox().local_action(Confirm));
    assert!(!d.mailbox().local_action(Save));
    d.intent(Cancel);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    assert_eq!(d.local().message, "保存已取消");
    assert!(!d.mailbox().local_action(Publish));
    d.io(Save);
    dir.put(1, &d.bytes());
    d.io(Publish);
    assert!(d.local().message.contains("刷新"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    d.io(List);
    d.intent(Cancel);
    d.io(Save);
    d.mailbox().attempt += 1;
    d.intent(Publish);
    assert!(d.local().message.contains("过期"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn p1_shared_pointer_saves_then_restarts_and_restores_by_preview() {
    use super::super::story_ui::Tool;
    let dir = Temp::new("shared");
    let mut d = dir.demo_with(KeyboardPolicy::Shared);
    if !d.local().writable {
        return;
    }
    d.tap(Key::S);
    d.idle();
    assert_eq!(d.local().phase, LocalPhase::Idle);
    let body = d.ui().target_rect(Target::Body).unwrap().center();
    d.frame([click(body), click(body)].concat());
    d.idle();
    d.idle();
    d.check("C1");
    d.click(Target::Story(Tool::Save));
    d.idle();
    d.finish_io();
    assert!(matches!(
        d.local().phase,
        LocalPhase::Plan {
            generation: 1,
            remaining: (64, 16),
            ..
        }
    ));
    d.idle();
    d.click(Target::Story(Tool::Confirm));
    d.idle();
    d.finish_io();
    assert_eq!(d.local().message, "第 1 代已保存于 C1");
    let bytes = d.bytes();
    drop(d);

    let mut d = dir.demo_with(KeyboardPolicy::Shared);
    d.check("S1");
    for tool in [Tool::Restore, Tool::Version(1)] {
        d.idle();
        d.click(Target::Story(tool));
        d.idle();
        d.finish_io();
    }
    d.check("S1");
    assert!(!d.mailbox().local_action(Publish));
    d.idle();
    d.click(Target::Story(Tool::Confirm));
    d.idle();
    d.check("C1");
    assert_eq!(d.bytes(), bytes);
}

#[test]
fn p3_temporary_summary_does_not_make_temps_selectable() {
    let dir = Temp::new("temps");
    let extra = Temp::new("extra");
    let mut d = dir.demo();
    let bytes = d.bytes();
    dir.put(5, &bytes);
    let temp = |n: u64| dir.0.join(format!(".fog-v1-t{n:020}.tmp"));
    fs::write(temp(1), []).unwrap();
    fs::write(temp(2), &bytes).unwrap();
    fs::hard_link(dir.0.join("fog-v1-g00000000000000000005.ron"), temp(3)).unwrap();
    fs::hard_link(temp(2), extra.0.join("alias")).unwrap();
    fs::write(temp(4), &bytes).unwrap();
    d.io(List);
    assert_eq!(d.local().generations, [5]);
    assert!(d.local().message.contains("空1 孤立1 同物1 未知1"));
    assert!(!d.mailbox().local_action(Select(2)));
    d.io(Select(5));
    d.intent(Confirm);
    assert_eq!(d.bytes(), bytes);
}

#[test]
fn p4_old_plan_after_cancel_cannot_publish_and_busy_requires_refresh() {
    let dir = Temp::new("busy");
    let mut d = dir.demo();
    if !d.local().writable {
        return;
    }
    let file = fs::File::create(dir.0.join("fog-v1.lock")).unwrap();
    file.try_lock().unwrap();
    d.io(List);
    d.intent(Cancel);
    d.io(Save);
    d.io(Publish);
    assert!(d.local().message.contains("另一实例"));
    assert!(!d.local().writable);
    drop(file);
    assert!(!d.mailbox().local_action(Publish));
    assert!(!d.mailbox().local_action(Save));
    d.io(List);
    d.intent(Cancel);
    d.io(Save);
    d.tap(Key::Escape);
    d.idle();
    assert!(!d.mailbox().local_action(Publish));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}
