//! E2 根视口。仅在独立 Context 观察 eframe 将收到的回调。
use super::*;
use eframe::App as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use trellia_core::Time;
use trellia_scene::EguiInput;

const ROOT: egui::ViewportId = egui::ViewportId::ROOT;
type Calls = Arc<Mutex<Vec<(u64, Duration)>>>;
fn observe(ctx: &egui::Context) -> Calls {
    let calls = Calls::default();
    let log = calls.clone();
    ctx.set_request_repaint_callback(move |info| {
        if info.viewport_id == ROOT {
            log.lock()
                .unwrap()
                .push((info.current_cumulative_pass_nr, info.delay));
        }
    });
    calls
}
fn accepted(ctx: &egui::Context, calls: &Calls) -> Option<Duration> {
    let n = ctx.cumulative_pass_nr_for(ROOT);
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, _)| n == *p || n == *p + 1)
        .map(|(_, d)| *d)
        .min()
}
fn context(passes: usize) -> egui::Context {
    let ctx = egui::Context::default();
    assert_eq!(ctx.options(|o| o.max_passes.get()), 2);
    if passes > 2 {
        ctx.options_mut(|o| o.max_passes = passes.try_into().unwrap());
    }
    ctx.add_plugin(EguiInput::default());
    ctx
}
fn discard(c: &egui::Context, passes: usize) {
    if c.current_pass_index() + 1 < passes {
        c.request_discard("E2");
    }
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
fn app() -> App {
    let mut a = App::new();
    a.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280., 720.)));
    a
}
#[test]
fn timing_matrix_needs_every_pass_even_when_output_is_zero() {
    for passes in 1..=4 {
        let ctx = context(passes);
        let calls = observe(&ctx);
        for ms in [0, 10, 250] {
            for renew in [false, true] {
                for _ in 0..8 {
                    ctx.run_ui(Default::default(), |_| {})
                        .textures_delta
                        .clear();
                }
                calls.lock().unwrap().clear();
                let mut out = ctx.run_ui(Default::default(), |u| {
                    let c = u.ctx();
                    if renew || c.current_pass_index() == 0 {
                        c.request_repaint_after(Duration::from_millis(ms));
                    }
                    discard(c, passes);
                });
                out.textures_delta.clear();
                let delay = Duration::from_millis(ms)
                    .saturating_sub(Duration::from_secs_f32(Time::FIXED_DT));
                assert_eq!(out.platform_output.num_completed_passes, passes);
                assert_eq!(out.viewport_output[&ROOT].repaint_delay, delay);
                let valid = accepted(&ctx, &calls);
                let n = ctx.cumulative_pass_nr();
                let ages: Vec<_> = calls.lock().unwrap().iter().map(|(p, _)| n - p).collect();
                println!(
                    "egui passes={passes} ms={ms} renew={renew} ages={ages:?} output={delay:?} accepted={valid:?}"
                );
                assert_eq!(
                    valid,
                    (renew || passes == 1 || (ms == 0 && passes == 2)).then_some(delay)
                );
            }
        }
    }
}
#[test]
fn continuous_backend_keeps_live_callback_after_relayout() {
    let mut results = vec![];
    for passes in 1..=4 {
        let ctx = context(passes);
        let calls = observe(&ctx);
        let mut b = EguiApp::with_audio(app(), String::new(), RodioBackend::silent());
        let mut f = eframe::Frame::_new_kittest();
        for i in 0..=8 {
            calls.lock().unwrap().clear();
            let mut r = raw(i as f64 / 60.);
            b.raw_input_hook(&ctx, &mut r);
            let mut out = ctx.run_ui(r, |u| {
                b.logic(u.ctx(), &mut f);
                b.ui(u, &mut f);
                discard(u.ctx(), passes);
            });
            out.textures_delta.clear();
            assert!(out.viewport_output[&ROOT].repaint_delay.is_zero());
            assert_eq!(out.platform_output.num_completed_passes, passes);
            assert_eq!(b.app.world().resources.expect::<Time>().frame, i + 1);
        }
        let n = ctx.cumulative_pass_nr();
        let ages: Vec<_> = calls.lock().unwrap().iter().map(|(p, _)| n - p).collect();
        let valid = accepted(&ctx, &calls);
        println!("backend passes={passes} ages={ages:?} output=0 accepted={valid:?}");
        results.push(valid);
    }
    assert_eq!(results, [Some(Duration::ZERO); 4]);
}

