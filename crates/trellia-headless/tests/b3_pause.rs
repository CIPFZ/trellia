//! B3 · 暂停来源与模拟时钟（UC-10、11、26、41、61、71、74）。
//! B4 按 ADR-014 区分请求与生效状态。
#![forbid(unsafe_code)]

use lane_demo::rules::{Walker, lane};
use trellia_core::{
    FrameInput, Input, InputEvent, Key, PauseReasons, SimulationControl, Time, Transform2D, Vec2,
    World,
};
use trellia_gfx::{Animator, DrawKind, Layer};
use trellia_headless::HeadlessRunner;
use trellia_scene::{Scene, SceneCommands, SceneStack, add_ui_hook};

const DT: f32 = Time::FIXED_DT;
const BATTLE: &[&str] = &["Battle"];
const MENU: &[&str] = &["Battle", "Paused"];

fn time(r: &HeadlessRunner) -> &Time {
    r.app().world().resources.expect::<Time>()
}

fn control(r: &HeadlessRunner) -> &SimulationControl {
    r.app().world().resources.expect::<SimulationControl>()
}

fn control_mut(r: &mut HeadlessRunner) -> &mut SimulationControl {
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SimulationControl>()
}

fn debug_pause(r: &mut HeadlessRunner, paused: bool) {
    let before = control(r).reasons();
    control_mut(r).set_debug_paused(paused);
    assert_eq!(control(r).pending_debug_pause(), Some(paused));
    assert_eq!(control(r).reasons(), before);
}

fn step(r: &mut HeadlessRunner) {
    control_mut(r).request_step();
    assert!(control(r).step_pending());
}

fn frame(r: &mut HeadlessRunner, dt: f32, events: Vec<InputEvent>) {
    r.frame_with(FrameInput {
        real_dt: dt,
        window_size_px: (1280, 720),
        events,
        ..Default::default()
    });
}

#[derive(Debug, PartialEq, Eq)]
struct State {
    stack: Vec<&'static str>,
    engine: u64,
    battle: u32,
    paused: bool,
    step_pending: bool,
}

fn state(r: &HeadlessRunner) -> State {
    let world = r.app().world();
    State {
        stack: world.resources.expect::<SceneStack>().names(),
        engine: time(r).fixed_tick,
        battle: lane(world).unwrap().1.tick,
        paused: control(r).is_paused(),
        step_pending: control(r).step_pending(),
    }
}

// 目标时钟同步。仅用于没有单独遮挡战斗的路径。
fn at(stack: &[&'static str], tick: u32, paused: bool) -> State {
    State {
        stack: stack.to_vec(),
        engine: u64::from(tick),
        battle: tick,
        paused,
        step_pending: false,
    }
}

fn running() -> HeadlessRunner {
    let mut r = HeadlessRunner::new(lane_demo::build_app(42));
    r.frames(10);
    assert_eq!(state(&r), at(BATTLE, 10, false));
    r
}

fn menu() -> HeadlessRunner {
    let mut r = running();
    r.press_key(Key::Escape);
    assert_eq!(state(&r), at(MENU, 11, true));
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            scene: true,
            ..Default::default()
        }
    );
    r
}

#[test]
fn menu_freezes_both_clocks_for_sixty_seconds() {
    let mut r = menu();
    frame(&mut r, 60.0, vec![]);
    assert_eq!(state(&r), at(MENU, 11, true));
    r.frame();
    assert_eq!(state(&r), at(MENU, 11, true));
    assert_eq!(time(&r).frame, 13);
}

#[test]
fn debug_only_step_is_consumed_once() {
    let mut r = running();
    debug_pause(&mut r, true);
    assert_eq!(state(&r), at(BATTLE, 10, false));
    step(&mut r);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 11, true));
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 11, true));
}

#[test]
fn menu_rejects_step_without_replaying_it_on_resume() {
    let mut r = menu();
    step(&mut r);
    r.frame();
    let blocked = state(&r);
    r.press_key(Key::Escape);
    let closed = state(&r);
    frame(&mut r, 0.0, vec![]);
    let idle = state(&r);
    r.frame();
    assert_eq!(
        [blocked, closed, idle, state(&r)],
        [
            at(MENU, 11, true),
            at(BATTLE, 11, false),
            at(BATTLE, 11, false),
            at(BATTLE, 12, false)
        ]
    );
}

