//! B3 · 使用真实插件交换注册顺序，核对提交、绘制和面板读数（UC-60～62、70～72）。
#![forbid(unsafe_code)]

use trellia_core::{App, FrameInput, InputEvent, Key, Stage, Time, Vec2, World};
use trellia_devtools::{DebugDraw, DevtoolsPlugin};
use trellia_gfx::{Color, DrawKind, DrawList, GfxPlugin, Layer};
use trellia_scene::{Scene, SceneCommands, ScenePlugin, SceneStack, run_ui_hooks};

struct Named(&'static str);

impl Scene for Named {
    fn name(&self) -> &'static str {
        self.0
    }

    fn on_enter(&mut self, world: &mut World) {
        if self.0 == "Opening" {
            world
                .resources
                .expect_mut::<SceneCommands>()
                .push(Named("Child"));
        }
    }

    fn draw(&mut self, world: &mut World) {
        world.resources.expect_mut::<DrawList>().text(
            Layer::WORLD,
            Vec2::ZERO,
            self.0,
            16.0,
            Color::WHITE,
        );
    }
}

fn tick(app: &mut App) {
    app.frame(FrameInput {
        window_size_px: (1280, 720),
        real_dt: Time::FIXED_DT,
        ..Default::default()
    });
}

fn names(app: &App) -> Vec<&'static str> {
    app.world().resources.expect::<SceneStack>().names()
}

fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .resources
        .expect_mut::<DrawList>()
        .sorted()
        .iter()
        .filter_map(|cmd| {
            if let DrawKind::Text { text, .. } = &cmd.kind {
                Some(text.clone())
            } else {
                None
            }
        })
        .collect()
}

fn request_once(world: &mut World) {
    if world.resources.expect::<Time>().frame == 0 {
        world
            .resources
            .expect_mut::<SceneCommands>()
            .push(Named("Opening"));
    }
}

fn post_sequence(request_first: bool) -> [Vec<&'static str>; 3] {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)));
    if request_first {
        app.add_system(Stage::PostUpdate, request_once);
    }
    app.add_plugin(ScenePlugin::new(Named("Base")));
    if !request_first {
        app.add_system(Stage::PostUpdate, request_once);
    }
    std::array::from_fn(|_| {
        tick(&mut app);
        let stack = names(&app);
        assert_eq!(texts(&mut app), stack);
        stack
    })
}

#[test]
fn post_before_scene_commits_and_lifecycle_requests_wait_one_batch() {
    assert_eq!(
        post_sequence(true),
        [
            vec!["Base", "Opening"],
            vec!["Base", "Opening", "Child"],
            vec!["Base", "Opening", "Child"]
        ]
    );
}

#[test]
fn post_after_scene_must_have_the_same_commit_boundary() {
    assert_eq!(post_sequence(false), post_sequence(true));
}

#[test]
fn startup_enter_requests_reach_first_regular_commit() {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
        .add_plugin(ScenePlugin::new(Named("Opening")));
    app.step_ticks(0);
    assert_eq!(names(&app), ["Opening"]);
    tick(&mut app);
    assert_eq!(names(&app), ["Opening", "Child"]);
}

fn render_sequence(gfx_first: bool) -> [Vec<String>; 2] {
    let mut app = App::new();
    let gfx = GfxPlugin::new(Vec2::new(1280.0, 720.0));
    let scene = ScenePlugin::new(Named("World"));
    if gfx_first {
        app.add_plugin(gfx).add_plugin(scene);
    } else {
        app.add_plugin(scene).add_plugin(gfx);
    }
    std::array::from_fn(|_| {
        tick(&mut app);
        texts(&mut app)
    })
}

#[test]
fn gfx_before_scene_clears_exactly_once() {
    assert_eq!(render_sequence(true), [vec!["World"], vec!["World"]]);
}

#[test]
fn scene_before_gfx_keeps_current_draws() {
    assert_eq!(render_sequence(false), render_sequence(true));
}

