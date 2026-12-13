//! E3 跨帧所有权、重排和批次边界。对应 UC-11、21、25、40、50、73。
#![forbid(unsafe_code)]

use trellia_audio::{AudioPlugin, AudioQueue, AudioRequest};
use trellia_core::{App, FrameInput, Stage, Time, Vec2, World};
use trellia_gfx::{Color, DrawKind, DrawList, Layer, Rect};
use trellia_headless::HeadlessRunner;
use trellia_scene::{
    Scene, SceneCommands, ScenePlugin, SceneStack, UiHooks, add_ui_hook, run_ui_hooks,
};

#[test]
fn sorting_is_repeatable_and_includes_late_writes() {
    let mut list = DrawList::default();
    let order = |list: &mut DrawList| list.sorted().iter().map(|c| c.seq).collect::<Vec<_>>();
    for (layer, y) in [(1, 1.), (0, 4.), (1, -2.), (1, 1.), (2, -9.)] {
        list.rect_sorted(Layer(layer), y, Rect::default(), Color::WHITE);
    }
    for _ in 0..4 {
        assert_eq!(order(&mut list), [1, 2, 0, 3, 4]);
    }
    list.rect_sorted(Layer(1), -2., Rect::default(), Color::WHITE);
    assert_eq!(order(&mut list), [1, 2, 5, 0, 3, 4]);
    list.clear();
    list.rect(Layer(0), Rect::default(), Color::WHITE);
    assert_eq!(order(&mut list), [0]);
}

#[test]
fn ui_rewrites_do_not_mutate_delivered_text() {
    let mut app = App::new();
    app.insert_resource(DrawList::default())
        .add_system(Stage::Render, |w| {
            let n = w.resources.expect::<Time>().frame;
            let list = w.resources.expect_mut::<DrawList>();
            list.clear();
            list.text(
                Layer(1),
                Vec2::ZERO,
                format!("scene {n}"),
                12.,
                Color::WHITE,
            );
        });
    add_ui_hook(&mut app, |w, ctx| {
        let list = w.resources.expect_mut::<DrawList>();
        list.clear();
        if ctx.current_pass_index() == 0 {
            ctx.request_discard("E3");
        } else {
            list.text(Layer(0), Vec2::ZERO, "replacement", 12., Color::WHITE);
        }
    });
    let mut runner = HeadlessRunner::new(app);
    for n in 0..3 {
        runner.frame();
        let list = runner
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<DrawList>();
        assert!(matches!(&list.sorted()[0].kind, DrawKind::Text{text,..} if text == "replacement"));
        list.clear();
        assert!(
            matches!(&runner.last_draw_list()[0].kind, DrawKind::Text{text,..} if text == &format!("scene {n}"))
        );
    }
}

#[test]
fn callbacks_added_inside_dispatch_start_next_pass() {
    let mut app = App::new();
    app.insert_resource(Vec::<u8>::new());
    add_ui_hook(&mut app, |w, _| {
        w.resources.expect_mut::<Vec<u8>>().push(1);
        w.resources
            .expect_mut::<UiHooks>()
            .add(|w, _| w.resources.expect_mut::<Vec<u8>>().push(3));
    });
    add_ui_hook(&mut app, |w, _| w.resources.expect_mut::<Vec<u8>>().push(2));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_ui_hooks(app.world_mut(), &ctx);
    }
    assert_eq!(
        *app.world().resources.expect::<Vec<u8>>(),
        [1, 2, 1, 2, 3, 1, 2, 3, 3]
    );
}

struct Base;
impl Scene for Base {
    fn name(&self) -> &'static str {
        "base"
    }
}

struct Overlay;
impl Scene for Overlay {
    fn name(&self) -> &'static str {
        "overlay"
    }
    fn on_enter(&mut self, w: &mut World) {
        w.resources.expect_mut::<SceneCommands>().pop();
        w.commands.spawn((42_u32,));
    }
    fn on_exit(&mut self, w: &mut World) {
        let entity = w
            .query::<(trellia_core::Entity, &u32)>()
            .iter()
            .next()
            .unwrap()
            .0;
        w.commands.despawn(entity);
    }
}

#[test]
fn nested_scene_requests_wait_but_ecs_commits_before_draw() {
    let mut app = App::new();
    app.add_plugin(ScenePlugin::new(Base))
        .insert_resource(Vec::<(&'static str, usize)>::new())
        .add_system(Stage::Render, |w| {
            let name = w.resources.expect::<SceneStack>().top_name().unwrap();
            let n = w.entity_count();
            w.resources
                .expect_mut::<Vec<(&str, usize)>>()
                .push((name, n));
        });
    app.frame(FrameInput::default());
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Overlay);
    app.frame(FrameInput::default());
    assert!(SceneCommands::pending_in(app.world()));
    app.frame(FrameInput::default());
    assert!(!SceneCommands::pending_in(app.world()));
    assert_eq!(
        *app.world().resources.expect::<Vec<(&str, usize)>>(),
        [("base", 0), ("overlay", 1), ("base", 0)]
    );
}

#[test]
fn relayout_audio_waits_for_first_pass_and_taken_log_survives() {
    let mut app = App::new();
    app.add_plugin(AudioPlugin);
    add_ui_hook(&mut app, |w, ctx| {
        if w.resources.expect::<Time>().frame == 1 {
            w.resources.expect_mut::<AudioQueue>().stop_music();
            if ctx.current_pass_index() == 0 {
                ctx.request_discard("E3");
            }
        }
    });
    let mut runner = HeadlessRunner::new(app);
    runner.frame();
    let first = runner.take_audio_log();
    assert_eq!(
        runner
            .app()
            .world()
            .resources
            .expect::<AudioQueue>()
            .peek()
            .len(),
        1
    );
    runner.frames(2);
    assert!(matches!(
        runner.take_audio_log().as_slice(),
        [AudioRequest::StopMusic]
    ));
    assert!(runner.take_audio_log().is_empty());
    assert!(matches!(first.as_slice(), [AudioRequest::StopMusic]));
}

#[test]
fn zero_one_five_ticks_cross_one_two_four_passes() {
    for ticks in [0, 1, 5] {
        for passes in [1_usize, 2, 4] {
            let mut app = App::new();
            app.add_plugin(ScenePlugin::new(Base))
                .insert_resource(0_usize);
            add_ui_hook(&mut app, |w, _| *w.resources.expect_mut::<usize>() += 1);
            let ctx = egui::Context::default();
            ctx.options_mut(|o| o.max_passes = passes.try_into().unwrap());
            let mut out = ctx.run_ui(Default::default(), |ui| {
                if ui.ctx().current_pass_index() == 0 {
                    app.frame(FrameInput {
                        real_dt: ticks as f32 * Time::FIXED_DT,
                        ..Default::default()
                    });
                }
                run_ui_hooks(app.world_mut(), ui.ctx());
                if ui.ctx().current_pass_index() + 1 < passes {
                    ui.ctx().request_discard("E3");
                }
            });
            out.textures_delta.clear();
            assert_eq!(out.platform_output.num_completed_passes, passes);
            assert_eq!(*app.world().resources.expect::<usize>(), passes);
            let time = app.world().resources.expect::<Time>();
            assert_eq!((time.frame, time.fixed_tick), (1, ticks));
        }
    }
}