#[test]
fn closing_menu_preserves_debug_pause() {
    let mut r = running();
    debug_pause(&mut r, true);
    r.press_key(Key::Escape);
    assert_eq!(state(&r), at(MENU, 10, true));
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            debug: true,
            scene: true,
            focus: false
        }
    );
    r.press_key(Key::Escape);
    let closed = state(&r);
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            debug: true,
            ..Default::default()
        }
    );
    r.frame();
    assert_eq!(
        [closed, state(&r)],
        [at(BATTLE, 10, true), at(BATTLE, 10, true)]
    );
}

#[test]
fn debug_resume_cannot_override_menu() {
    let mut r = menu();
    debug_pause(&mut r, false);
    r.frame();
    let first = state(&r);
    r.frame();
    assert_eq!([first, state(&r)], [at(MENU, 11, true), at(MENU, 11, true)]);
}

#[test]
fn popping_nested_menu_keeps_outer_freeze() {
    let mut r = menu();
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(lane_demo::PauseScene);
    r.frame();
    assert_eq!(state(&r), at(&["Battle", "Paused", "Paused"], 11, true));
    r.press_key(Key::Escape);
    let outer = state(&r);
    r.frame();
    let still = state(&r);
    r.press_key(Key::Escape);
    let closed = state(&r);
    r.frame();
    assert_eq!(
        [outer, still, closed, state(&r)],
        [
            at(MENU, 11, true),
            at(MENU, 11, true),
            at(BATTLE, 11, false),
            at(BATTLE, 12, false)
        ]
    );
}

#[derive(Default)]
struct UiClock(f64);

fn observe_ui(world: &mut World, ctx: &egui::Context) {
    world.resources.expect_mut::<UiClock>().0 = ctx.input(|i| i.time);
}

fn ui_time(r: &HeadlessRunner) -> f64 {
    r.app().world().resources.expect::<UiClock>().0
}

#[derive(Debug)]
struct Pose {
    current: Vec2,
    previous: Vec2,
    alpha: f32,
    drawn: Vec2,
    animation: (usize, u32),
}

fn pose(r: &HeadlessRunner) -> Pose {
    // tick 180 附近只有一个真实行者。核对 DrawList 中的矩形，不能只重算 lerp。
    let world = r.app().world();
    let mut query = world.query::<(&Walker, &Transform2D, &Animator)>();
    let mut walkers = query.iter();
    let (_, t, a) = walkers.next().unwrap();
    assert!(walkers.next().is_none());
    let drawn = r
        .last_draw_list()
        .iter()
        .find_map(|cmd| match &cmd.kind {
            DrawKind::Rect { rect, .. } if cmd.layer == Layer::WORLD => Some(rect.center()),
            _ => None,
        })
        .unwrap();
    let alpha = time(r).alpha;
    assert!(drawn.distance(t.lerp(alpha)) < 0.001);
    Pose {
        current: t.pos,
        previous: t.prev_pos,
        alpha,
        drawn,
        animation: (a.frame_index, a.ticks_in_frame),
    }
}

fn same_pose(a: &Pose, b: &Pose) {
    assert!(a.current.distance(b.current) < 1e-5);
    assert!(a.previous.distance(b.previous) < 1e-5);
    assert!((a.alpha - b.alpha).abs() < 1e-5);
    assert!(a.drawn.distance(b.drawn) < 1e-5);
    assert_eq!(a.animation, b.animation);
}

fn moving() -> HeadlessRunner {
    let mut r = running();
    r.app_mut().insert_resource(UiClock::default());
    add_ui_hook(r.app_mut(), observe_ui);
    r.frames(169);
    frame(&mut r, DT * 0.5, vec![]);
    assert_eq!(state(&r), at(BATTLE, 179, false));
    r
}

