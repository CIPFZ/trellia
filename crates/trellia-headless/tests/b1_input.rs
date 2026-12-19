//! B1 输入回归和 B2 egui 回放（UC-20、UC-40～42、UC-74、UC-87）。
#![forbid(unsafe_code)]

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use lane_demo::rules::{PendingPlacements, Turret, lane};
use trellia_core::{
    FrameInput, GameInputEvent, Input, InputEvent, Key, MouseButton, Time, Vec2, World,
};
use trellia_headless::HeadlessRunner;

const LEFT: MouseButton = MouseButton::Left;
const A: Pos2 = pos2(150.0, 400.0);
const B: Pos2 = pos2(250.0, 400.0);
const DT: f32 = Time::FIXED_DT;

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn edge(p: Pos2, pressed: bool) -> GameInputEvent {
    GameInputEvent::PointerButton {
        button: LEFT,
        pressed,
        pos: Some(Vec2::new(p.x, p.y)),
    }
}

fn click(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        button(pos, true),
        button(pos, false),
    ]
}

fn space(pressed: bool) -> Event {
    Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[derive(Default)]
struct Probe {
    overlay: bool,
    root: bool,
    focus: bool,
    focused: bool,
    text: String,
    clicks: usize,
    space_down: bool,
    pointer_down: bool,
    pointer_released: bool,
    pointer_hover: Option<Pos2>,
    passes: usize,
    time: f64,
    discard: bool,
}

// 与游戏同一 Context 的真实控件。按钮均覆盖格 0。
fn probe(world: &mut World, ctx: &egui::Context) {
    let p = world.resources.expect_mut::<Probe>();
    p.passes += 1;
    p.time = ctx.input(|i| i.time);
    p.space_down = ctx.input(|i| i.key_down(egui::Key::Space));
    p.pointer_down = ctx.input(|i| i.pointer.any_down());
    p.pointer_released = ctx.input(|i| i.pointer.any_released());
    p.pointer_hover = ctx.pointer_hover_pos();
    if p.discard && ctx.current_pass_index() == 0 {
        ctx.request_discard("B2 测试重排");
    }
    if p.overlay {
        egui::Area::new(egui::Id::new("b1"))
            .fixed_pos(pos2(110.0, 370.0))
            .movable(false)
            .show(ctx, |ui| {
                if ui
                    .add_sized([80.0, 60.0], egui::Button::new("UI"))
                    .clicked()
                {
                    p.clicks += 1;
                }
                let editor = ui.add(egui::TextEdit::singleline(&mut p.text).desired_width(70.0));
                if p.focus {
                    editor.request_focus();
                    p.focus = false;
                }
                p.focused = editor.has_focus();
            });
    }
    if p.root {
        let mut ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::new("root test"),
            egui::UiBuilder::new(),
        );
        if ui
            .put(
                egui::Rect::from_center_size(A, egui::vec2(80.0, 60.0)),
                egui::Button::new("Root"),
            )
            .clicked()
        {
            p.clicks += 1;
        }
    }
}

fn state(r: &HeadlessRunner) -> &Probe {
    r.app().world().resources.expect::<Probe>()
}
fn state_mut(r: &mut HeadlessRunner) -> &mut Probe {
    r.app_mut().world_mut().resources.expect_mut::<Probe>()
}

fn screen(width: f32, height: f32, ppp: f32, events: Vec<Event>) -> egui::RawInput {
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(width, height),
        )),
        events,
        ..Default::default()
    };
    for e in &raw.events {
        if let Event::WindowFocused(focus) = e {
            raw.focused = *focus;
        }
    }
    let vp = raw.viewports.get_mut(&raw.viewport_id).unwrap();
    vp.native_pixels_per_point = Some(ppp);
    vp.focused = Some(raw.focused);
    raw
}

fn send(r: &mut HeadlessRunner, events: Vec<Event>, dt: f32) {
    r.frame_ui(screen(1280.0, 720.0, 1.0, events), dt);
}

fn game() -> HeadlessRunner {
    HeadlessRunner::new(lane_demo::build_app(42))
}

fn with_probe() -> HeadlessRunner {
    let mut r = game();
    r.app_mut().insert_resource(Probe::default());
    trellia_scene::add_ui_hook(r.app_mut(), probe);
    r
}

fn ready(overlay: bool) -> HeadlessRunner {
    let mut r = with_probe();
    state_mut(&mut r).overlay = overlay;
    // 建立根区域和浮层布局，不推进固定 tick。
    send(&mut r, vec![], 0.0);
    send(&mut r, vec![], 0.0);
    r
}

fn input(r: &HeadlessRunner) -> &Input {
    r.app().world().resources.expect::<Input>()
}

fn pending(r: &HeadlessRunner) -> Vec<u8> {
    r.app()
        .world()
        .resources
        .expect::<PendingPlacements>()
        .0
        .clone()
}

fn board(world: &World) -> (Vec<u8>, u32) {
    let mut cells: Vec<_> = world.query::<&Turret>().iter().map(|t| t.cell).collect();
    cells.sort_unstable();
    (cells, lane(world).unwrap().1.money)
}