use trellia_audio::{AudioPlugin, AudioRequest};
use trellia_core::{AppExit, Input, SimulationControl, World};
use trellia_scene::{Scene, SceneCommands, ScenePlugin, SceneStack, add_ui_hook};
const STEP: Duration = Duration::from_nanos(16_666_668);

#[derive(Default)]
struct Recorder(usize);
impl AudioBackend for Recorder {
    fn handle(&mut self, _: AudioRequest, _: &Assets<AudioClip>) {
        self.0 += 1;
    }
}

// 明确区分外部事件与回调驱动。没有有效请求时 next 必须失败。
struct Window {
    b: EguiApp<Recorder>,
    ctx: egui::Context,
    calls: Calls,
    now: Duration,
    origin: Instant,
}
impl Window {
    fn new(a: App) -> Self {
        let ctx = context(4);
        let calls = observe(&ctx);
        Self {
            b: EguiApp::with_audio(a, String::new(), Recorder::default()),
            ctx,
            calls,
            now: Duration::ZERO,
            origin: Instant::now(),
        }
    }
    fn world(&self) -> &World {
        self.b.app.world()
    }
    fn time(&self) -> Time {
        *self.world().resources.expect()
    }
    fn delay(&self) -> Option<Duration> {
        accepted(&self.ctx, &self.calls)
    }
    fn event(&mut self, dt: Duration, passes: usize, mut r: egui::RawInput) -> egui::FullOutput {
        self.now += dt;
        r.time = Some(self.now.as_secs_f64());
        self.calls.lock().unwrap().clear();
        self.b.raw_input_hook(&self.ctx, &mut r);
        let mut f = eframe::Frame::_new_kittest();
        let mut out = self.ctx.run_ui(r, |ui| {
            self.b.logic(ui.ctx(), &mut f);
            self.b.ui_at(ui, &f, self.origin + self.now);
            discard(ui.ctx(), passes);
        });
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, passes);
        out
    }
    fn next(&mut self, passes: usize) -> egui::FullOutput {
        let dt = self.delay().expect("没有有效回调，不能补送下一帧");
        self.event(dt.max(STEP), passes, raw(0.))
    }
    fn settle(&mut self) {
        for _ in 0..8 {
            if self.delay().is_none() {
                return;
            }
            self.next(1);
        }
        panic!("静止后仍有重绘");
    }
    fn idle(mut a: App) -> Self {
        a.insert_resource(RepaintPolicy::WhenFrozen);
        a.world_mut()
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(true);
        let mut w = Self::new(a);
        w.event(Duration::ZERO, 1, raw(0.));
        w.settle();
        w
    }
}

#[test]
fn only_opted_in_frozen_windows_wait() {
    assert_eq!(RepaintPolicy::default(), RepaintPolicy::Continuous);
    for policy in [
        None,
        Some(RepaintPolicy::Continuous),
        Some(RepaintPolicy::WhenFrozen),
    ] {
        let mut a = app();
        if let Some(p) = policy {
            a.insert_resource(p);
        }
        a.world_mut().resources.expect_mut::<Time>().time_scale = 0.;
        let mut w = Window::new(a);
        w.event(Duration::ZERO, 4, raw(0.));
        for _ in 0..3 {
            w.next(4);
        }
        assert_eq!(w.time().fixed_tick, 0);
        w.b.app
            .world_mut()
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(true);
        w.next(4);
        if policy == Some(RepaintPolicy::WhenFrozen) {
            w.settle();
            w.b.app.insert_resource(RepaintPolicy::Continuous);
            w.event(STEP, 4, raw(0.));
        }
        assert_eq!(w.delay(), Some(Duration::ZERO));
    }
}