#[test]
fn frozen_pose_and_real_ui_time_survive_zero_tick_resume() {
    let mut r = moving();
    r.press_key(Key::Escape);
    assert_eq!(state(&r), at(MENU, 180, true));
    let before = pose(&r);
    assert!(before.current.distance(before.previous) > 0.5);
    assert!((before.alpha - 0.5).abs() < 1e-5);
    let start = ui_time(&r);
    frame(&mut r, 60.0, vec![]);
    let after = pose(&r);
    eprintln!(
        "60s 前后 {before:?} → {after:?}，UI {start} → {}",
        ui_time(&r)
    );
    assert_eq!(state(&r), at(MENU, 180, true));
    same_pose(&before, &after);
    assert!((ui_time(&r) - start - 60.0).abs() < 1e-8);
    assert!((time(&r).real_dt - 60.0).abs() < 1e-5);

    // 在零 dt 帧用真实菜单的 Update 继续。下一帧只加入新的 1/4 tick。
    frame(
        &mut r,
        0.0,
        vec![
            InputEvent::KeyPressed(Key::Space),
            InputEvent::KeyReleased(Key::Space),
        ],
    );
    assert_eq!(state(&r), at(BATTLE, 180, false));
    same_pose(&before, &pose(&r));
    frame(&mut r, DT * 0.25, vec![]);
    let resumed = pose(&r);
    assert_eq!(state(&r), at(BATTLE, 180, false));
    assert!((resumed.alpha - 0.75).abs() < 1e-5);
    assert!(resumed.current.distance(before.current) < 1e-5);
    assert!(resumed.previous.distance(before.previous) < 1e-5);
    assert_eq!(resumed.animation, before.animation);
    frame(&mut r, DT * 0.25, vec![]);
    let next = pose(&r);
    eprintln!("恢复后 {resumed:?} → {next:?}");
    assert_eq!(state(&r), at(BATTLE, 181, false));
    assert!(next.alpha.abs() < 1e-5 && next.previous.distance(before.current) < 1e-5);
    assert_ne!(next.animation, before.animation);
}

struct Cover;
impl Scene for Cover {
    fn name(&self) -> &'static str {
        "Cover"
    }
}

#[test]
fn blocking_lower_scene_alone_does_not_freeze_global_systems() {
    let mut r = moving();
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Cover);
    r.frame();
    assert_eq!(state(&r), at(&["Battle", "Cover"], 180, false));
    let before = pose(&r);
    r.frame();
    let after = pose(&r);
    eprintln!("只遮挡 {before:?} → {after:?}");
    assert_eq!(
        state(&r),
        State {
            engine: 181,
            ..at(&["Battle", "Cover"], 180, false)
        }
    );
    assert!(before.current.distance(after.current) < 1e-5);
    assert!(after.previous.distance(after.current) < 1e-5);
    assert!(after.drawn.distance(before.drawn) > 0.2);
    assert_ne!(before.animation, after.animation);
}

#[test]
fn focus_policy_off_cancels_input_without_pausing_or_resuming() {
    let mut r = running();
    r.frame_ui(egui::RawInput::default(), 0.0);
    for (paused, start) in [(false, 10), (true, 12)] {
        debug_pause(&mut r, paused);
        frame(&mut r, 0.0, vec![InputEvent::KeyPressed(Key::ArrowUp)]);
        assert!(
            r.app()
                .world()
                .resources
                .expect::<Input>()
                .key_down(Key::ArrowUp)
        );
        for (index, focused) in [false, true].into_iter().enumerate() {
            let mut raw = egui::RawInput {
                focused,
                events: vec![egui::Event::WindowFocused(focused)],
                ..Default::default()
            };
            raw.viewports.get_mut(&raw.viewport_id).unwrap().focused = Some(focused);
            r.frame_ui(raw, DT);
            let input = r.app().world().resources.expect::<Input>();
            assert_eq!(input.focused(), focused);
            assert!(!input.key_down(Key::ArrowUp));
            assert_eq!(input.key_just_released(Key::ArrowUp), !focused);
            let tick = if paused {
                start
            } else {
                start + index as u32 + 1
            };
            assert_eq!(state(&r), at(BATTLE, tick, paused));
        }
    }
}