#[test]
fn direct_click_preserves_polling_and_next_tick_placement() {
    let mut r = game();
    let pos = lane_demo::cell_click_pos(0);
    r.click(pos);
    assert!(input(&r).mouse_just_pressed(LEFT) && input(&r).mouse_just_released(LEFT));
    assert!(!input(&r).mouse_down(LEFT));
    assert_eq!(input(&r).mouse_pos, Some(pos));
    assert_eq!(pending(&r), [0]);
    assert_eq!(board(r.app().world()), (vec![], 150));
    r.frame();
    assert!(!input(&r).mouse_just_pressed(LEFT) && !input(&r).mouse_just_released(LEFT));
    assert_eq!(input(&r).mouse_pos, Some(pos));
    assert_eq!(board(r.app().world()), (vec![0], 100));
}

#[test]
fn drag_across_frames_keeps_the_original_placement() {
    let mut r = ready(false);
    send(&mut r, vec![Event::PointerMoved(A), button(A, true)], DT);
    assert_eq!(pending(&r), [0]);
    send(&mut r, vec![Event::PointerMoved(B)], DT);
    assert!(input(&r).mouse_down(LEFT) && !input(&r).mouse_just_pressed(LEFT));
    assert_eq!(input(&r).mouse_pos, Some(lane_demo::cell_click_pos(1)));
    send(&mut r, vec![button(B, false)], DT);
    assert!(!input(&r).mouse_down(LEFT) && input(&r).mouse_just_released(LEFT));
    assert!(pending(&r).is_empty());
    assert_eq!(board(r.app().world()), (vec![0], 100));
}

#[test]
fn drag_uses_press_cell_and_keeps_hover_at_release() {
    let mut r = ready(false);
    let events = vec![
        Event::PointerMoved(A),
        button(A, true),
        Event::PointerMoved(B),
        button(B, false),
    ];
    send(&mut r, events, DT);
    assert_eq!(input(&r).mouse_pos, Some(lane_demo::cell_click_pos(1)));
    assert!(input(&r).mouse_just_pressed(LEFT) && input(&r).mouse_just_released(LEFT));
    assert!(!input(&r).mouse_down(LEFT));
    assert_eq!(input(&r).events(), &[edge(A, true), edge(B, false)]);
    let queued = pending(&r);
    send(&mut r, vec![], DT);
    assert_eq!((queued, board(r.app().world())), (vec![0], (vec![0], 100)));
}

#[test]
fn release_position_is_independent_of_hover() {
    let map = |release| {
        let mut events = vec![
            Event::PointerMoved(A),
            button(A, true),
            Event::PointerMoved(release),
            button(release, false),
        ];
        events.push(Event::PointerMoved(pos2(350.0, 400.0)));
        events
    };
    for release in [A, B] {
        let mut r = ready(false);
        send(&mut r, map(release), DT);
        assert_eq!(input(&r).mouse_pos, Some(Vec2::new(350.0, 400.0)));
        assert_eq!(input(&r).events(), &[edge(A, true), edge(release, false)]);
    }
}

// 在前两个零 tick 帧分别记录队列，第三帧执行首个 tick，第四帧检查没有重放。
fn two_clicks(same_frame: bool) {
    let mut r = ready(false);
    let mut first = click(A);
    let mut second = click(B);
    if same_frame {
        first.append(&mut second);
    }
    let mut queues = Vec::new();
    for events in [first, second] {
        send(&mut r, events, DT * 0.25);
        if same_frame && queues.is_empty() {
            assert_eq!(
                input(&r).events(),
                &[edge(A, true), edge(A, false), edge(B, true), edge(B, false)]
            );
        }
        let clicked = !same_frame || queues.is_empty();
        assert_eq!(input(&r).mouse_just_pressed(LEFT), clicked);
        assert_eq!(input(&r).mouse_just_released(LEFT), clicked);
        assert!(!input(&r).mouse_down(LEFT));
        assert_eq!(r.app().world().resources.expect::<Time>().fixed_tick, 0);
        assert_eq!(board(r.app().world()), (vec![], 150));
        queues.push(pending(&r));
    }
    send(&mut r, vec![], DT * 0.5);
    assert_eq!(r.app().world().resources.expect::<Time>().fixed_tick, 1);
    assert!(pending(&r).is_empty());
    let placed = board(r.app().world());
    send(&mut r, vec![], DT);
    assert_eq!(board(r.app().world()), placed);
    assert!(pending(&r).is_empty());
    let initial = if same_frame { vec![0, 1] } else { vec![0] };
    assert_eq!(
        (queues, placed),
        (vec![initial, vec![0, 1]], (vec![0, 1], 50))
    );
}

#[test]
fn separate_clicks_survive_two_tickless_frames() {
    two_clicks(false);
}

#[test]
fn same_frame_clicks_survive_two_tickless_frames() {
    two_clicks(true);
}

#[test]
fn dpi_and_letterbox_select_the_same_cell() {
    // 坐标为 egui 点，物理尺寸和逻辑落点分别核对，不用被测 Viewport 反算输入。
    for (width, height, ppp, point, size) in [
        (1280.0, 720.0, 1.0, A, (1280, 720)),
        (1280.0, 720.0, 1.5, A, (1920, 1080)),
        (960.0, 360.0, 2.0, pos2(235.0, 200.0), (1920, 720)),
    ] {
        let mut r = game();
        let raw = |events| screen(width, height, ppp, events);
        r.frame_ui(raw(vec![]), 0.0);
        r.frame_ui(raw(click(point)), DT);
        assert_eq!(
            input(&r).window_size_px,
            Vec2::new(size.0 as f32, size.1 as f32)
        );
        assert_eq!(
            input(&r).mouse_pos_px,
            Some(Vec2::new(point.x * ppp, point.y * ppp))
        );
        assert_eq!(input(&r).mouse_pos, Some(Vec2::new(150.0, 400.0)));
        assert_eq!(input(&r).events(), &[edge(A, true), edge(A, false)]);
        assert_eq!(pending(&r), [0]);
        r.frame_ui(raw(vec![]), DT);
        assert_eq!(board(r.app().world()), (vec![0], 100));
        if size == (1920, 720) {
            for x in [80.0, 880.0] {
                r.frame_ui(raw(click(pos2(x, 200.0))), DT);
                assert!(pending(&r).is_empty());
                r.frame_ui(raw(vec![]), DT);
                assert_eq!(board(r.app().world()), (vec![0], 100));
            }
        }
    }
}