fn debug_sequence(producer_first: bool) -> [Vec<String>; 2] {
    fn submit(world: &mut World) {
        let frame = world.resources.expect::<Time>().frame;
        world
            .resources
            .expect_mut::<DebugDraw>()
            .text(Vec2::ZERO, format!("debug-{frame}"));
    }
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)));
    if producer_first {
        app.add_system(Stage::Render, submit);
    }
    app.add_plugin(DevtoolsPlugin::default());
    if !producer_first {
        app.add_system(Stage::Render, submit);
    }
    app.world_mut()
        .resources
        .expect_mut::<DebugDraw>()
        .set_enabled(true);
    std::array::from_fn(|_| {
        tick(&mut app);
        texts(&mut app)
    })
}

#[test]
fn debug_shapes_submitted_before_devtools_appear_immediately() {
    assert_eq!(debug_sequence(true), [vec!["debug-0"], vec!["debug-1"]]);
}

#[test]
fn late_debug_shapes_must_not_lag_one_frame() {
    assert_eq!(debug_sequence(false), debug_sequence(true));
}

// 面板内部资源私有。直接读取实际 egui 输出的文字，避免用测试版统计系统代替面板。
fn labels(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        egui::Shape::Vec(children) => {
            for child in children {
                labels(child, out);
            }
        }
        _ => {}
    }
}

fn panel(devtools_first: bool, extra_ticks: u32) -> Vec<String> {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)));
    let scene = ScenePlugin::new(Named("World"));
    let dev = DevtoolsPlugin::default();
    if devtools_first {
        app.add_plugin(dev).add_plugin(scene);
    } else {
        app.add_plugin(scene).add_plugin(dev);
    }
    let ctx = egui::Context::default();
    let mut out = Vec::new();
    for n in 0..3 {
        if n == 2 && extra_ticks > 0 {
            app.step_ticks(extra_ticks);
        }
        let events = if n == 0 {
            vec![
                InputEvent::KeyPressed(Key::F1),
                InputEvent::KeyReleased(Key::F1),
            ]
        } else {
            vec![]
        };
        app.frame(FrameInput {
            events,
            window_size_px: (1280, 720),
            real_dt: n as f32 * Time::FIXED_DT,
            ..Default::default()
        });
        assert_eq!(texts(&mut app), ["World"]);
        let raw = egui::RawInput {
            time: Some(n as f64 / 60.0),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| run_ui_hooks(app.world_mut(), ui.ctx()));
        out.clear();
        for item in &output.shapes {
            labels(&item.shape, &mut out);
        }
        output.textures_delta.clear();
    }
    out
}

#[test]
fn devtools_counts_ticks_and_final_draws_in_either_order() {
    for dev_first in [true, false] {
        let text = panel(dev_first, 0);
        assert!(
            text.iter().any(|s| s == "tick 3   ticks/frame 2"),
            "{text:?}"
        );
        assert!(
            text.iter().any(|s| s == "entities 0   draw cmds 1"),
            "{text:?}"
        );
        assert!(text.iter().any(|s| s == "scenes: World"), "{text:?}");
    }
}

#[test]
fn panel_excludes_pure_ticks_between_frames_in_either_order() {
    let labels = [true, false].map(|first| {
        panel(first, 7)
            .into_iter()
            .find(|s| s.starts_with("tick "))
            .unwrap()
    });
    assert_eq!(labels, ["tick 10   ticks/frame 2"; 2]);
}

#[test]
fn first_system_sees_current_viewport_and_transforms_each_position_once() {
    use trellia_core::{Input, MouseButton};
    use trellia_gfx::Viewport;
    let mut app = App::new();
    app.add_system(Stage::First, |w| {
        let input = w.resources.expect::<Input>();
        let viewport = w.resources.expect::<Viewport>();
        assert!((viewport.scale - 2.0).abs() < 1e-6);
        assert!(input.mouse_pos.unwrap().distance(Vec2::new(60.0, 20.0)) < 1e-6);
        assert_eq!(
            input.presses(MouseButton::Left).collect::<Vec<_>>(),
            [Vec2::new(10.0, 30.0)]
        );
    })
    .add_plugin(GfxPlugin::new(Vec2::new(100.0, 100.0)));
    app.frame(FrameInput {
        window_size_px: (300, 200),
        mouse_pos_px: Some((170.0, 40.0)),
        events: vec![InputEvent::PointerButton {
            button: MouseButton::Left,
            pressed: true,
            pos_px: Some(Vec2::new(70.0, 60.0)),
        }],
        ..Default::default()
    });
    assert_eq!(
        app.world()
            .resources
            .expect::<Input>()
            .presses(MouseButton::Left)
            .collect::<Vec<_>>(),
        [Vec2::new(10.0, 30.0)]
    );
}