#[test]
fn debug_step_preserves_fraction_and_ignores_wall_time() {
    let mut r = running();
    frame(&mut r, DT * 0.5, vec![]);
    debug_pause(&mut r, true);
    step(&mut r);
    frame(&mut r, 60.0, vec![]);
    assert_eq!(state(&r), at(BATTLE, 11, true));
    assert!((time(&r).alpha - 0.5).abs() < 1e-5);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 11, true));
}

#[test]
fn debug_resume_discards_sleep_gap_but_keeps_fraction() {
    let mut r = running();
    frame(&mut r, DT * 0.5, vec![]);
    debug_pause(&mut r, true);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 10, true));
    debug_pause(&mut r, false);
    frame(&mut r, 60.0, vec![]);
    let first = state(&r);
    let alpha = time(&r).alpha;
    eprintln!("调试恢复首帧 {first:?}，alpha={alpha}");
    frame(&mut r, DT * 0.5, vec![]);
    assert_eq!(
        [first, state(&r)],
        [at(BATTLE, 10, false), at(BATTLE, 11, false)]
    );
    assert!((alpha - 0.5).abs() < 1e-5);
}

#[test]
fn simultaneous_resume_and_step_cannot_force_a_tick() {
    let mut r = running();
    debug_pause(&mut r, true);
    r.frame();
    step(&mut r);
    debug_pause(&mut r, false);
    frame(&mut r, 0.0, vec![]);
    let first = state(&r);
    frame(&mut r, 0.0, vec![]);
    assert_eq!(
        [first, state(&r)],
        [at(BATTLE, 10, false), at(BATTLE, 10, false)]
    );
}

#[test]
fn normal_overload_caps_at_five_and_discards_backlog() {
    let mut r = running();
    frame(&mut r, 60.0, vec![]);
    assert_eq!(state(&r), at(BATTLE, 15, false));
    assert!(time(&r).alpha.abs() < 1e-5);
    frame(&mut r, 0.0, vec![]);
    assert_eq!(state(&r), at(BATTLE, 15, false));
}

#[test]
fn pure_step_ticks_has_no_frame_cap_or_ui_effect() {
    let mut r = running();
    r.app_mut().insert_resource(UiClock::default());
    add_ui_hook(r.app_mut(), observe_ui);
    frame(&mut r, DT * 0.5, vec![]);
    debug_pause(&mut r, true);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 10, true));
    let paused_ui = ui_time(&r);
    step(&mut r);
    let before = *time(&r);
    r.app_mut().step_ticks(7);
    assert_eq!(
        state(&r),
        State {
            step_pending: true,
            ..at(BATTLE, 17, true)
        }
    );
    assert_eq!(time(&r).frame, before.frame);
    assert!((ui_time(&r) - paused_ui).abs() < 1e-8);
    assert!((time(&r).alpha - before.alpha).abs() < 1e-5);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 18, true));
}

#[test]
fn debug_and_menu_together_reject_step() {
    let mut r = running();
    debug_pause(&mut r, true);
    r.press_key(Key::Escape);
    assert_eq!(state(&r), at(MENU, 10, true));
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            debug: true,
            scene: true,
            focus: false
        }
    );
    step(&mut r);
    r.frame();
    let first = state(&r);
    r.frame();
    assert_eq!([first, state(&r)], [at(MENU, 10, true), at(MENU, 10, true)]);
}

#[test]
fn step_while_running_cannot_replace_normal_ticks() {
    let mut r = running();
    step(&mut r);
    frame(&mut r, DT * 2.0, vec![]);
    assert_eq!(state(&r), at(BATTLE, 12, false));
}