#[test]
fn black_bar_click_then_hover_inside_does_not_place() {
    let raw = |events| screen(1920.0, 720.0, 1.0, events);
    let mut events = click(pos2(160.0, 400.0));
    events.push(Event::PointerMoved(pos2(470.0, 400.0)));
    let mut r = game();
    r.frame_ui(raw(vec![]), 0.0);
    r.frame_ui(raw(events), DT);
    assert_eq!(input(&r).mouse_pos, Some(lane_demo::cell_click_pos(0)));
    assert!(pending(&r).is_empty());
    assert_eq!(
        input(&r).events(),
        &[true, false].map(|pressed| GameInputEvent::PointerButton {
            button: LEFT,
            pressed,
            pos: None,
        })
    );
    r.frame_ui(raw(vec![]), DT);
    assert_eq!(board(r.app().world()), (vec![], 150));
}

fn interrupted_press(lost_focus: bool) {
    let mut r = ready(false);
    send(
        &mut r,
        vec![Event::PointerMoved(A), button(A, true), space(true)],
        DT,
    );
    assert!(input(&r).mouse_down(LEFT) && input(&r).key_down(Key::Space));
    assert_eq!(pending(&r), [0]);
    let (interrupt, resume) = if lost_focus {
        (
            Event::WindowFocused(false),
            vec![Event::WindowFocused(true), Event::PointerMoved(B)],
        )
    } else {
        (Event::PointerGone, vec![Event::PointerMoved(B)])
    };
    let held = |r: &HeadlessRunner| (input(r).mouse_down(LEFT), input(r).key_down(Key::Space));
    send(&mut r, vec![interrupt], DT);
    let during = held(&r);
    assert!(input(&r).mouse_just_released(LEFT));
    assert_eq!(input(&r).key_just_released(Key::Space), lost_focus);
    assert_eq!(
        input(&r).events(),
        &[if lost_focus {
            GameInputEvent::Focused(false)
        } else {
            GameInputEvent::PointerGone
        }]
    );
    if !lost_focus {
        assert!(input(&r).mouse_pos.is_none());
    }
    send(&mut r, resume, DT);
    let after = held(&r);
    assert!(!input(&r).mouse_just_released(LEFT) && !input(&r).key_just_released(Key::Space));
    assert!(!input(&r).mouse_just_pressed(LEFT) && !input(&r).key_just_pressed(Key::Space));
    assert!(pending(&r).is_empty());
    assert_eq!(board(r.app().world()), (vec![0], 100));
    // 没有收到窗口外的释放，恢复后第一次真实点击仍应有效。
    send(&mut r, click(B), DT);
    send(&mut r, vec![space(false)], DT);
    let expected = (false, !lost_focus);
    assert_eq!(
        (during, after, board(r.app().world())),
        (expected, expected, (vec![0, 1], 50))
    );
}

#[test]
fn pointer_gone_cancels_mouse_only() {
    interrupted_press(false);
}

#[test]
fn focus_loss_cancels_mouse_and_keyboard() {
    interrupted_press(true);
}

#[test]
fn ui_press_is_blocked_and_game_release_over_ui_is_forwarded() {
    let mut r = ready(true);
    send(&mut r, click(A), DT);
    assert_eq!(state(&r).clicks, 1, "点击次数");
    assert!(input(&r).events().is_empty());
    assert!(!input(&r).mouse_just_pressed(LEFT));
    assert!(pending(&r).is_empty());
    send(&mut r, vec![Event::PointerMoved(B), button(B, true)], DT);
    assert!(input(&r).mouse_down(LEFT));
    assert_eq!(pending(&r), [1]);
    send(&mut r, vec![Event::PointerMoved(A), button(A, false)], DT);
    assert_eq!(input(&r).events(), &[edge(A, false)]);
    assert!(!input(&r).mouse_down(LEFT) && input(&r).mouse_just_released(LEFT));
    assert!(pending(&r).is_empty());
    assert_eq!(board(r.app().world()), (vec![1], 100));
}

#[test]
fn ui_click_then_hover_in_game_does_not_place() {
    let mut r = ready(true);
    let mut events = click(A);
    events.push(Event::PointerMoved(B));
    send(&mut r, events, DT);
    assert_eq!(input(&r).mouse_pos, Some(lane_demo::cell_click_pos(1)));
    assert!(input(&r).events().is_empty());
    assert_eq!(state(&r).clicks, 1);
    let queued = pending(&r);
    send(&mut r, vec![], DT);
    assert_eq!((queued, board(r.app().world())), (vec![], (vec![], 150)));
}

