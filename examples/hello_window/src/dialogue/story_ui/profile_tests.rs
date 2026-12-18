//! UC-86。真实阅读器及 egui 交互。临时资料只属于当前测试。
use super::*;
use crate::dialogue::{
    DialogueConfig,
    layout::{Cells, profile_layout},
    story_host::{
        ProfilePhase, ProfileView,
        profile::{test_app, test_create, wait_worker},
    },
};
use trellia::egui::{Event, Modifiers, PointerButton, RawInput};
use trellia::prelude::HeadlessRunner;

#[test]
fn l9_short_tail_moves_or_balances_with_exact_bytes() {
    let text = "一二三四五六七八九十甲乙丙丁（戊）";
    for (height, counts) in [(2., vec![7, 10]), (1., vec![7, 5, 5])] {
        let l = profile_layout(text, 7., height, &mut Cells);
        assert_eq!(
            l.pages.iter().map(|p| p.graphemes).collect::<Vec<_>>(),
            counts
        );
        assert_eq!(
            l.lines
                .iter()
                .map(|r| &text[r.range.clone()])
                .collect::<String>(),
            text
        );
        assert!(l.lines.iter().all(|r| r.width <= 7.));
    }
}

fn step(run: &mut HeadlessRunner, events: Vec<Event>) {
    run.frame_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(880., 560.))),
            events,
            focused: true,
            ..Default::default()
        },
        0.016,
    );
}
fn ui(run: &HeadlessRunner) -> &DialogueUi {
    run.app().world().resources.expect()
}
fn view(run: &HeadlessRunner) -> &ProfileView {
    run.app()
        .world()
        .resources
        .expect::<StoryMailbox>()
        .profile
        .as_ref()
        .unwrap()
}
fn tap(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .into()
}
fn click(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}
fn pos(run: &HeadlessRunner, t: Target) -> Pos2 {
    ui(run)
        .target_rect(t)
        .unwrap_or_else(|| panic!("missing {t:?} at {:?} {:?}", view(run), ui(run).targets))
        .center()
}
fn press(run: &mut HeadlessRunner, t: Target) {
    let p = pos(run, t);
    step(
        run,
        vec![Event::PointerMoved(p), click(p, true), click(p, false)],
    );
}
fn settle(run: &mut HeadlessRunner) {
    step(run, vec![]);
    wait_worker(run.app_mut().world_mut());
    step(run, vec![]);
    step(run, vec![]);
}
struct Directory(std::path::PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn launch(name: &str, keyboard: KeyboardPolicy) -> (Directory, HeadlessRunner) {
    let tmp = std::env::temp_dir();
    #[cfg(unix)]
    let tmp = tmp.canonicalize().unwrap();
    let path = tmp.join(format!("trellia-profile-ui-{}-{name}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let mut run = trellia::run_headless(test_app(
        path.clone(),
        DialogueConfig {
            keyboard,
            ..Default::default()
        },
    ));
    settle(&mut run);
    test_create(run.app_mut().world_mut());
    settle(&mut run);
    let u = run
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>();
    u.settings.width = 0.45;
    u.settings.font_size = 36.;
    u.settings.prefs.auto = true;
    u.reader.set_prefs(u.settings.prefs);
    step(&mut run, vec![]);
    step(&mut run, vec![]);
    (Directory(path), run)
}

fn s5(name: &str, keyboard: KeyboardPolicy) -> (Directory, HeadlessRunner) {
    let (dir, mut run) = launch(name, keyboard);
    for _ in 0..60 {
        let r = &ui(&run).reader;
        let target = if let Some(visit) = r.choice_visit() {
            Target::Choice { visit, index: 0 }
        } else {
            if view(&run).node == "S5" {
                assert!(!r.prefs().auto);
                assert!(r.layout().pages.len() > 1);
                if r.phase() == Phase::Full && r.page() + 1 == r.layout().pages.len() {
                    assert!(ui(&run).target_rect(Target::Story(Tool::Confirm)).is_some());
                    return (dir, run);
                }
                assert!(ui(&run).target_rect(Target::Story(Tool::Confirm)).is_none());
            }
            Target::Body
        };
        press(&mut run, target);
        settle(&mut run);
    }
    panic!("未到达 S5 末页");
}
#[test]
fn l2_s5_rejects_stale_release_conflict_and_next_frame_cancel() {
    let (_dir, mut run) = s5("cancel", KeyboardPolicy::Exclusive);
    step(&mut run, tap(Key::Enter));
    let p = pos(&run, Target::Story(Tool::Confirm));
    step(&mut run, vec![click(p, false)]);
    let mut conflict = tap(Key::S);
    conflict.extend([click(p, true), click(p, false)]);
    step(&mut run, conflict);
    settle(&mut run);
    assert_eq!(view(&run).node, "S5");
    assert!(!view(&run).bookmark);
    let c = pos(&run, Target::Story(Tool::Cancel));
    press(&mut run, Target::Story(Tool::Confirm));
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    step(&mut run, vec![click(c, true)]);
    step(&mut run, vec![click(c, false)]);
    assert_eq!(view(&run).node, "S5");
    press(&mut run, Target::Story(Tool::Reopen));
    step(&mut run, tap(Key::Tab));
    step(&mut run, tap(Key::Enter));
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    step(&mut run, tap(Key::Escape));
    assert!(!view(&run).lit);
    assert!(ui(&run).target_rect(Target::Story(Tool::Reopen)).is_some());
}
#[test]
fn l3_shared_pointer_first_lamp_only_once() {
    let (_dir, mut run) = s5("lamp", KeyboardPolicy::Shared);
    step(&mut run, tap(Key::Tab));
    step(&mut run, tap(Key::Enter));
    assert_ne!(ui(&run).reader.phase(), Phase::Pending);
    press(&mut run, Target::Story(Tool::Confirm));
    step(&mut run, vec![]);
    wait_worker(run.app_mut().world_mut());
    step(&mut run, vec![]);
    assert_eq!(view(&run).node, "E1");
    assert!(view(&run).lit && ui(&run).ctrl.profile.new_lamp);
    step(&mut run, vec![]);
    assert!(!ui(&run).ctrl.profile.new_lamp);
}
#[test]
fn l11_conflict_and_explicit_overwrite_and_preview() {
    let (_dir, mut run) = launch("save", KeyboardPolicy::Exclusive);
    for other in [Key::Enter, Key::L, Key::R] {
        let mut conflict = tap(Key::S);
        conflict.extend(tap(other));
        step(&mut run, conflict);
        settle(&mut run);
        assert_eq!(view(&run).version, 1);
    }
    press(&mut run, Target::Story(Tool::Save));
    settle(&mut run);
    assert!(view(&run).bookmark);
    step(&mut run, tap(Key::S));
    settle(&mut run);
    assert_eq!(view(&run).phase, ProfilePhase::Overwrite);
    press(&mut run, Target::Story(Tool::Confirm));
    settle(&mut run);
    assert_eq!(view(&run).version, 3);
    step(&mut run, tap(Key::L));
    settle(&mut run);
    assert!(matches!(
        view(&run).phase,
        ProfilePhase::Preview { source: 2, .. }
    ));
    press(&mut run, Target::Story(Tool::Cancel));
    settle(&mut run);
    assert_eq!(view(&run).version, 3);
    assert_eq!(view(&run).phase, ProfilePhase::Idle);
}

#[test]
fn l2_s5_new_press_after_reflow_ime_repeat_and_focus() {
    let (_dir, mut run) = s5("reflow", KeyboardPolicy::Exclusive);
    let t = Target::Story(Tool::Confirm);
    let p = pos(&run, t);
    for ime in [
        egui::ImeEvent::Preedit {
            text: "a".into(),
            active_range_chars: None,
        },
        egui::ImeEvent::Commit("啊".into()),
    ] {
        step(
            &mut run,
            vec![Event::Ime(ime), click(p, true), click(p, false)],
        );
        assert_eq!(ui(&run).reader.phase(), Phase::Full);
    }
    step(&mut run, tap(Key::Tab));
    let mut repeat = tap(Key::Enter);
    if let Event::Key { repeat, .. } = &mut repeat[0] {
        *repeat = true;
    }
    step(&mut run, repeat);
    assert_eq!(ui(&run).reader.phase(), Phase::Full);
    for middle in [
        vec![Event::PointerGone],
        vec![Event::WindowFocused(false), Event::WindowFocused(true)],
    ] {
        step(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
        step(&mut run, middle);
        step(&mut run, vec![click(p, false)]);
        assert_eq!(ui(&run).reader.phase(), Phase::Full);
    }
    step(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
    run.app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>()
        .settings
        .width = 0.55;
    step(&mut run, vec![click(p, false)]);
    assert_eq!(ui(&run).reader.phase(), Phase::Full);
    step(&mut run, vec![click(p, true)]);
    step(&mut run, vec![]);
    step(&mut run, vec![click(p, false)]);
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    settle(&mut run);
    assert_eq!(view(&run).node, "E1");
}

#[test]
fn l7_second_pass_changes_revoke_and_static_frames_stay_idle() {
    let (_dir, mut run) = s5("late", KeyboardPolicy::Exclusive);
    let count = ui(&run).stats;
    for _ in 0..600 {
        step(&mut run, vec![]);
    }
    assert_eq!(ui(&run).stats.repaint_after, count.repaint_after);
    assert_eq!(ui(&run).stats.repaint_now, count.repaint_now);
    run.app_mut().insert_resource(true);
    trellia::scene::add_ui_hook(run.app_mut(), |w, ctx| {
        if std::mem::take(w.resources.expect_mut::<bool>()) {
            w.resources.expect_mut::<DialogueUi>().settings.font_size = 31.;
            ctx.request_discard("确认排队后改变字号");
        }
    });
    press(&mut run, Target::Story(Tool::Confirm));
    assert_eq!(ui(&run).stats.passes, count.passes + 602);
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    settle(&mut run);
    assert_eq!(view(&run).node, "S5");
    assert!(!view(&run).lit);
    assert!(ui(&run).target_rect(Target::Story(Tool::Reopen)).is_some());
}

#[test]
fn l9_narrow_disables_confirm_and_still_allows_exit() {
    let (_dir, mut run) = s5("narrow", KeyboardPolicy::Shared);
    let t = Target::Story(Tool::Confirm);
    let p = pos(&run, t);
    step(&mut run, vec![click(p, true)]);
    let small = |run: &mut HeadlessRunner, events| {
        run.frame_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 180.))),
                events,
                focused: true,
                ..Default::default()
            },
            0.016,
        );
    };
    small(&mut run, vec![click(p, false)]);
    small(&mut run, vec![]);
    assert_eq!(ui(&run).targets.len(), 1);
    assert!(ui(&run).target_rect(t).is_none());
    assert_eq!(view(&run).node, "S5");
    let exit = pos(&run, Target::Story(Tool::Exit));
    small(&mut run, vec![Event::PointerMoved(exit), click(exit, true)]);
    small(&mut run, vec![click(exit, false)]);
    assert!(
        run.app()
            .world()
            .resources
            .expect::<trellia::prelude::AppExit>()
            .requested
    );
}