#[test]
fn ui_continue_commits_without_a_fixed_tick() {
    // lane_demo 自带的是键盘继续。在同一个 Context 加一颗测试按钮，检查 UI → 场景命令。
    #[derive(Default)]
    struct Continue {
        center: egui::Pos2,
        clicks: usize,
    }
    fn button(world: &mut World, ctx: &egui::Context) {
        if world.resources.expect::<SceneStack>().top_name() != Some("Paused") {
            return;
        }
        egui::Area::new(egui::Id::new("B3 continue"))
            .fixed_pos(egui::pos2(200.0, 150.0))
            .movable(false)
            .show(ctx, |ui| {
                let response = ui.button("Continue");
                let control = world.resources.expect_mut::<Continue>();
                control.center = response.rect.center();
                if response.clicked() {
                    control.clicks += 1;
                    world.resources.expect_mut::<SceneCommands>().pop();
                }
            });
    }
    let mut r = menu();
    r.app_mut().insert_resource(Continue::default());
    add_ui_hook(r.app_mut(), button);
    for _ in 0..2 {
        r.frame_ui(egui::RawInput::default(), 0.0);
    }
    let pos = r.app().world().resources.expect::<Continue>().center;
    let click = |pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    r.frame_ui(
        egui::RawInput {
            events: vec![egui::Event::PointerMoved(pos), click(true), click(false)],
            ..Default::default()
        },
        0.0,
    );
    assert_eq!(r.app().world().resources.expect::<Continue>().clicks, 1);
    assert!(
        r.app()
            .world()
            .resources
            .expect::<Input>()
            .events()
            .is_empty()
    );
    assert_eq!(state(&r), at(MENU, 11, true));
    r.frame_ui(egui::RawInput::default(), 0.0);
    assert_eq!(state(&r), at(BATTLE, 11, false));
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 12, false));
}

#[test]
fn blocking_overlay_rejects_debug_step_even_without_freezing() {
    let mut r = running();
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Cover);
    frame(&mut r, 0.0, vec![]);
    debug_pause(&mut r, true);
    step(&mut r);
    r.frame();
    assert_eq!(state(&r), at(&["Battle", "Cover"], 10, true));
    assert!(!control(&r).reasons().scene);
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .pop();
    r.frames(2);
    assert_eq!(state(&r), at(BATTLE, 10, true));
    step(&mut r);
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 11, true));
}

#[test]
fn replace_and_clear_publish_only_the_final_stack_policy() {
    let mut r = menu();
    fn commands(r: &mut HeadlessRunner) -> &mut SceneCommands {
        r.app_mut()
            .world_mut()
            .resources
            .expect_mut::<SceneCommands>()
    }
    commands(&mut r).replace(lane_demo::PauseScene);
    r.frames(2);
    assert_eq!(state(&r), at(MENU, 11, true));
    commands(&mut r).replace(Cover);
    r.frame();
    assert_eq!(state(&r), at(&["Battle", "Cover"], 11, false));
    commands(&mut r).replace(lane_demo::PauseScene);
    frame(&mut r, 0.0, vec![]);
    assert_eq!(state(&r), at(MENU, 11, true));
    debug_pause(&mut r, true);
    commands(&mut r).clear();
    r.frame();
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            debug: true,
            ..Default::default()
        }
    );
    assert_eq!(r.app().world().resources.expect::<SceneStack>().depth(), 0);
    assert!(
        r.app()
            .world()
            .resources
            .expect::<trellia_core::AppExit>()
            .requested
    );
}

#[test]
fn focus_pause_discards_gap_and_preserves_half_tick() {
    let mut r = running();
    control_mut(&mut r).set_pause_on_focus_loss(true);
    frame(&mut r, DT * 0.5, vec![InputEvent::KeyPressed(Key::ArrowUp)]);
    frame(&mut r, DT, vec![InputEvent::Focused(false)]);
    assert!(
        r.app()
            .world()
            .resources
            .expect::<Input>()
            .key_just_released(Key::ArrowUp)
    );
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            focus: true,
            ..Default::default()
        }
    );
    assert_eq!(state(&r), at(BATTLE, 10, true));
    frame(&mut r, 60.0, vec![InputEvent::Focused(true)]);
    assert_eq!(state(&r), at(BATTLE, 10, false));
    assert!((time(&r).alpha - 0.5).abs() < 1e-5);
    assert!((time(&r).discarded_real_dt - 60.0).abs() < 1e-5);
    frame(&mut r, DT * 0.5, vec![]);
    assert_eq!(state(&r), at(BATTLE, 11, false));
    assert!(time(&r).discarded_real_dt.abs() < 1e-5);
}