#[test]
fn keyboard_capture_still_allows_game_key_release() {
    let mut r = ready(true);
    send(&mut r, vec![space(true)], DT);
    assert!(input(&r).key_down(Key::Space));
    state_mut(&mut r).focus = true;
    send(&mut r, vec![], DT);
    assert!(state(&r).focused);
    send(&mut r, vec![space(false)], DT);
    assert!(state(&r).focused);
    assert_eq!(
        input(&r).events(),
        &[GameInputEvent::KeyReleased(Key::Space)]
    );
    assert_eq!(
        (
            input(&r).key_down(Key::Space),
            input(&r).key_just_released(Key::Space)
        ),
        (false, true)
    );
}

#[test]
fn reversed_click_order_is_observable_with_identical_hover() {
    let map = |first, second| {
        let mut events = click(first);
        events.extend(click(second));
        events.push(Event::PointerMoved(pos2(350.0, 400.0)));
        events
    };
    for (first, second, expected) in [(A, B, [0, 1]), (B, A, [1, 0])] {
        let mut r = ready(false);
        send(&mut r, map(first, second), DT);
        assert_eq!(input(&r).mouse_pos, Some(Vec2::new(350.0, 400.0)));
        assert_eq!(
            input(&r).events(),
            &[
                edge(first, true),
                edge(first, false),
                edge(second, true),
                edge(second, false)
            ]
        );
        assert_eq!(pending(&r), expected);
    }
}

#[test]
fn invalid_positions_do_not_place_and_release_still_works() {
    let mut r = game();
    for (size, pos_px) in [
        ((0, 720), Some(Vec2::new(150.0, 400.0))),
        ((1280, 720), None),
    ] {
        r.frame_with(FrameInput {
            window_size_px: size,
            mouse_pos_px: Some((150.0, 400.0)),
            events: vec![InputEvent::PointerButton {
                button: LEFT,
                pressed: true,
                pos_px,
            }],
            ..Default::default()
        });
        assert!(pending(&r).is_empty());
        r.frame_with(FrameInput {
            window_size_px: (0, 0),
            events: vec![InputEvent::PointerButton {
                button: LEFT,
                pressed: false,
                pos_px: None,
            }],
            ..Default::default()
        });
        assert!(!input(&r).mouse_down(LEFT));
        assert!(input(&r).mouse_just_released(LEFT));
        assert_eq!(
            input(&r).events(),
            &[GameInputEvent::PointerButton {
                button: LEFT,
                pressed: false,
                pos: None
            }]
        );
    }
}

#[test]
fn tickless_then_five_ticks_take_the_queue_once() {
    use trellia_core::{App, Stage};

    fn observe(world: &mut World) {
        let count = world.resources.expect::<PendingPlacements>().0.len();
        world.resources.expect_mut::<Vec<usize>>().push(count);
    }
    // 将观察系统排在真实战斗系统之前，逐 tick 检查队列，不靠重复放置失败来判定。
    let mut app = App::new();
    app.add_plugin(trellia_assets::AssetsPlugin::default())
        .add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)))
        .add_plugin(trellia_audio::AudioPlugin)
        .add_plugin(lane_demo::LanePlugin)
        .insert_resource(Vec::<usize>::new())
        .add_system(Stage::FixedUpdate, observe)
        .add_plugin(trellia_scene::ScenePlugin::new(lane_demo::BattleScene {
            seed: 42,
        }));
    let mut r = HeadlessRunner::new(app);
    send(&mut r, vec![], 0.0);
    let mut both = click(B);
    both.extend(click(A));
    send(&mut r, both, DT * 0.25);
    send(&mut r, vec![], DT * 0.25);
    assert_eq!(pending(&r), [1, 0]);
    assert_eq!(r.app().world().resources.expect::<Time>().fixed_tick, 0);
    send(&mut r, vec![], DT * 4.5);
    assert_eq!(r.app().world().resources.expect::<Time>().fixed_tick, 5);
    assert_eq!(
        r.app().world().resources.expect::<Vec<usize>>(),
        &[2, 0, 0, 0, 0]
    );
    assert_eq!(board(r.app().world()), (vec![0, 1], 50));
    assert!(input(&r).events().is_empty() && pending(&r).is_empty());
}

#[test]
fn late_release_after_focus_loss_is_not_a_second_release() {
    let mut r = ready(false);
    send(
        &mut r,
        vec![button(A, true), space(true), Event::WindowFocused(false)],
        DT,
    );
    assert_eq!(
        input(&r).events(),
        &[
            edge(A, true),
            GameInputEvent::KeyPressed(Key::Space),
            GameInputEvent::Focused(false)
        ]
    );
    assert!(input(&r).mouse_just_released(LEFT) && input(&r).key_just_released(Key::Space));
    send(
        &mut r,
        vec![Event::WindowFocused(true), button(B, false), space(false)],
        DT,
    );
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(true)]);
    assert!(!input(&r).mouse_just_released(LEFT) && !input(&r).key_just_released(Key::Space));
    assert_eq!(board(r.app().world()), (vec![0], 100));
}

#[test]
fn game_click_then_hover_over_ui_still_places_in_game() {
    let mut r = ready(true);
    let mut events = click(B);
    events.push(Event::PointerMoved(A));
    send(&mut r, events, DT);
    assert_eq!(input(&r).events(), &[edge(B, true), edge(B, false)]);
    assert_eq!(pending(&r), [1]);
    assert_eq!(state(&r).clicks, 0);
}

