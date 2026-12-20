//! UC-85 的 UI 边界测试。仅在场景交接处模拟宿主结果，不启动工作线程。
use super::*;
use crate::dialogue::story_host::{LocalAction, LocalPhase, LocalView};

fn mailbox(run: &mut HeadlessRunner) -> &mut StoryMailbox {
    run.app_mut()
        .world_mut()
        .resources
        .expect_mut::<StoryMailbox>()
}

fn update(run: &mut HeadlessRunner, phase: LocalPhase) {
    let epoch = mailbox(run).local.as_ref().map_or(1, |v| v.epoch + 1);
    mailbox(run).local = Some(LocalView {
        phase,
        generations: (1..=64).rev().collect(),
        writable: true,
        message: String::new(),
        epoch,
    });
}

fn frame(run: &mut HeadlessRunner, events: Vec<Event>) {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 180.))),
        focused: true,
        events,
        ..Default::default()
    };
    run.frame_ui(raw, 0.016);
}

fn launch(keyboard: KeyboardPolicy) -> HeadlessRunner {
    let c = chapter(r#"("a",Line(text:"welcome",next:"z")),("z",End)"#);
    let app = assemble(
        c,
        DialogueConfig {
            keyboard,
            ..Default::default()
        },
    )
    .unwrap();
    let mut run = trellia::run_headless(app);
    update(&mut run, LocalPhase::Idle);
    for _ in 0..4 {
        frame(&mut run, vec![]);
    }
    run
}
fn position(run: &HeadlessRunner, tool: Tool) -> Pos2 {
    let rect = ui(run).target_rect(Target::Story(tool)).expect("活动目标");
    assert!(
        rect.is_positive()
            && rect.left() >= 0.
            && rect.right() <= 320.
            && rect.top() >= 0.
            && rect.bottom() <= 180.
    );
    rect.center()
}
fn press(run: &mut HeadlessRunner, tool: Tool) {
    let p = position(run, tool);
    frame(
        run,
        vec![Event::PointerMoved(p), click(p, true), click(p, false)],
    );
}
fn request(run: &mut HeadlessRunner) -> Option<LocalAction> {
    mailbox(run).local_request.take()
}

#[test]
fn p_local_list_wins_and_busy_cannot_leak_input() {
    for (a, b) in [(Key::S, Key::L), (Key::L, Key::S)] {
        let mut run = launch(KeyboardPolicy::Exclusive);
        let mut keys = tap(a);
        keys.extend(tap(b));
        frame(&mut run, keys);
        assert_eq!(request(&mut run), Some(LocalAction::List));
        update(&mut run, LocalPhase::Busy);
        frame(&mut run, vec![]);
        assert!(ui(&run).reader.clock().paused());
        let shown = ui(&run).reader.shown();
        for key in [Key::S, Key::L, Key::H, Key::Enter] {
            frame(&mut run, tap(key));
            assert_eq!(request(&mut run), None);
        }
        assert_eq!(ui(&run).reader.shown(), shown);
        assert!(!ui(&run).reader.history_open());
        frame(&mut run, tap(Key::Escape));
        assert_eq!(request(&mut run), Some(LocalAction::Cancel));
    }
}

#[test]
fn p_local_shared_pointer_old_version_read_only_and_cancel() {
    let mut run = launch(KeyboardPolicy::Shared);
    frame(&mut run, tap(Key::S));
    assert_eq!(request(&mut run), None);
    press(&mut run, Tool::Save);
    assert_eq!(request(&mut run), Some(LocalAction::Save));
    update(&mut run, LocalPhase::Idle);
    mailbox(&mut run).local.as_mut().unwrap().writable = false;
    frame(&mut run, vec![]);
    assert!(ui(&run).target_rect(Target::Story(Tool::Save)).is_none());
    press(&mut run, Tool::Restore);
    assert_eq!(request(&mut run), Some(LocalAction::List));
    update(&mut run, LocalPhase::List);
    mailbox(&mut run).local.as_mut().unwrap().message = "第 64 代损坏或不可用".into();
    frame(&mut run, vec![]);
    frame(&mut run, vec![]);
    assert!(position(&run, Tool::Version(64)).y < position(&run, Tool::Version(63)).y);
    for _ in 0..64 {
        if ui(&run)
            .target_rect(Target::Story(Tool::Version(1)))
            .is_some()
        {
            break;
        }
        press(&mut run, Tool::Next);
    }
    press(&mut run, Tool::Version(1));
    assert_eq!(request(&mut run), Some(LocalAction::Select(1)));
    update(
        &mut run,
        LocalPhase::Preview {
            generation: 1,
            node: "z".into(),
            text: "结局".into(),
        },
    );
    frame(&mut run, vec![]);
    frame(&mut run, vec![]);
    assert_eq!(ui(&run).reader.text().as_deref(), Some("welcome"));
    press(&mut run, Tool::Cancel);
    assert_eq!(request(&mut run), Some(LocalAction::Cancel));
}

#[test]
fn p_local_new_epoch_cancels_old_press_and_requires_fresh_confirm() {
    let mut run = launch(KeyboardPolicy::Exclusive);
    update(&mut run, LocalPhase::List);
    frame(&mut run, vec![]);
    frame(&mut run, vec![]);
    let p = position(&run, Tool::Version(64));
    frame(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
    update(&mut run, LocalPhase::List);
    frame(&mut run, vec![click(p, false)]);
    assert_eq!(request(&mut run), None);
    frame(&mut run, tap(Key::End));
    frame(&mut run, tap(Key::Enter));
    assert_eq!(request(&mut run), Some(LocalAction::Select(1)));
    update(
        &mut run,
        LocalPhase::Preview {
            generation: 1,
            node: "a".into(),
            text: "preview".into(),
        },
    );
    frame(&mut run, tap(Key::Enter));
    assert_eq!(request(&mut run), None);
    let p = position(&run, Tool::Confirm);
    let mut events = vec![Event::PointerMoved(p), click(p, true), click(p, false)];
    events.extend(tap(Key::Escape));
    frame(&mut run, events);
    assert_eq!(request(&mut run), Some(LocalAction::Confirm));
    assert_eq!(ui(&run).reader.text().as_deref(), Some("welcome"));
}

#[test]
fn p_local_storage_and_overlay_share_only_one_modal() {
    for key in [Key::S, Key::L] {
        for target in [
            None,
            Some(Target::HistoryOpen),
            Some(Target::Story(Tool::Review)),
            Some(Target::Story(Tool::Settings)),
        ] {
            for first in [true, false] {
                let mut run = launch(KeyboardPolicy::Exclusive);
                let overlay = if let Some(t) = target {
                    let p = ui(&run).target_rect(t).unwrap().center();
                    vec![Event::PointerMoved(p), click(p, true), click(p, false)]
                } else {
                    tap(Key::H)
                };
                let events = if first {
                    [tap(key), overlay]
                } else {
                    [overlay, tap(key)]
                };
                frame(&mut run, events.concat());
                if !first {
                    assert_eq!(request(&mut run), None);
                    if target == Some(Target::Story(Tool::Settings)) {
                        assert!(ui(&run).ctrl.preferences);
                    } else {
                        assert!(ui(&run).reader.history_open());
                    }
                    continue;
                }
                let action = if key == Key::S {
                    LocalAction::Save
                } else {
                    LocalAction::List
                };
                assert_eq!(request(&mut run), Some(action));
                assert!(!ui(&run).reader.history_open() && !ui(&run).ctrl.preferences);
                update(&mut run, LocalPhase::Busy);
                frame(&mut run, tap(Key::Escape));
                assert_eq!(request(&mut run), None);
                frame(&mut run, vec![]);
                if target.is_none() {
                    frame(&mut run, tap(Key::Escape));
                } else {
                    press(&mut run, Tool::Cancel);
                }
                assert_eq!(request(&mut run), Some(LocalAction::Cancel));
                update(&mut run, LocalPhase::Idle);
                frame(&mut run, tap(Key::H));
                assert!(!ui(&run).reader.history_open());
            }
        }
    }
}

#[test]
fn p_local_plan_requires_fresh_input_even_at_max_generation() {
    for keyboard in [KeyboardPolicy::Exclusive, KeyboardPolicy::Shared] {
        let mut run = launch(keyboard);
        let plan = LocalPhase::Plan {
            generation: u64::MAX,
            node: "S1".into(),
            remaining: (1, 1),
        };
        update(&mut run, plan.clone());
        frame(&mut run, tap(Key::Enter));
        assert_eq!(request(&mut run), None);
        frame(&mut run, vec![]);
        let p = position(&run, Tool::Confirm);
        frame(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
        update(&mut run, plan);
        frame(&mut run, vec![click(p, false)]);
        assert_eq!(request(&mut run), None);
        frame(&mut run, vec![]);
        if keyboard == KeyboardPolicy::Shared {
            press(&mut run, Tool::Confirm);
        } else {
            frame(
                &mut run,
                [tap(Key::Enter), tap(Key::Enter), tap(Key::Escape)].concat(),
            );
        }
        assert_eq!(request(&mut run), Some(LocalAction::Publish));
    }
}