#[test]
fn startup_and_regular_commits_apply_ecs_after_each_batch() {
    struct Probe(u32);
    impl Scene for Probe {
        fn name(&self) -> &'static str {
            "Probe"
        }
        fn on_enter(&mut self, world: &mut World) {
            // 同批普通 PostUpdate 与之前回调的延迟创建尚不可见。
            let expected_count = match self.0 {
                0 => 0,
                3 => 4,
                _ => 1,
            };
            assert_eq!(world.entity_count(), expected_count);
            world.resources.expect_mut::<Vec<u32>>().push(self.0);
            world.commands.spawn((self.0,));
            if self.0 == 1 {
                world.resources.expect_mut::<SceneCommands>().push(Probe(3));
            }
        }
    }
    let mut app = App::new();
    app.insert_resource(Vec::<u32>::new())
        .add_plugin(ScenePlugin::new(Probe(0)))
        .add_system(Stage::PostUpdate, |w| {
            if w.resources.expect::<Time>().frame == 0 {
                assert_eq!(w.entity_count(), 1);
                w.commands.spawn((9_u32,));
                let commands = w.resources.expect_mut::<SceneCommands>();
                commands.push(Probe(1));
                commands.push(Probe(2));
            }
        })
        .add_system(Stage::Render, |w| {
            let mut ids: Vec<_> = w.query::<&u32>().iter().copied().collect();
            ids.sort_unstable();
            if w.resources.expect::<Time>().frame == 0 {
                assert_eq!(ids, [0, 1, 2, 9]);
                assert_eq!(w.resources.expect::<SceneStack>().depth(), 3);
            } else {
                assert_eq!(ids, [0, 1, 2, 3, 9]);
                assert_eq!(w.resources.expect::<SceneStack>().depth(), 4);
            }
        });
    app.step_ticks(0);
    assert_eq!(app.world().entity_count(), 1);
    app.frame(FrameInput::default());
    assert_eq!(app.world().resources.expect::<Vec<u32>>(), &[0, 1, 2]);
    app.frame(FrameInput::default());
    assert_eq!(app.world().resources.expect::<Vec<u32>>(), &[0, 1, 2, 3]);
    assert_eq!(app.world().resources.expect::<Time>().fixed_tick, 0);
}

#[test]
fn boundaries_are_optional_and_independent_of_registration_order() {
    use trellia_core::FrameBoundary::*;
    fn record<const N: u8>(w: &mut World) {
        w.resources.expect_mut::<Vec<u8>>().push(N);
    }
    let mut app = App::new();
    app.insert_resource(Vec::<u8>::new())
        .add_system(Stage::First, record::<1>)
        .add_system(Stage::PreUpdate, record::<2>)
        .add_system(Stage::FixedUpdate, record::<3>)
        .add_system(Stage::Update, record::<4>)
        .add_system(Stage::PostUpdate, record::<5>)
        .add_system(Stage::PostUpdate, record::<6>)
        .add_system(Stage::Render, record::<9>);
    tick(&mut app);
    assert_eq!(
        app.world().resources.expect::<Vec<u8>>(),
        &[1, 2, 3, 4, 5, 6, 9]
    );
    app.world_mut().resources.expect_mut::<Vec<u8>>().clear();
    app.set_boundary(CollectStats, record::<11>)
        .set_boundary(FinishDraw, record::<10>)
        .set_boundary(BeginRender, record::<8>)
        .set_boundary(CommitScenes, record::<7>)
        .set_boundary(PrepareInput, record::<0>);
    tick(&mut app);
    assert_eq!(
        app.world().resources.expect::<Vec<u8>>(),
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    );
}

#[test]
#[should_panic(expected = "CommitScenes")]
fn duplicate_boundary_names_the_occupied_slot_during_build() {
    let mut app = App::new();
    app.add_plugin(ScenePlugin::new(Named("Base")))
        .set_boundary(trellia_core::FrameBoundary::CommitScenes, request_once);
}