#[test]
fn ui_drag_to_game_across_frames_never_releases_in_game() {
    let mut r = ready(true);
    send(&mut r, vec![Event::PointerMoved(A), button(A, true)], DT);
    assert!(input(&r).events().is_empty());
    send(&mut r, vec![Event::PointerMoved(B), button(B, false)], DT);
    assert!(input(&r).events().is_empty());
    assert_eq!(board(r.app().world()), (vec![], 150));
}

#[test]
fn root_button_and_new_overlay_block_game() {
    for overlay in [false, true] {
        let mut r = ready(false);
        state_mut(&mut r).overlay = overlay;
        state_mut(&mut r).root = !overlay;
        send(&mut r, vec![], DT);
        if overlay {
            // Area 首次仅测量，控件尚不可交互。这时验证不会穿透，然后在可见帧再点一次。
            send(&mut r, click(A), DT);
            assert!(input(&r).events().is_empty() && pending(&r).is_empty());
            assert_eq!(state(&r).clicks, 0);
        }
        send(&mut r, vec![Event::PointerMoved(A), button(A, true)], DT);
        assert!(pending(&r).is_empty() && input(&r).events().is_empty());
        send(&mut r, vec![button(A, false)], DT);
        assert_eq!(state(&r).clicks, 1, "overlay={overlay}");
        assert!(input(&r).events().is_empty());
        assert_eq!(board(r.app().world()), (vec![], 150));
    }
}

#[test]
fn text_edit_receives_text_but_not_game_key_presses() {
    let mut r = ready(true);
    state_mut(&mut r).focus = true;
    send(&mut r, vec![], DT);
    send(
        &mut r,
        vec![space(true), Event::Text("abc".into()), space(false)],
        DT,
    );
    assert_eq!(state(&r).text, "abc");
    assert!(input(&r).events().is_empty() && !input(&r).key_just_pressed(Key::Space));
}

#[test]
fn layout_changes_block_new_presses_for_one_frame_only() {
    let mut r = game();
    for (width, ppp, point) in [
        (1280.0, 1.0, A),
        (1280.0, 2.0, B),
        (1920.0, 2.0, pos2(670.0, 400.0)),
    ] {
        let raw = || screen(width, 720.0, ppp, click(point));
        r.frame_ui(raw(), DT);
        assert!(pending(&r).is_empty());
        assert!(input(&r).events().is_empty());
        r.frame_ui(raw(), DT);
        assert_eq!(pending(&r).len(), 1);
    }
    r.frame_ui(screen(1920.0, 720.0, 2.0, vec![]), DT);
    assert_eq!(board(r.app().world()), (vec![0, 1, 2], 0));
}

#[test]
fn discarded_pass_advances_once_and_time_tracks_dt() {
    let mut r = ready(false);
    state_mut(&mut r).discard = true;
    let n = state(&r).passes;
    let f = r.app().world().resources.expect::<Time>().frame;
    send(&mut r, click(B), DT * 2.0);
    assert_eq!(state(&r).passes, n + 2);
    assert_eq!(r.app().world().resources.expect::<Time>().frame, f + 1);
    assert_eq!(r.app().world().resources.expect::<Time>().fixed_tick, 2);
    assert_eq!(pending(&r), [1]);
    assert_eq!(input(&r).events(), &[edge(B, true), edge(B, false)]);
    send(&mut r, vec![], DT * 0.25);
    assert!((state(&r).time - f64::from(DT) * 2.25).abs() < 1e-8);
    assert!(input(&r).events().is_empty());
}

#[test]
fn mixed_ui_and_game_clicks_in_one_frame_have_one_owner_each() {
    for (first, second) in [(A, B), (B, A)] {
        let mut r = ready(true);
        let mut events = click(first);
        events.extend(click(second));
        send(&mut r, events, DT);
        assert_eq!(input(&r).events(), &[edge(B, true), edge(B, false)]);
        assert_eq!(pending(&r), [1]);
        assert_eq!(state(&r).clicks, 1);
        send(&mut r, vec![], DT);
        assert_eq!(board(r.app().world()), (vec![1], 100));
        assert_eq!(state(&r).clicks, 1);
    }
}

#[test]
fn late_mouse_release_after_leaving_is_ignored() {
    let mut r = ready(false);
    send(&mut r, vec![button(A, true), Event::PointerGone], DT);
    assert_eq!(
        input(&r).events(),
        &[edge(A, true), GameInputEvent::PointerGone]
    );
    assert!(input(&r).mouse_just_released(LEFT));
    send(&mut r, vec![button(B, false)], DT);
    assert!(input(&r).events().is_empty() && !input(&r).mouse_just_released(LEFT));
    assert_eq!(board(r.app().world()), (vec![0], 100));
}

#[test]
fn release_survives_dpi_change_and_direct_click_uses_updated_viewport() {
    let mut r = ready(false);
    send(&mut r, vec![button(A, true)], DT);
    r.frame_ui(
        screen(960.0, 360.0, 2.0, vec![button(pos2(285.0, 200.0), false)]),
        DT,
    );
    assert_eq!(input(&r).events(), &[edge(B, false)]);
    r.click(lane_demo::cell_click_pos(1));
    assert_eq!(input(&r).mouse_pos_px, Some(Vec2::new(570.0, 400.0)));
    assert_eq!(input(&r).events(), &[edge(B, true), edge(B, false)]);
    assert_eq!(pending(&r), [1]);
}

