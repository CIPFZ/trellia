//! 单独链接私有后端，测量与测试共享输入。无窗口、无音频设备。
use super::*;
use std::time::Duration;
use trellia_core::{Input, Key, Time};
use trellia_scene::{EguiInput, SceneStack, add_ui_hook};
const STEP: f32 = Time::FIXED_DT;
const ROOT: egui::ViewportId = egui::ViewportId::ROOT;
const PERIOD: Duration = Duration::from_millis(250);

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.add_plugin(EguiInput::default());
    ctx
}
fn raw(t: f64) -> egui::RawInput {
    egui::RawInput {
        time: Some(t),
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280., 720.),
        )),
        ..Default::default()
    }
}
fn tap(input: &mut egui::RawInput, key: egui::Key) {
    for pressed in [true, false] {
        input.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        });
    }
}
fn time(app: &App) -> Time {
    *app.world().resources.expect()
}
#[cfg(test)]
fn control(app: &mut App) -> &mut trellia_core::SimulationControl {
    app.world_mut().resources.expect_mut()
}

#[cfg(test)]
mod cases {
    use super::*;
    use eframe::App as _;
    use trellia_core::SimulationControl;
    use trellia_gfx::GfxPlugin;

    pub(super) fn app() -> App {
        let mut a = App::new();
        a.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)));
        a
    }
    pub(super) fn backend(a: App) -> EguiApp {
        EguiApp::with_audio(a, String::new(), RodioBackend::silent())
    }

    pub(super) fn window(
        b: &mut EguiApp,
        ctx: &egui::Context,
        mut input: egui::RawInput,
        dt: Option<f32>,
        two: bool,
    ) -> egui::FullOutput {
        let mut f = eframe::Frame::_new_kittest();
        b.raw_input_hook(ctx, &mut input);
        let mut result = ctx.run_ui(input, |ui| {
            b.logic(ui.ctx(), &mut f);
            if let Some(d) = dt {
                b.run_pass(ui, d);
            } else {
                b.ui(ui, &mut f);
            }
            if two && ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("E1");
            }
        });
        result.textures_delta.clear();
        result
    }
    pub(super) fn delay(out: &egui::FullOutput) -> Duration {
        out.viewport_output[&ROOT].repaint_delay
    }

    #[test]
    fn full_ui_steady_and_discard() {
        for (paused, timer, two) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let mut b = backend(app());
            control(&mut b.app).set_debug_paused(paused);
            if timer {
                add_ui_hook(&mut b.app, |_, c| c.request_repaint_after(PERIOD));
            }
            let ctx = context();
            let mut passes = 0;
            let mut ticks = 0;
            for i in 0..128 {
                let out = window(&mut b, &ctx, raw(i as f64 / 60.), None, two);
                if i >= 8 {
                    assert!(delay(&out).is_zero());
                    passes += out.platform_output.num_completed_passes;
                    ticks += time(&b.app).ticks_this_frame;
                }
            }
            assert_eq!(time(&b.app).frame, 128);
            assert_eq!(passes, if two { 240 } else { 120 });
            if paused {
                assert_eq!(ticks, 0);
            }
            println!(
                "full paused={paused} timer={timer} discard={two} outer=120 passes={passes} game=120 zero=120 finite=0 max=0 ticks={ticks}"
            );
        }
    }

    #[test]
    fn idle_step_and_texture_have_no_deadline() {
        for step in [true, false] {
            let mut a = app();
            control(&mut a).set_debug_paused(true);
            a.insert_resource(0usize)
                .insert_resource(step)
                .insert_resource(TexturePreflight(|w, _| {
                    *w.resources.expect_mut::<usize>() += 1;
                    Ok(())
                }));
            add_ui_hook(&mut a, |w, _| {
                if w.resources.expect::<Time>().frame == 10 {
                    if *w.resources.expect::<bool>() {
                        w.resources.expect_mut::<SimulationControl>().request_step();
                    } else {
                        TexturePreflight::request(w);
                    }
                }
            });
            let ctx = context();
            let mut b = backend(a);
            for i in 1..=12 {
                let out = window(&mut b, &ctx, raw(i as f64 / 60.), Some(STEP), false);
                if i == 10 {
                    assert_eq!(delay(&out), Duration::MAX);
                }
                let after = i >= 11;
                assert_eq!(time(&b.app).fixed_tick, u64::from(step && after));
                assert_eq!(
                    *b.app.world().resources.expect::<usize>(),
                    1 + usize::from(!step && after)
                );
                if i >= 10 {
                    println!(
                        "step={step} frame={i} tick={} checks={} delay={:?}",
                        time(&b.app).fixed_tick,
                        b.app.world().resources.expect::<usize>(),
                        delay(&out)
                    );
                }
            }
        }
    }

    #[test]
    fn long_frame_debug_resume_and_remainder() {
        for (name, d, paused, ticks, alpha) in [
            ("normal", 60., false, 5, 0.),
            ("debug", 60., true, 0, 0.5),
            ("limit", 5. * STEP, false, 5, 0.5),
            ("over", 6. * STEP, false, 5, 0.),
        ] {
            let ctx = context();
            let mut b = backend(app());
            window(&mut b, &ctx, raw(0.), Some(0.5 * STEP), false);
            if paused {
                control(&mut b.app).set_debug_paused(true);
                window(&mut b, &ctx, raw(0.1), Some(STEP), false);
                control(&mut b.app).set_debug_paused(false);
            }
            window(&mut b, &ctx, raw(0.1 + d as f64), Some(d), true);
            let t = time(&b.app);
            println!("{name} first={t:?}");
            assert_eq!((t.real_dt, t.ticks_this_frame), (d, ticks));
            assert!((t.alpha - alpha).abs() < 1e-5);
            assert_eq!(t.discarded_real_dt, if paused { d } else { 0. });
            let drop = if !paused && d > 5. * STEP {
                d - 4.5 * STEP
            } else {
                0.
            };
            assert!((t.dropped_simulation_dt - drop).abs() < 1e-5);
            window(&mut b, &ctx, raw(0.2 + d as f64), Some(STEP), false);
            let t = time(&b.app);
            assert_eq!(
                (
                    t.ticks_this_frame,
                    t.discarded_real_dt,
                    t.dropped_simulation_dt
                ),
                (1, 0., 0.)
            );
            assert!((t.alpha - alpha).abs() < 1e-5);
            println!("{name} next={t:?}");
        }
    }
}