#[test]
fn l11_preview_load_from_s5_bookmark_returns_to_first_page() {
    let (_dir, mut run) = s5("book", KeyboardPolicy::Shared);
    press(&mut run, Target::Story(Tool::Cancel));
    press(&mut run, Target::Story(Tool::Save));
    settle(&mut run);
    press(&mut run, Target::Story(Tool::Reopen));
    press(&mut run, Target::Story(Tool::Confirm));
    settle(&mut run);
    assert_eq!(view(&run).node, "E1");
    press(&mut run, Target::Story(Tool::Restore));
    settle(&mut run);
    assert!(matches!(&view(&run).phase,ProfilePhase::Preview{node,..} if node=="S5"));
    press(&mut run, Target::Story(Tool::Confirm));
    settle(&mut run);
    assert_eq!(view(&run).node, "S5");
    assert!(view(&run).lit);
    assert_eq!(ui(&run).reader.page(), 0);
    assert!(ui(&run).target_rect(Target::Story(Tool::Confirm)).is_none());
}

#[test]
fn l2_conflicting_keys_block_automatic_navigation() {
    let (_dir, mut run) = launch("auto", KeyboardPolicy::Exclusive);
    let u = run
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>();
    u.settings.width = 1.;
    u.settings.font_size = 14.;
    u.settings.prefs.instant = true;
    u.reader.set_prefs(u.settings.prefs);
    step(&mut run, vec![]);
    step(&mut run, vec![]);
    // 首段末页通向选择，自动到期行为要在首个可自动推进的 S2 检验。
    for _ in 0..8 {
        if view(&run).node == "S2" {
            break;
        }
        step(&mut run, tap(Key::Enter));
        settle(&mut run);
    }
    assert_eq!(view(&run).node, "S2");
    let u = run
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>();
    u.settings.prefs.auto = true;
    u.reader.set_prefs(u.settings.prefs);
    let mut conflict = tap(Key::S);
    conflict.extend(tap(Key::L));
    run.frame_ui(
        RawInput {
            events: conflict,
            focused: true,
            ..Default::default()
        },
        6.,
    );
    assert_eq!(ui(&run).reader.phase(), Phase::Full);
    settle(&mut run);
    assert_eq!(view(&run).node, "S2");
    assert!(!view(&run).bookmark);
}

#[test]
fn l7_confirm_under_editor_has_no_effect() {
    let (_dir, mut run) = s5("editor", KeyboardPolicy::Exclusive);
    trellia::scene::add_ui_hook(run.app_mut(), |_, ctx| {
        egui::Area::new(Id::new("profile-editor"))
            .fixed_pos(Pos2::new(5., 5.))
            .show(ctx, |a| {
                a.text_edit_singleline(&mut String::new()).request_focus();
            });
    });
    step(&mut run, vec![]);
    step(&mut run, vec![]);
    step(&mut run, tap(Key::Tab));
    step(&mut run, tap(Key::Enter));
    press(&mut run, Target::Story(Tool::Confirm));
    settle(&mut run);
    assert_eq!(view(&run).node, "S5");
}