#[test]
fn preupdate_observes_half_open_edges_even_when_registered_before_gfx() {
    use trellia_core::{App, Stage};
    let mut app = App::new();
    app.add_system(Stage::PreUpdate, |world| {
        let i = world.resources.expect::<Input>();
        assert_eq!(i.mouse_pos, Some(Vec2::new(-1.0, 0.0)));
        assert_eq!(
            i.presses(LEFT).collect::<Vec<_>>(),
            [Vec2::ZERO, Vec2::new(1279.0, 719.0)]
        );
        assert_eq!(i.events().len(), 8);
    });
    app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)));
    let events = [(320.0, 0.0), (1599.0, 719.0), (1600.0, 0.0), (320.0, 720.0)]
        .into_iter()
        .flat_map(|(x, y)| {
            [true, false].map(|pressed| InputEvent::PointerButton {
                button: LEFT,
                pressed,
                pos_px: Some(Vec2::new(x, y)),
            })
        })
        .collect();
    app.frame(FrameInput {
        real_dt: 0.0,
        window_size_px: (1920, 720),
        mouse_pos_px: Some((319.0, 0.0)),
        events,
    });
}

#[test]
fn focus_snapshot_cancels_once_and_is_local_to_each_runner() {
    let mut r = ready(false);
    let mut other = ready(false);
    for runner in [&mut r, &mut other] {
        send(runner, vec![space(true), button(A, true)], 0.0);
    }
    // 后端只有整帧焦点状态，没有 WindowFocused 事件。
    let mut raw = screen(1280.0, 720.0, 1.0, vec![]);
    raw.focused = false;
    r.frame_ui(raw.clone(), 0.0);
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(false)]);
    assert!(input(&r).mouse_just_released(LEFT) && input(&r).key_just_released(Key::Space));
    r.frame_ui(raw, 0.0);
    assert!(input(&r).events().is_empty());
    assert!(!input(&r).mouse_just_released(LEFT) && !input(&r).key_just_released(Key::Space));
    send(&mut other, vec![space(false), button(B, false)], 0.0);
    assert_eq!(
        input(&other).events(),
        &[GameInputEvent::KeyReleased(Key::Space), edge(B, false)]
    );
    send(&mut r, vec![space(false), button(B, false)], 0.0);
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(true)]);
}

#[test]
fn direct_idle_frame_does_not_swallow_focus_recovery() {
    let mut r = ready(false);
    send(&mut r, vec![Event::WindowFocused(false)], DT);
    r.frame();
    send(&mut r, click(A), DT);
    assert_eq!(
        input(&r).events(),
        &[GameInputEvent::Focused(true), edge(A, true), edge(A, false)]
    );
    assert_eq!(pending(&r), [0]);
}

fn direct(r: &mut HeadlessRunner, events: Vec<InputEvent>) {
    r.frame_with(FrameInput {
        real_dt: 0.0,
        window_size_px: (1280, 720),
        events,
        ..Default::default()
    });
}

#[test]
fn direct_focus_loss_then_ui_snapshot_recovers_before_click() {
    let mut r = ready(false);
    direct(&mut r, vec![InputEvent::Focused(false)]);
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(false)]);

    // 仅通过快照恢复，第一帧的真实点击必须紧随恢复事件。
    send(&mut r, click(B), 0.0);
    assert_eq!(
        (input(&r).events(), pending(&r)),
        (
            [GameInputEvent::Focused(true), edge(B, true), edge(B, false)].as_slice(),
            vec![1]
        )
    );
    assert_eq!(board(r.app().world()), (vec![], 150));
    for _ in 0..2 {
        send(&mut r, vec![], DT);
        assert!(input(&r).events().is_empty() && pending(&r).is_empty());
        assert_eq!(board(r.app().world()), (vec![1], 100));
    }
}

#[test]
fn direct_focus_recovery_then_ui_snapshot_cancels_key_once() {
    let mut r = ready(false);
    send(&mut r, vec![Event::WindowFocused(false)], 0.0);
    direct(
        &mut r,
        vec![
            InputEvent::Focused(true),
            InputEvent::KeyPressed(Key::Space),
        ],
    );
    assert!(input(&r).key_down(Key::Space));
    assert_eq!(
        input(&r).events(),
        &[
            GameInputEvent::Focused(true),
            GameInputEvent::KeyPressed(Key::Space)
        ]
    );

    // 仅快照失焦，根 viewport 和 RawInput 的焦点值一致。
    let mut raw = screen(1280.0, 720.0, 1.0, vec![]);
    raw.focused = false;
    raw.viewports.get_mut(&raw.viewport_id).unwrap().focused = Some(false);
    r.frame_ui(raw.clone(), 0.0);
    let key_state = |r: &HeadlessRunner| {
        (
            input(r).key_down(Key::Space),
            input(r).key_just_released(Key::Space),
        )
    };
    assert_eq!(
        (input(&r).events(), key_state(&r)),
        ([GameInputEvent::Focused(false)].as_slice(), (false, true))
    );
    r.frame_ui(raw, 0.0);
    assert!(input(&r).events().is_empty());
    assert_eq!(key_state(&r), (false, false));
    send(&mut r, vec![space(false)], 0.0);
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(true)]);
    assert_eq!(key_state(&r), (false, false));
}