struct Frozen(bool);
impl Scene for Frozen {
    fn name(&self) -> &'static str {
        "Menu"
    }
    fn freezes_simulation(&self) -> bool {
        true
    }
    fn on_enter(&mut self, w: &mut World) {
        if self.0 {
            w.resources.expect_mut::<SceneCommands>().pop();
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Work {
    Step,
    Resume,
    Policy,
    Scene,
    Spawn,
    Title,
    Audio,
    Texture,
    Exit,
}
#[derive(Clone, Copy)]
struct Issue(Work, usize);
fn issue(w: &mut World, c: &egui::Context) {
    let Some(&Issue(kind, pass)) = w.resources.get::<Issue>() else {
        return;
    };
    if pass != c.current_pass_index() {
        return;
    }
    w.resources.remove::<Issue>();
    match kind {
        Work::Step => w.resources.expect_mut::<SimulationControl>().request_step(),
        Work::Resume => w
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(false),
        Work::Policy => w
            .resources
            .expect_mut::<SimulationControl>()
            .set_pause_on_focus_loss(true),
        Work::Scene => w.resources.expect_mut::<SceneCommands>().push(Frozen(true)),
        Work::Spawn => w.commands.spawn((1u32,)),
        Work::Title => w.resources.expect_mut::<WindowStatus>().title = "changed".into(),
        Work::Audio => w.resources.expect_mut::<AudioQueue>().stop_music(),
        Work::Texture => TexturePreflight::request(w),
        Work::Exit => w.resources.expect_mut::<AppExit>().requested = true,
    }
}
#[test]
fn late_work_and_follow_up_batches_run_without_more_input() {
    for kind in [
        Work::Step,
        Work::Resume,
        Work::Policy,
        Work::Scene,
        Work::Spawn,
        Work::Title,
        Work::Audio,
        Work::Texture,
        Work::Exit,
    ] {
        for pass in [0, 1, 3] {
            let mut a = app();
            if matches!(kind, Work::Scene) {
                a.add_plugin(ScenePlugin::new(Frozen(false)));
            }
            a.add_plugin(AudioPlugin)
                .insert_resource(WindowStatus::default())
                .insert_resource(0usize)
                .insert_resource(TexturePreflight(|w, _| {
                    *w.resources.expect_mut::<usize>() += 1;
                    Ok(())
                }));
            add_ui_hook(&mut a, issue);
            let mut w = Window::idle(a);
            w.b.app.insert_resource(Issue(kind, pass));
            let mut out = w.event(STEP, 4, raw(0.));
            let frame = w.time().frame;
            let consumed = pass == 0 && matches!(kind, Work::Audio | Work::Title);
            assert_eq!(w.time().fixed_tick, 0);
            assert_eq!(
                w.b.audio.0,
                usize::from(pass == 0 && matches!(kind, Work::Audio))
            );
            assert_eq!(*w.world().resources.expect::<usize>(), 1);
            assert_eq!(w.world().entity_count(), 0);
            if !consumed {
                assert_eq!(w.delay(), Some(Duration::ZERO), "{kind:?} pass {pass}");
                out = w.next(4);
                assert_eq!(w.time().frame, frame + 1);
            }
            match kind {
                Work::Step => assert_eq!(w.time().fixed_tick, 1),
                Work::Resume => {
                    assert!(
                        !w.world()
                            .resources
                            .expect::<SimulationControl>()
                            .is_paused()
                    );
                    w.next(4);
                    assert_eq!(w.time().fixed_tick, 1);
                    continue;
                }
                Work::Policy => assert_eq!(
                    w.world()
                        .resources
                        .expect::<SimulationControl>()
                        .pending_focus_policy(),
                    None
                ),
                Work::Scene => {
                    assert_eq!(w.world().resources.expect::<SceneStack>().depth(), 2);
                    w.next(4);
                    assert_eq!(w.world().resources.expect::<SceneStack>().depth(), 1);
                }
                Work::Spawn => assert_eq!(w.world().entity_count(), 1),
                Work::Title => {
                    assert_eq!(w.b.shown_title, "changed");
                    assert_eq!(
                        out.viewport_output[&ROOT]
                            .commands
                            .iter()
                            .filter(|c| matches!(c, egui::ViewportCommand::Title(_)))
                            .count(),
                        1
                    );
                }
                Work::Audio => assert_eq!(w.b.audio.0, 1),
                Work::Texture => assert_eq!(*w.world().resources.expect::<usize>(), 2),
                Work::Exit => {
                    assert!(w.b.repaint.closing);
                    assert_eq!(
                        out.viewport_output[&ROOT]
                            .commands
                            .iter()
                            .filter(|c| matches!(c, egui::ViewportCommand::Close))
                            .count(),
                        1
                    );
                }
            }
            w.settle();
            assert_eq!(w.time().fixed_tick, u64::from(matches!(kind, Work::Step)));
            assert_eq!(w.b.audio.0, usize::from(matches!(kind, Work::Audio)));
            assert_eq!(
                *w.world().resources.expect::<usize>(),
                1 + usize::from(matches!(kind, Work::Texture))
            );
        }
    }
}
#[test]
fn missing_consumers_do_not_spin() {
    let mut a = app();
    a.insert_resource(SceneCommands::default())
        .insert_resource(SceneStack::default());
    add_ui_hook(&mut a, |w, _| {
        w.resources
            .expect_mut::<SceneCommands>()
            .push(Frozen(false));
        TexturePreflight::request(w);
    });
    let mut w = Window::idle(a);
    assert_eq!(
        w.event(STEP, 4, raw(0.)).viewport_output[&ROOT].repaint_delay,
        Duration::MAX
    );
    assert_eq!(w.delay(), None);
}

#[test]
fn deferred_pointer_delivered_after_ui_release() {
    let mut a = app();
    add_ui_hook(&mut a, |_, c| {
        egui::Area::new("capture".into())
            .fade_in(false)
            .fixed_pos(egui::pos2(10., 10.))
            .show(c, |ui| {
                ui.allocate_response(egui::vec2(90., 90.), egui::Sense::click());
            });
    });
    let mut w = Window::idle(a);
    let p = egui::pos2(30., 30.);
    let q = egui::pos2(500., 400.);
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut press = raw(0.);
    press.events = vec![egui::Event::PointerMoved(p), button(true)];
    w.event(STEP, 1, press);
    let mut release = raw(0.);
    release.events = vec![button(false), egui::Event::PointerMoved(q)];
    w.event(STEP, 4, release);
    assert!(w.ctx.plugin::<EguiInput>().lock().has_deferred_move());
    assert!(w.world().resources.expect::<Input>().events().is_empty());
    w.next(1);
    assert!(!w.ctx.plugin::<EguiInput>().lock().has_deferred_move());
    assert_eq!(w.ctx.pointer_latest_pos(), Some(q));
    w.settle();
}

#[derive(Default)]
struct Deadlines {
    pending: Vec<Duration>,
    fired: Vec<Duration>,
}
fn timers(w: &mut World, ctx: &egui::Context) {
    let d = w.resources.expect_mut::<Deadlines>();
    let now = Duration::from_secs_f64(ctx.input(|i| i.time));
    // 每遍保留所有未完成的绝对期限。到期即移除，后续布局不会再次执行。
    d.pending.retain(|&due| {
        if due <= now {
            d.fired.push(due);
            false
        } else {
            ctx.request_repaint_after(due - now);
            true
        }
    });
}
#[test]
fn deadlines_survive_relayout_and_fire_once() {
    for passes in 1..=4 {
        let mut a = app();
        a.insert_resource(Deadlines::default());
        add_ui_hook(&mut a, timers);
        let mut w = Window::idle(a);
        let start = w.now + STEP;
        let deadlines = [500, 250, 10].map(|ms| start + Duration::from_millis(ms));
        w.b.app
            .world_mut()
            .resources
            .expect_mut::<Deadlines>()
            .pending
            .extend(deadlines);
        let out = w.event(STEP, passes, raw(0.));
        assert!(out.viewport_output[&ROOT].repaint_delay.is_zero());
        assert_eq!(w.delay(), Some(Duration::ZERO));
        w.next(passes);
        assert_eq!(
            w.world().resources.expect::<Deadlines>().fired,
            [deadlines[2]]
        );
        assert_eq!(w.delay(), Some(deadlines[1] - w.now - STEP));
        w.next(passes);
        assert_eq!(w.world().resources.expect::<Deadlines>().fired.len(), 1);
        assert_eq!(w.delay(), Some(Duration::ZERO));
        w.next(passes);
        assert_eq!(
            w.world().resources.expect::<Deadlines>().fired,
            [deadlines[2], deadlines[1]]
        );
        assert_eq!(w.delay(), Some(Duration::from_millis(250) - STEP));
        // 取消最后一个期限，旧回调即便到达也不能执行已取消的业务。
        w.b.app
            .world_mut()
            .resources
            .expect_mut::<Deadlines>()
            .pending
            .clear();
        w.next(passes);
        assert_eq!(w.world().resources.expect::<Deadlines>().fired.len(), 2);
        assert_eq!(w.delay(), None);
    }
}
#[test]
fn queued_notifications_during_relayout_survive_to_next_first_pass() {
    #[derive(Default)]
    struct Queue {
        messages: Arc<Mutex<Vec<u32>>>,
        received: Vec<u32>,
        inject: bool,
    }
    fn notify(ctx: &egui::Context, q: &Queue) {
        let c = ctx.clone();
        let m = q.messages.clone();
        std::thread::spawn(move || {
            for item in [1, 2] {
                m.lock().unwrap().push(item);
                c.request_repaint_of(ROOT);
            }
        })
        .join()
        .unwrap();
    }
    let mut a = app();
    a.insert_resource(Queue::default());
    add_ui_hook(&mut a, |w, c| {
        let q = w.resources.expect_mut::<Queue>();
        if c.current_pass_index() == 0 {
            q.received.append(&mut q.messages.lock().unwrap());
        }
        if c.current_pass_index() == 1 && std::mem::take(&mut q.inject) {
            notify(c, q);
        }
        if !q.messages.lock().unwrap().is_empty() {
            c.request_repaint();
        }
    });
    let mut w = Window::idle(a);
    w.b.app.world_mut().resources.expect_mut::<Queue>().inject = true;
    notify(&w.ctx, w.world().resources.expect::<Queue>());
    assert_eq!(w.calls.lock().unwrap().len(), 1);
    w.next(4);
    assert_eq!(w.world().resources.expect::<Queue>().received, [1, 2]);
    w.next(4);
    w.settle();
    assert_eq!(w.world().resources.expect::<Queue>().received, [1, 2, 1, 2]);
}

use trellia_core::{GameInputEvent as Edge, Key};
fn keys(r: &mut egui::RawInput, k: egui::Key) {
    for pressed in [true, false] {
        r.events.push(egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        });
    }
}
fn visibility(min: Option<bool>, occ: Option<bool>) -> egui::RawInput {
    let mut r = raw(0.);
    let v = r.viewports.get_mut(&ROOT).unwrap();
    v.minimized = min;
    v.occluded = occ;
    r
}
impl Window {
    fn logic_only(&mut self, r: &mut egui::RawInput) {
        let before = self.time();
        self.b.raw_input_hook(&self.ctx, r);
        let mut frame = eframe::Frame::_new_kittest();
        let _ = self.ctx.run_logic(r, |c| self.b.logic(c, &mut frame));
        assert_eq!(self.time(), before);
    }
    fn half_tick(policy: RepaintPolicy) -> Self {
        let mut a = app();
        a.insert_resource(policy);
        let mut w = Self::new(a);
        w.event(Duration::ZERO, 1, raw(0.));
        w.next_half_tick();
        w
    }
    fn next_half_tick(&mut self) {
        assert_eq!(self.delay(), Some(Duration::ZERO));
        self.event(STEP / 2, 1, raw(0.));
        assert!((self.time().alpha - 0.5).abs() < 1e-5);
    }
}
#[test]
fn confirmed_hidden_only_resets_opted_in_clock_once() {
    for (policy, min, occ, reset) in [
        (RepaintPolicy::Continuous, Some(true), None, false),
        (RepaintPolicy::WhenFrozen, None, None, false),
        (RepaintPolicy::WhenFrozen, None, Some(false), false),
        (RepaintPolicy::WhenFrozen, Some(true), None, true),
        (RepaintPolicy::WhenFrozen, None, Some(true), true),
    ] {
        let mut w = Window::half_tick(policy);
        let mut pending = visibility(min, occ);
        keys(&mut pending, egui::Key::F2);
        w.logic_only(&mut pending);
        pending.append(visibility(min, occ));
        w.logic_only(&mut pending);
        pending.append(raw(0.)); // 后续报告缺省，已确认的中断仍有效。
        w.logic_only(&mut pending);
        let mut visible = visibility(Some(false), Some(false));
        keys(&mut visible, egui::Key::Enter);
        pending.append(visible);
        w.event(Duration::from_secs(60), 4, pending);
        let t = w.time();
        assert_eq!(t.real_dt, 60.);
        assert_eq!(t.ticks_this_frame, if reset { 0 } else { 5 });
        assert_eq!(t.discarded_real_dt, if reset { 60. } else { 0. });
        assert_eq!(t.dropped_simulation_dt > 59., !reset);
        assert!((t.alpha - if reset { 0.5 } else { 0. }).abs() < 1e-5);
        let edges = w.world().resources.expect::<Input>().events();
        if min == Some(true) || occ == Some(true) {
            // 明确隐藏后，含恢复首帧的混合批次只交付取消事件。
            assert_eq!(edges, [Edge::CancelHeld, Edge::PointerGone]);
        } else {
            assert_eq!(
                edges,
                [
                    Edge::KeyPressed(Key::F2),
                    Edge::KeyReleased(Key::F2),
                    Edge::KeyPressed(Key::Enter),
                    Edge::KeyReleased(Key::Enter)
                ]
            );
        }
        w.next(4);
        assert_eq!(w.time().ticks_this_frame, 1);
        assert!((w.time().alpha - t.alpha).abs() < 1e-5);
        assert!(w.world().resources.expect::<Input>().events().is_empty());
    }
}
#[test]
fn root_ui_even_when_occluded_and_long_gap_do_not_reset() {
    let mut w = Window::half_tick(RepaintPolicy::WhenFrozen);
    w.event(STEP, 4, visibility(Some(false), Some(true)));
    assert_eq!(w.time().ticks_this_frame, 1);
    w.next(4);
    assert_eq!(w.time().ticks_this_frame, 1);
    let mut unfocused = raw(0.);
    unfocused.focused = false;
    w.event(Duration::from_secs(60), 1, unfocused);
    assert_eq!(w.time().ticks_this_frame, 5);
    assert!(w.time().dropped_simulation_dt > 59.);
}
#[test]
fn hidden_step_respects_focus_and_scene_blockers() {
    for reason in ["step", "focus", "scene", "same_frame_focus"] {
        let mut w = Window::half_tick(RepaintPolicy::WhenFrozen);
        let c =
            w.b.app
                .world_mut()
                .resources
                .expect_mut::<SimulationControl>();
        c.set_debug_paused(true);
        c.set_pause_on_focus_loss(true);
        c.set_scene_policy(reason == "scene", false);
        c.request_step();
        w.logic_only(&mut visibility(None, Some(true)));
        let mut r = raw(0.);
        if reason.contains("focus") {
            r.events.push(egui::Event::WindowFocused(false));
            r.focused = reason == "same_frame_focus";
            if r.focused {
                r.events.push(egui::Event::WindowFocused(true));
            }
        }
        w.event(Duration::from_secs(60), 4, r);
        let t = w.time();
        assert_eq!(t.ticks_this_frame, u32::from(reason == "step"));
        assert_eq!((t.discarded_real_dt, t.dropped_simulation_dt), (60., 0.));
        assert!((t.alpha - 0.5).abs() < 1e-5);
        let c =
            w.b.app
                .world_mut()
                .resources
                .expect_mut::<SimulationControl>();
        assert!(!c.step_pending());
        c.set_scene_policy(false, false);
        c.set_debug_paused(false);
        w.event(STEP, 1, raw(0.));
        assert_eq!(w.time().ticks_this_frame, 0);
        w.next(1);
        assert_eq!(w.time().ticks_this_frame, 1);
    }
}
#[test]
fn hidden_failure_closes_before_clock_or_frame() {
    let mut w = Window::half_tick(RepaintPolicy::WhenFrozen);
    let before = w.time();
    w.logic_only(&mut visibility(Some(true), None));
    w.b.app.insert_resource(TexturePreflight(|_, limits| {
        let k = Assets::<Image>::default().add(Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        });
        limits.check(None, k).map(|_| ())
    }));
    TexturePreflight::request(w.b.app.world_mut());
    let out = w.event(Duration::from_secs(60), 4, raw(0.));
    assert_eq!(
        w.b.window.fatal.get().unwrap().stage,
        TextureStage::Preflight
    );
    assert!(
        out.viewport_output[&ROOT]
            .commands
            .contains(&egui::ViewportCommand::Close)
    );
    assert_eq!(w.time(), before);
    w.b.app.world_mut().resources.remove::<TexturePreflight>();
    w.event(STEP, 1, raw(0.));
    assert_eq!(w.time(), before);
}
#[test]
fn focus_size_scale_and_close_wake_idle_game() {
    let mut a = app();
    a.insert_resource(RepaintPolicy::WhenFrozen)
        .insert_resource(Vec::<TextureLimits>::new())
        .insert_resource(TexturePreflight(|w, l| {
            w.resources.expect_mut::<Vec<TextureLimits>>().push(l);
            Ok(())
        }));
    a.world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .set_pause_on_focus_loss(true);
    let mut w = Window::new(a);
    w.event(Duration::ZERO, 1, raw(0.));
    let mut lost = raw(0.);
    lost.focused = false;
    w.event(STEP, 4, lost.clone());
    assert!(
        w.world()
            .resources
            .expect::<SimulationControl>()
            .reasons()
            .focus
    );
    for (side, ppp) in [(None, 1.), (None, 2.), (Some(4096), 2.)] {
        lost.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(640., 360.),
        ));
        lost.viewports
            .get_mut(&ROOT)
            .unwrap()
            .native_pixels_per_point = Some(ppp);
        lost.max_texture_side = side;
        w.event(STEP, 4, lost.clone());
        assert_eq!(
            w.world().resources.expect::<Input>().window_size_px,
            Vec2::new(640., 360.) * ppp
        );
        assert_eq!(w.delay(), None);
    }
    assert_eq!(w.world().resources.expect::<Vec<TextureLimits>>().len(), 2);
    w.event(Duration::from_secs(60), 4, raw(0.));
    assert_eq!(w.time().discarded_real_dt, 60.);
    w.next(4);
    assert_eq!(w.time().ticks_this_frame, 1);
    let mut r = raw(0.);
    r.viewports
        .get_mut(&ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let out = w.event(STEP, 4, r);
    assert!(
        out.viewport_output[&ROOT]
            .commands
            .contains(&egui::ViewportCommand::Close)
    );
    assert_eq!(w.delay(), None);
}
// ADR-031：冻结窗口里每帧都丢弃 real_dt，只有该查询能区分隐藏恢复与普通冻结帧。
#[test]
fn frozen_hidden_resume_is_observable_once() {
    let mut w = Window::idle(app());
    let control = |w: &Window| {
        w.world()
            .resources
            .expect::<SimulationControl>()
            .clock_reset_applied()
    };
    let mut plain = raw(0.);
    keys(&mut plain, egui::Key::Enter);
    w.event(Duration::from_secs(5), 1, plain);
    assert_eq!(w.time().discarded_real_dt, 5.);
    assert!(!control(&w));
    let mut pending = visibility(Some(true), None);
    w.logic_only(&mut pending);
    pending.append(visibility(Some(false), Some(false)));
    w.event(Duration::from_secs(60), 1, pending);
    assert_eq!(w.time().discarded_real_dt, 60.);
    assert!(control(&w));
    let mut later = raw(0.);
    keys(&mut later, egui::Key::Enter);
    w.event(STEP, 1, later);
    assert!(!control(&w));
}

#[path = "recovery_tests.rs"]
mod recovery_tests;