#[test]
fn focus_policy_changes_and_debug_do_not_release_each_other() {
    let mut r = running();
    control_mut(&mut r).set_pause_on_focus_loss(true);
    debug_pause(&mut r, true);
    step(&mut r);
    frame(&mut r, DT, vec![InputEvent::Focused(false)]);
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            debug: true,
            scene: false,
            focus: true
        }
    );
    assert_eq!(state(&r), at(BATTLE, 10, true));
    frame(&mut r, DT, vec![InputEvent::Focused(true)]);
    assert_eq!(state(&r), at(BATTLE, 10, true));
    debug_pause(&mut r, false);
    frame(&mut r, DT, vec![InputEvent::Focused(false)]);
    assert_eq!(
        control(&r).reasons(),
        PauseReasons {
            focus: true,
            ..Default::default()
        }
    );
    control_mut(&mut r).set_pause_on_focus_loss(true);
    control_mut(&mut r).set_pause_on_focus_loss(false);
    frame(&mut r, 60.0, vec![]);
    assert_eq!(state(&r), at(BATTLE, 10, false));
    r.frame();
    assert_eq!(state(&r), at(BATTLE, 11, false));
}

#[test]
fn transient_focus_loss_rejects_step_and_delta_only_when_enabled() {
    for enabled in [true, false] {
        let mut r = running();
        control_mut(&mut r).set_pause_on_focus_loss(enabled);
        let events = vec![InputEvent::Focused(false), InputEvent::Focused(true)];
        frame(&mut r, DT, events.clone());
        assert_eq!(state(&r), at(BATTLE, if enabled { 10 } else { 11 }, false));
        step(&mut r);
        debug_pause(&mut r, true);
        frame(&mut r, DT, events);
        r.frame();
        assert_eq!(state(&r), at(BATTLE, if enabled { 10 } else { 12 }, true));
        assert!(!control(&r).reasons().focus);
    }
}

#[test]
fn startup_and_each_commit_sample_the_final_scene_state() {
    struct Switch(bool);
    impl Scene for Switch {
        fn name(&self) -> &'static str {
            "Switch"
        }
        fn freezes_simulation(&self) -> bool {
            self.0
        }
        fn update(&mut self, _: &mut World) {
            self.0 = !self.0;
        }
    }
    let mut app = trellia_core::App::new();
    app.add_plugin(trellia_scene::ScenePlugin::new(Switch(true)));
    app.step_ticks(0);
    assert!(
        app.world()
            .resources
            .expect::<SimulationControl>()
            .reasons()
            .scene
    );
    let mut r = HeadlessRunner::new(app);
    for (tick, frozen) in [(0, false), (1, true), (1, false), (2, true)] {
        r.frame();
        assert_eq!(time(&r).fixed_tick, tick);
        assert_eq!(control(&r).reasons().scene, frozen);
    }
}

#[test]
fn replay_relayout_cannot_consume_the_next_debug_step() {
    fn request_again(world: &mut World, ctx: &egui::Context) {
        let passes = world.resources.expect_mut::<u32>();
        *passes += 1;
        if *passes == 1 {
            world
                .resources
                .expect_mut::<SimulationControl>()
                .request_step();
            ctx.request_discard("B4 replay");
        }
    }
    let mut r = running();
    r.app_mut().insert_resource(0u32);
    add_ui_hook(r.app_mut(), request_again);
    debug_pause(&mut r, true);
    step(&mut r);
    r.frame_ui(egui::RawInput::default(), 0.0);
    assert_eq!(*r.app().world().resources.expect::<u32>(), 2);
    assert_eq!(time(&r).frame, 11);
    assert_eq!(
        state(&r),
        State {
            step_pending: true,
            ..at(BATTLE, 11, true)
        }
    );
    r.frame_ui(egui::RawInput::default(), 0.0);
    assert_eq!(state(&r), at(BATTLE, 12, true));
}