#[test]
fn first_ui_snapshot_uses_focus_from_before_registration() {
    let mut r = game();
    direct(&mut r, vec![InputEvent::Focused(false)]);
    direct(&mut r, vec![]);
    assert!(input(&r).events().is_empty());
    send(&mut r, vec![], 0.0);
    assert_eq!(input(&r).events(), &[GameInputEvent::Focused(true)]);
    assert!(pending(&r).is_empty());
    send(&mut r, click(A), 0.0);
    assert_eq!(input(&r).events(), &[edge(A, true), edge(A, false)]);
    assert_eq!(pending(&r), [0]);
}

#[test]
fn explicit_ui_focus_edges_keep_their_order_after_direct_loss() {
    let mut r = ready(false);
    direct(&mut r, vec![InputEvent::Focused(false)]);
    send(
        &mut r,
        vec![
            space(true),
            Event::WindowFocused(true),
            space(true),
            Event::WindowFocused(false),
            space(false),
            Event::WindowFocused(true),
        ],
        0.0,
    );
    assert_eq!(
        input(&r).events(),
        &[
            GameInputEvent::Focused(true),
            GameInputEvent::KeyPressed(Key::Space),
            GameInputEvent::Focused(false),
            GameInputEvent::Focused(true),
        ]
    );
    assert!(!input(&r).key_down(Key::Space) && input(&r).key_just_released(Key::Space));
}

fn hold_ui_button() -> HeadlessRunner {
    let mut r = ready(true);
    send(&mut r, vec![Event::PointerMoved(A), button(A, true)], DT);
    assert_eq!(state(&r).clicks, 0);
    assert!(state(&r).pointer_down);
    assert!(input(&r).events().is_empty() && pending(&r).is_empty());
    r
}

fn direct_focus_cycle(r: &mut HeadlessRunner) {
    direct(r, vec![InputEvent::Focused(false)]);
    direct(r, vec![InputEvent::Focused(true)]);
}

// B2.2 的七个变体都从同一真实按钮按下开始，核对控件、游戏事件和下一 tick 的结果。
fn check_cancelled_ui_press(recover: bool, interrupt: impl FnOnce(&mut HeadlessRunner)) {
    let mut r = hold_ui_button();
    interrupt(&mut r);
    assert_eq!(state(&r).clicks, 0, "取消或迟到松开不能确认 A");
    assert!(pending(&r).is_empty());
    assert_eq!(input(&r).focused(), !recover);
    send(&mut r, click(B), DT);
    let mut expected = Vec::new();
    if recover {
        expected.push(GameInputEvent::Focused(true));
    }
    expected.extend([edge(B, true), edge(B, false)]);
    let after_click = (state(&r).clicks, input(&r).events().to_vec(), pending(&r));
    send(&mut r, vec![], DT);
    assert_eq!(
        (after_click, state(&r).clicks, board(r.app().world())),
        ((0, expected, vec![1]), 0, (vec![1], 100))
    );
    assert!(input(&r).events().is_empty() && pending(&r).is_empty());
}

#[test]
fn ui_hold_direct_loss_then_snapshot_recovery() {
    check_cancelled_ui_press(true, |r| direct(r, vec![InputEvent::Focused(false)]));
}

#[test]
fn ui_hold_explicit_ui_focus_cycle() {
    check_cancelled_ui_press(false, |r| {
        send(
            r,
            vec![Event::WindowFocused(false), Event::WindowFocused(true)],
            DT,
        );
    });
}

#[test]
fn ui_hold_direct_focus_cycle_across_frames() {
    check_cancelled_ui_press(false, direct_focus_cycle);
}

#[test]
fn ui_hold_direct_focus_cycle_in_one_frame() {
    check_cancelled_ui_press(false, |r| {
        direct(
            r,
            vec![InputEvent::Focused(false), InputEvent::Focused(true)],
        );
    });
}

#[test]
fn ui_hold_direct_focus_cycle_then_idle_replay() {
    check_cancelled_ui_press(false, |r| {
        direct_focus_cycle(r);
        send(r, vec![], DT);
    });
}

#[test]
fn ui_hold_direct_pointer_gone() {
    check_cancelled_ui_press(false, |r| direct(r, vec![InputEvent::PointerGone]));
}

#[test]
fn ui_hold_direct_focus_cycle_then_late_release() {
    check_cancelled_ui_press(false, |r| {
        direct_focus_cycle(r);
        send(r, vec![button(A, false)], DT);
        assert!(input(r).events().is_empty() && !input(r).mouse_just_released(LEFT));
    });
}

#[test]
fn ui_hold_survives_idle_direct_frame_and_confirms_once() {
    let mut r = hold_ui_button();
    direct(&mut r, vec![]);
    assert_eq!(state(&r).clicks, 0);
    send(&mut r, vec![button(A, false)], DT);
    assert_eq!(state(&r).clicks, 1);
    assert!(input(&r).events().is_empty() && pending(&r).is_empty());
    send(&mut r, vec![], DT);
    assert_eq!(state(&r).clicks, 1);
    assert_eq!(board(r.app().world()), (vec![], 150));
}

#[test]
fn direct_cancel_resets_egui_without_release_and_allows_a_new_ui_click() {
    for cancel in [
        InputEvent::Focused(false),
        InputEvent::PointerGone,
        InputEvent::CancelHeld,
    ] {
        let mut r = hold_ui_button();
        direct(&mut r, vec![cancel]);
        assert!(!state(&r).pointer_down && !state(&r).pointer_released);
        assert_eq!(state(&r).clicks, 0);
        send(&mut r, vec![button(A, false)], DT);
        assert!(!state(&r).pointer_released);
        assert_eq!(state(&r).clicks, 0);
        send(&mut r, click(A), DT);
        assert_eq!(state(&r).clicks, 1);
        assert!(input(&r).events().is_empty() && pending(&r).is_empty());
    }
}