#[derive(Default)]
struct Recorder(Vec<trellia_audio::AudioRequest>);
impl AudioBackend for Recorder {
    fn handle(&mut self, r: trellia_audio::AudioRequest, _: &Assets<AudioClip>) {
        self.0.push(r);
    }
}
fn click(input: &mut egui::RawInput, cell: u8) {
    let p = lane_demo::cell_click_pos(cell);
    for pressed in [true, false] {
        input.events.push(egui::Event::PointerButton {
            pos: egui::pos2(p.x, p.y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
    }
}
fn game(
    b: &mut EguiApp<Recorder>,
    ctx: &egui::Context,
    mut input: egui::RawInput,
    dt: f32,
    continuous: bool,
) -> (Duration, usize) {
    b.window.observe(&mut input);
    let mut out = ctx.run_ui(input, |u| {
        if let Some(exit) = b.run_pass(u, dt) {
            assert!(!exit);
            if continuous {
                u.ctx().request_repaint();
            }
        }
    });
    out.textures_delta.clear();
    (
        out.viewport_output[&ROOT].repaint_delay,
        out.platform_output.num_completed_passes,
    )
}
fn lane(ctx: &egui::Context) -> EguiApp<Recorder> {
    let mut b = EguiApp::with_audio(lane_demo::build_app(42), String::new(), Recorder::default());
    assert!(b.app.startup_errors().is_empty());
    game(&mut b, ctx, raw(0.), 0., true); // 先建立稳定布局
    for i in 1..=600 {
        let mut input = raw(i as f64 / 60.);
        if i == 1 || i == 400 {
            click(&mut input, u8::from(i == 400));
        }
        game(&mut b, ctx, input, STEP, true);
    }
    assert_eq!(
        b.app
            .world()
            .query::<&lane_demo::rules::Turret>()
            .iter()
            .count(),
        2
    );
    b
}
#[cfg(not(test))]
pub(super) fn measure() {
    use std::io::Write;
    let mode = std::env::args().nth(1).unwrap();
    let live = std::env::args().nth(2).as_deref() == Some("wall");
    let battle = mode == "battle";
    let continuous = battle || mode == "paused";
    let timer = mode == "timer";
    assert!(continuous || timer || mode == "wait");
    let ctx = context();
    let mut b = lane(&ctx);
    let mut next = Duration::ZERO;
    if !battle {
        if timer {
            // 按绝对时间更新暂停画面的装饰，不让提前回调推进业务。
            add_ui_hook(&mut b.app, |_, c| {
                let now = Duration::from_secs_f64(c.input(|i| i.time));
                let n = (now.as_nanos() / PERIOD.as_nanos()) as u32;
                c.layer_painter(egui::LayerId::background()).circle_filled(
                    egui::pos2(20. + (n % 8) as f32 * 10., 20.),
                    4.,
                    egui::Color32::WHITE,
                );
                c.request_repaint_after(PERIOD * (n + 1) - now);
            });
        }
        for i in 1..=120 {
            let mut input = raw(10. + i as f64 / 60.);
            if i == 1 {
                tap(&mut input, egui::Key::Escape);
            }
            next = game(&mut b, &ctx, input, STEP, continuous).0;
        }
        assert_eq!(time(&b.app).fixed_tick, 601);
        assert_eq!(
            b.app.world().resources.expect::<SceneStack>().top_name(),
            Some("Paused")
        );
    }
    let end = Duration::from_secs(if battle { 30 } else { 60 });
    let base = if battle { 10. } else { 12. };
    let mut last = Duration::ZERO;
    let mut rows = Vec::with_capacity(3700);
    let slot = |i: u64| Duration::from_nanos(i * 1_000_000_000 / 60);
    let mut index = 1;
    let mut at = next.max(slot(index));
    let boundary = |s: &str| {
        if live {
            println!("{s}");
            std::io::stdout().flush().unwrap();
            let mut ack = String::new();
            std::io::stdin().read_line(&mut ack).unwrap();
            assert_eq!(ack, "ok\n");
        }
    };
    boundary("start");
    let start = Instant::now();
    let wait = |target: Duration| {
        if live {
            std::thread::sleep(target.saturating_sub(start.elapsed()));
        }
    };
    while at <= end {
        wait(at);
        let input = raw(base + at.as_secs_f64());
        let dt = if continuous {
            STEP
        } else {
            (at - last).as_secs_f32()
        };
        let begin = Instant::now();
        let (delay, passes) = game(&mut b, &ctx, input, dt, continuous);
        let elapsed = begin.elapsed().as_nanos();
        let t = time(&b.app);
        let scene = b
            .app
            .world()
            .resources
            .expect::<SceneStack>()
            .top_name()
            .unwrap();
        assert_eq!(scene, if battle { "Battle" } else { "Paused" });
        assert_eq!(t.ticks_this_frame, u32::from(battle));
        rows.push((
            at.as_nanos(),
            begin.duration_since(start).as_nanos(),
            elapsed,
            passes,
            t.frame,
            t.fixed_tick,
            delay.as_nanos(),
        ));
        last = at;
        index += 1;
        at = if continuous {
            slot(index)
        } else {
            at.saturating_add(delay.max(Duration::from_secs_f32(STEP)))
        };
    }
    wait(end);
    boundary("end");
    let stop_tick = time(&b.app).fixed_tick;
    if battle {
        assert_eq!(stop_tick, 2400);
    } else {
        assert_eq!(stop_tick, 601);
        let wake = end + slot(1);
        let mut input = raw(base + wake.as_secs_f64());
        tap(&mut input, egui::Key::Space);
        let begin = Instant::now();
        game(&mut b, &ctx, input, (wake - last).as_secs_f32(), continuous);
        let ns = begin.elapsed().as_nanos();
        let first = time(&b.app);
        assert_eq!(first.fixed_tick, 601);
        assert!(
            b.app
                .world()
                .resources
                .expect::<Input>()
                .key_just_pressed(Key::Space)
        );
        assert_eq!(
            b.app.world().resources.expect::<SceneStack>().top_name(),
            Some("Battle")
        );
        for i in 1..=60 {
            game(
                &mut b,
                &ctx,
                raw(base + wake.as_secs_f64() + i as f64 / 60.),
                STEP,
                true,
            );
        }
        assert_eq!(time(&b.app).fixed_tick, 661);
        println!(
            "wake ns={ns} dt={} discard={} tick=601 after60=661",
            first.real_dt, first.discarded_real_dt
        );
    }
    println!(
        "initial={} final={} count={}",
        next.as_nanos(),
        stop_tick,
        rows.len()
    );
    for (at, start, cost, passes, frame, tick, delay) in rows {
        println!("{at},{start},{cost},{passes},{frame},{tick},{delay}");
    }
}

#[cfg(test)]
mod edges {
    use super::cases::*;
    use super::*;
    use eframe::App as _;
    use trellia_audio::{AudioPlugin, AudioRequest};
    use trellia_core::{AppExit, GameInputEvent as Edge, SimulationControl, Stage, World};
    use trellia_scene::{Scene, SceneCommands, ScenePlugin};

    struct Menu(bool);
    impl Scene for Menu {
        fn name(&self) -> &'static str {
            if self.0 { "menu" } else { "dialog" }
        }
        fn freezes_simulation(&self) -> bool {
            true
        }
        fn on_enter(&mut self, w: &mut World) {
            if !self.0 {
                w.resources.expect_mut::<SceneCommands>().pop();
            }
        }
    }
    #[derive(Clone, Copy, Debug)]
    enum Work {
        Step,
        Resume,
        Policy,
        Reselect,
        Scene,
        Sound,
        Spawn,
        Exit,
    }
    #[derive(Clone, Copy)]
    struct Plan {
        work: Work,
        pass: usize,
        signal: bool,
    }
    fn issue(w: &mut World, ctx: &egui::Context) {
        let plan = *w.resources.expect::<Plan>();
        if w.resources.expect::<Time>().frame != 10 {
            return;
        }
        if plan.pass == 1 && ctx.current_pass_index() == 0 {
            ctx.request_discard("only second pass");
            return;
        }
        if ctx.current_pass_index() != plan.pass {
            return;
        }
        match plan.work {
            Work::Step => w.resources.expect_mut::<SimulationControl>().request_step(),
            Work::Resume => w
                .resources
                .expect_mut::<SimulationControl>()
                .set_debug_paused(false),
            Work::Policy => w
                .resources
                .expect_mut::<SimulationControl>()
                .set_pause_on_focus_loss(true),
            Work::Reselect => TexturePreflight::request(w),
            Work::Scene => w.resources.expect_mut::<SceneCommands>().push(Menu(false)),
            Work::Sound => w.resources.expect_mut::<AudioQueue>().stop_music(),
            Work::Spawn => w.commands.spawn((42u32,)),
            Work::Exit => w.resources.expect_mut::<AppExit>().requested = true,
        }
        if plan.signal {
            ctx.request_repaint();
        }
    }

    #[test]
    fn work_issued_after_commit_or_only_on_relayout() {
        for work in [
            Work::Step,
            Work::Resume,
            Work::Policy,
            Work::Reselect,
            Work::Scene,
            Work::Sound,
            Work::Spawn,
            Work::Exit,
        ] {
            for pass in 0..=1 {
                for signal in [false, true] {
                    let mut a = app();
                    if matches!(work, Work::Scene) {
                        a.add_plugin(ScenePlugin::new(Menu(true)));
                    }
                    control(&mut a).set_debug_paused(true);
                    a.add_plugin(AudioPlugin)
                        .insert_resource(Plan { work, pass, signal })
                        .insert_resource(0usize)
                        .insert_resource(TexturePreflight(|w, _| {
                            *w.resources.expect_mut::<usize>() += 1;
                            Ok(())
                        }));
                    add_ui_hook(&mut a, issue);
                    let mut b = EguiApp::with_audio(a, String::new(), Recorder::default());
                    let ctx = context();
                    let mut exits = 0;
                    let mut next = Duration::ZERO;
                    for i in 1..=12 {
                        if i > 10 && signal {
                            assert!(next.is_zero(), "{work:?} {i}");
                        }
                        let mut out = ctx.run_ui(raw(i as f64 / 60.), |ui| {
                            if b.run_pass(ui, STEP) == Some(true) {
                                exits += 1;
                            }
                        });
                        out.textures_delta.clear();
                        next = delay(&out);
                        if i == 10 {
                            assert_eq!(out.platform_output.num_completed_passes, pass + 1);
                            assert_eq!(
                                next,
                                if signal {
                                    Duration::ZERO
                                } else {
                                    Duration::MAX
                                },
                                "{work:?} {pass}"
                            );
                        }
                        if i == 12 {
                            assert_eq!(next, Duration::MAX);
                        }
                        if i < 10 {
                            continue;
                        }
                        let r = &b.app.world().resources;
                        let c = r.expect::<SimulationControl>();
                        assert_eq!(time(&b.app).frame, i);
                        let after = i > 10;
                        match work {
                            Work::Step => assert_eq!(time(&b.app).fixed_tick, u64::from(after)),
                            Work::Resume => {
                                assert_eq!(c.reasons().debug, !after);
                                assert_eq!(time(&b.app).fixed_tick, u64::from(i == 12));
                            }
                            Work::Policy => {
                                assert_eq!(c.pending_focus_policy(), (!after).then_some(true))
                            }
                            Work::Reselect => {
                                assert_eq!(*r.expect::<usize>(), 1 + usize::from(after))
                            }
                            Work::Scene => assert_eq!(
                                r.expect::<SceneStack>().depth(),
                                1 + usize::from(i == 11)
                            ),
                            Work::Sound => {
                                assert_eq!(b.audio.0.len(), usize::from(pass == 0 || after));
                                assert_eq!(
                                    r.expect::<AudioQueue>().peek().len(),
                                    usize::from(pass == 1 && !after)
                                );
                            }
                            Work::Spawn => assert_eq!(
                                b.app.world().entity_count() as usize,
                                usize::from(after)
                            ),
                            Work::Exit => assert_eq!(exits, i - 10), // 退出是黏性状态，实际宿主收到即关闭。
                        }
                    }
                    println!(
                        "{work:?} pass={pass} explicit={signal} frame10={} frame12=max",
                        if signal { "zero" } else { "max" }
                    );
                }
            }
        }
    }
    #[test]
    fn active_focus_policy_and_wait_do_not_confuse_input() {
        for policy in [false, true] {
            let mut b = backend(app());
            let ctx = context();
            control(&mut b.app).set_pause_on_focus_loss(policy);
            let mut first = raw(0.);
            tap(&mut first, egui::Key::Space);
            first.events.pop();
            window(&mut b, &ctx, first, Some(STEP * 0.5), false);
            assert!(
                b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .key_down(Key::Space)
            );
            let mut lost = raw(1.);
            lost.focused = false;
            lost.events.push(egui::Event::WindowFocused(false));
            window(&mut b, &ctx, lost, Some(STEP), false);
            assert!(
                !b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .key_down(Key::Space)
            );
            assert_eq!(time(&b.app).ticks_this_frame, u32::from(!policy));
            let mut input = raw(61.);
            input.events.push(egui::Event::WindowFocused(true));
            tap(&mut input, egui::Key::F1);
            let out = window(&mut b, &ctx, input, Some(60.), true);
            assert_eq!(out.platform_output.num_completed_passes, 2);
            let t = time(&b.app);
            assert_eq!(t.ticks_this_frame, if policy { 0 } else { 5 });
            assert_eq!(t.discarded_real_dt, if policy { 60. } else { 0. });
            assert_eq!(
                b.app.world().resources.expect::<Input>().events(),
                [
                    Edge::Focused(true),
                    Edge::KeyPressed(Key::F1),
                    Edge::KeyReleased(Key::F1)
                ]
            );
            window(&mut b, &ctx, raw(61.1), Some(STEP), false);
            assert!(
                b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .events()
                    .is_empty()
            );
            assert_eq!(time(&b.app).ticks_this_frame, 1);
            println!("focus policy={policy} first={t:?} next={:?}", time(&b.app));
        }
    }
    #[test]
    fn minimized_or_occluded_logic_retains_input_but_not_a_clock_boundary() {
        for minimized in [false, true] {
            let ctx = context();
            let mut b = backend(app());
            window(&mut b, &ctx, raw(0.), Some(STEP * 0.5), false);
            let mut f = eframe::Frame::_new_kittest();
            let mut pending = egui::RawInput::default();
            for i in 1..=3 {
                let mut r = raw(i as f64);
                let v = r.viewports.get_mut(&ROOT).unwrap();
                v.minimized = Some(minimized);
                v.occluded = Some(!minimized);
                if i == 1 {
                    tap(&mut r, egui::Key::F2);
                }
                pending.append(r);
                b.raw_input_hook(&ctx, &mut pending);
                let out = ctx.run_logic(&pending, |c| {
                    assert_eq!(c.input(|s| s.raw.viewport().visible()), Some(false));
                    b.logic(c, &mut f);
                });
                assert!(out.viewport_commands.is_empty());
                assert_eq!(time(&b.app).frame, 1);
                assert!(
                    b.app
                        .world()
                        .resources
                        .expect::<Input>()
                        .events()
                        .is_empty()
                );
            }
            let mut visible = raw(60.);
            let v = visible.viewports.get_mut(&ROOT).unwrap();
            v.minimized = Some(false);
            v.occluded = Some(false);
            tap(&mut visible, egui::Key::Enter);
            pending.append(visible);
            assert_eq!(pending.viewport().visible(), Some(true));
            window(&mut b, &ctx, pending, Some(60.), true);
            assert_eq!(
                b.app.world().resources.expect::<Input>().events(),
                [
                    Edge::KeyPressed(Key::F2),
                    Edge::KeyReleased(Key::F2),
                    Edge::KeyPressed(Key::Enter),
                    Edge::KeyReleased(Key::Enter)
                ]
            );
            let t = time(&b.app);
            assert_eq!((t.ticks_this_frame, t.discarded_real_dt), (5, 0.));
            window(&mut b, &ctx, raw(60.1), Some(STEP), false);
            assert_eq!(time(&b.app).ticks_this_frame, 1);
            assert!(
                b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .events()
                    .is_empty()
            );
            println!(
                "minimized={minimized} logic=3 first={t:?} next={:?}",
                time(&b.app)
            );
        }
    }
    #[test]
    fn resize_scale_preflight_and_actual_close() {
        let mut a = app();
        a.insert_resource(0usize)
            .insert_resource(TexturePreflight(|w, _| {
                *w.resources.expect_mut::<usize>() += 1;
                Ok(())
            }));
        control(&mut a).set_debug_paused(true);
        let mut b = backend(a);
        let ctx = context();
        for (i, (w, scale, limit)) in [(1280., 1., 2048), (640., 1., 2048), (640., 2., 4096)]
            .into_iter()
            .enumerate()
        {
            let mut r = raw(i as f64);
            r.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, w * 9. / 16.),
            ));
            r.viewports.get_mut(&ROOT).unwrap().native_pixels_per_point = Some(scale);
            r.max_texture_side = Some(limit);
            window(&mut b, &ctx, r, Some(STEP), true);
            let res = &b.app.world().resources;
            assert_eq!(
                res.expect::<Input>().window_size_px,
                Vec2::new(w * scale, w * scale * 9. / 16.)
            );
            assert_eq!(*res.expect::<usize>(), 1 + usize::from(i == 2));
        }
        let mut r = raw(63.);
        r.viewports
            .get_mut(&ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let out = window(&mut b, &ctx, r, None, true);
        assert!(b.app.world().resources.expect::<AppExit>().requested);
        assert!(
            out.viewport_output[&ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
    }
    #[test]
    fn debug_panel_scene_resume_and_zero_scale() {
        let ctx = context();
        let mut b = backend(lane_demo::build_app(42));
        let mut open = raw(0.);
        tap(&mut open, egui::Key::F1);
        tap(&mut open, egui::Key::Escape);
        window(&mut b, &ctx, open, Some(STEP), true);
        assert_eq!(
            b.app.world().resources.expect::<SceneStack>().top_name(),
            Some("Paused")
        );
        let panel = window(&mut b, &ctx, raw(1.), Some(STEP), false);
        assert!(panel.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Trellia Devtools"))));
        let mut resume = raw(61.);
        tap(&mut resume, egui::Key::Space);
        tap(&mut resume, egui::Key::F1);
        window(&mut b, &ctx, resume, Some(60.), true);
        let t = time(&b.app);
        assert_eq!((t.fixed_tick, t.discarded_real_dt), (1, 60.));
        assert_eq!(
            b.app.world().resources.expect::<SceneStack>().top_name(),
            Some("Battle")
        );
        window(&mut b, &ctx, raw(61.1), Some(STEP), false);
        assert_eq!(time(&b.app).fixed_tick, 2);
        b.app.world_mut().resources.expect_mut::<Time>().time_scale = 0.;
        add_ui_hook(&mut b.app, |_, c| c.request_repaint_after(PERIOD));
        let out = window(&mut b, &ctx, raw(62.), Some(1.), false);
        assert!(delay(&out) < Duration::MAX);
        assert_eq!(time(&b.app).fixed_tick, 2);
        assert!(!control(&mut b.app).is_paused());
    }
    #[test]
    fn combat_without_continuous_signal_stalls_but_forced_replay_matches() {
        use lane_demo::rules::{LaneAssets, LaneFact, LaneFactKind};
        use trellia_gfx::AnimationEvent;
        #[derive(Default, Debug, PartialEq)]
        struct Trace(Vec<(u64, String)>, Vec<(u64, bool)>);
        let mut traces = Vec::new();
        for continuous in [false, true] {
            let ctx = context();
            let mut b = lane(&ctx);
            b.audio.0.clear();
            // A2 两塔脚本不保证发生啃食。附加独立的动画实体，既无 Walker 也不参与战斗。
            let assets = *b.app.world().resources.expect::<LaneAssets>();
            b.app.world_mut().spawn((
                trellia_gfx::Sprite::new(assets.atlas),
                trellia_gfx::Animator::new(assets.bite),
            ));
            b.app
                .insert_resource(Trace::default())
                .add_system(Stage::Render, |w| {
                    let trace = w.resources.expect_mut::<Trace>();
                    for e in w.events.frame_batch::<AnimationEvent>() {
                        trace.0.push((e.tick, e.value.event.clone()));
                    }
                    for e in w.events.frame_batch::<LaneFact>() {
                        trace
                            .1
                            .push((e.tick, matches!(e.value.kind, LaneFactKind::Shot { .. })));
                    }
                });
            let mut no_delay = 0;
            for i in 601..=2400 {
                let (d, _) = game(&mut b, &ctx, raw(i as f64 / 60.), STEP, continuous);
                if i > 610 {
                    if continuous {
                        assert!(d.is_zero());
                    }
                    if d == Duration::MAX {
                        no_delay += 1;
                    }
                }
                assert_eq!(time(&b.app).fixed_tick, i);
            }
            if !continuous {
                assert!(no_delay > 1700);
            }
            let trace = b.app.world_mut().resources.remove::<Trace>().unwrap();
            let assets = b.app.world().resources.expect::<LaneAssets>();
            assert_eq!(trace.1.len(), b.audio.0.len());
            assert!(!trace.1.is_empty());
            assert_eq!(
                trace.0,
                (620..2400)
                    .step_by(50)
                    .map(|tick| (tick, "bite_hit".into()))
                    .collect::<Vec<_>>()
            );
            for ((_, shot), req) in trace.1.iter().zip(&b.audio.0) {
                assert!(
                    matches!(req,AudioRequest::PlaySfx{clip,..} if *clip==if *shot {assets.blip}else{assets.hit})
                );
            }
            println!(
                "battle continuous={continuous} max_after_610={no_delay} anim={} facts=sounds={}",
                trace.0.len(),
                trace.1.len()
            );
            traces.push(trace);
        }
        assert_eq!(traces[0], traces[1]);
    }

    #[test]
    fn frozen_menu_static_or_timed_and_nonfreezing_wait() {
        for mode in ["static", "animated", "unfrozen"] {
            let ctx = context();
            let mut a = app();
            if mode != "unfrozen" {
                a.add_plugin(ScenePlugin::new(Menu(true)));
            }
            a.insert_resource(mode);
            add_ui_hook(&mut a, |w, c| {
                let animated = *w.resources.expect::<&str>() == "animated";
                let x = if animated {
                    let now = Duration::from_secs_f64(c.input(|i| i.time));
                    let n = (now.as_nanos() / PERIOD.as_nanos()) as u32;
                    c.request_repaint_after(PERIOD * (n + 1) - now);
                    20. + (n % 8) as f32 * 10.
                } else {
                    20.
                };
                c.layer_painter(egui::LayerId::background()).circle_filled(
                    egui::pos2(x, 20.),
                    4.,
                    egui::Color32::WHITE,
                );
            });
            let mut b = backend(a);
            let mut at = Duration::ZERO;
            for i in 1..=60 {
                at = delay(&window(
                    &mut b,
                    &ctx,
                    raw(i as f64 / 60.),
                    Some(STEP),
                    false,
                ));
            }
            let mut last = Duration::ZERO;
            let mut immediate = 0;
            let mut finite = 0;
            while at <= Duration::from_secs(60) {
                let out = window(
                    &mut b,
                    &ctx,
                    raw(1. + at.as_secs_f64()),
                    Some((at - last).as_secs_f32()),
                    false,
                );
                let d = delay(&out);
                immediate += usize::from(d.is_zero());
                finite += usize::from(!d.is_zero() && d != Duration::MAX);
                last = at;
                at = at.saturating_add(d.max(Duration::from_secs_f32(STEP)));
            }
            let active = mode == "animated";
            assert_eq!(
                (immediate, finite),
                if active { (240, 240) } else { (0, 0) }
            );
            let mut input = raw(61. + 1. / 60.);
            tap(&mut input, egui::Key::Enter);
            window(
                &mut b,
                &ctx,
                input,
                Some((Duration::from_secs(60) - last).as_secs_f32() + STEP),
                false,
            );
            assert!(
                b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .key_just_pressed(Key::Enter)
            );
            let t = time(&b.app);
            assert_eq!(t.ticks_this_frame, if mode == "unfrozen" { 5 } else { 0 });
            window(&mut b, &ctx, raw(61. + 2. / 60.), Some(STEP), false);
            assert_eq!(time(&b.app).ticks_this_frame, u32::from(mode == "unfrozen"));
            println!(
                "menu={mode} zero={immediate} finite={finite} first={t:?} next={:?}",
                time(&b.app)
            );
        }
    }
}