#[test]
fn explicit_cancel_clears_ui_and_game_keys_without_release() {
    let mut r = ready(false);
    send(&mut r, vec![space(true)], DT);
    assert!(state(&r).space_down && input(&r).key_down(Key::Space));
    direct(&mut r, vec![InputEvent::CancelHeld]);
    assert!(!state(&r).space_down && !input(&r).key_down(Key::Space));
    assert!(!input(&r).key_just_released(Key::Space));
    send(&mut r, vec![space(true)], DT);
    assert!(state(&r).space_down && input(&r).key_just_pressed(Key::Space));
}

#[test]
fn direct_pointer_gone_discards_deferred_hover_and_preserves_keys() {
    let mut r = ready(true);
    let mut events = vec![space(true)];
    events.extend(click(A));
    events.push(Event::PointerMoved(B));
    send(&mut r, events, DT);
    assert_eq!(state(&r).clicks, 1);
    direct(&mut r, vec![InputEvent::PointerGone]);
    assert_eq!(state(&r).pointer_hover, None);
    send(&mut r, vec![], DT);
    assert_eq!(state(&r).pointer_hover, None);
    assert!(input(&r).mouse_pos.is_none() && input(&r).key_down(Key::Space));
    send(&mut r, vec![space(false)], DT);
    assert_eq!(
        input(&r).events(),
        &[GameInputEvent::KeyReleased(Key::Space)]
    );
}

#[test]
fn ui_cancellation_discards_both_held_and_unprocessed_presses() {
    for same_frame in [false, true] {
        for cancel in [Event::PointerGone, Event::WindowFocused(false)] {
            let mut r = ready(true);
            let mut events = vec![Event::PointerMoved(A), button(A, true)];
            if !same_frame {
                send(&mut r, std::mem::take(&mut events), DT);
            }
            events.push(cancel);
            send(&mut r, events, DT);
            assert!(!state(&r).pointer_down && !state(&r).pointer_released);
            send(&mut r, vec![button(A, false)], DT);
            assert_eq!(state(&r).clicks, 0);
            assert!(!state(&r).pointer_down && !state(&r).pointer_released);
            assert!(pending(&r).is_empty());
        }
    }
}

#[test]
fn ui_release_before_cancellation_keeps_the_completed_click() {
    for cancel in [Event::PointerGone, Event::WindowFocused(false)] {
        let mut r = hold_ui_button();
        send(&mut r, vec![button(A, false), cancel], DT);
        assert_eq!(state(&r).clicks, 1);
        assert!(!state(&r).pointer_down && pending(&r).is_empty());
        send(&mut r, vec![], DT);
        assert_eq!(state(&r).clicks, 1);
    }
}

#[test]
fn direct_click_reaches_only_game_and_preserves_an_active_ui_press() {
    let mut r = hold_ui_button();
    r.click(lane_demo::cell_click_pos(0));
    assert_eq!(input(&r).events(), &[edge(A, true), edge(A, false)]);
    assert_eq!(pending(&r), [0]);
    assert!(state(&r).pointer_down && !state(&r).pointer_released);
    assert_eq!(state(&r).clicks, 0);
    send(&mut r, vec![button(A, false)], DT);
    assert_eq!(state(&r).clicks, 1);
    assert_eq!(board(r.app().world()), (vec![0], 100));
    assert!(pending(&r).is_empty() && input(&r).events().is_empty());
}

#[test]
fn direct_cancel_releases_all_ui_buttons_only_in_its_own_context() {
    let mut r = hold_ui_button();
    let mut other = hold_ui_button();
    let secondary = |pressed| Event::PointerButton {
        pos: A,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    send(&mut r, vec![secondary(true)], DT);
    direct(&mut r, vec![InputEvent::PointerGone]);
    direct(&mut r, vec![InputEvent::PointerGone]);
    assert!(!state(&r).pointer_down && !state(&r).pointer_released);
    send(&mut r, click(B), DT);
    assert_eq!(input(&r).events(), &[edge(B, true), edge(B, false)]);
    assert_eq!(pending(&r), [1]);
    send(&mut r, vec![secondary(false), button(A, false)], DT);
    assert!(input(&r).events().is_empty() && !state(&r).pointer_released);
    assert_eq!(state(&r).clicks, 0);
    assert_eq!(board(r.app().world()), (vec![1], 100));
    send(&mut other, vec![button(A, false)], DT);
    assert_eq!(state(&other).clicks, 1);
    assert!(pending(&other).is_empty());
}

#[test]
fn explicit_cancel_also_clears_unmapped_ui_buttons() {
    let mut r = ready(true);
    let extra = Event::PointerButton {
        pos: A,
        button: PointerButton::Extra1,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    send(&mut r, vec![Event::PointerMoved(A), extra], DT);
    assert!(state(&r).pointer_down && input(&r).events().is_empty());
    direct(&mut r, vec![InputEvent::CancelHeld]);
    assert!(!state(&r).pointer_down && !state(&r).pointer_released);
    assert_eq!(input(&r).events(), [GameInputEvent::CancelHeld]);
}
