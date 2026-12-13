//! 单独链接私有后端，测量与测试共享输入。无窗口、无音频设备。
use super::*;
use std::time::Duration;
use trellia_core::{Input, Key, Time};
use trellia_scene::{EguiInput, SceneStack, add_ui_hook};
const STEP: f32 = Time::FIXED_DT;
const ROOT: egui::ViewportId = egui::ViewportId::ROOT;
#[cfg(not(test))]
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

use eframe::App as _;
use std::sync::{Arc, Mutex};
struct Driver {
    ctx: egui::Context,
    frame: eframe::Frame,
    calls: Arc<Mutex<Vec<(u64, Duration)>>>,
}
impl Driver {
    fn new() -> Self {
        let ctx = context();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        ctx.set_request_repaint_callback(move |r| {
            if r.viewport_id == ROOT {
                log.lock()
                    .unwrap()
                    .push((r.current_cumulative_pass_nr, r.delay));
            }
        });
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            calls,
        }
    }
}
fn game(
    b: &mut EguiApp<Recorder>,
    driver: &mut Driver,
    mut input: egui::RawInput,
    dt: f32,
) -> (Duration, usize, Duration, usize, usize) {
    let ctx = &driver.ctx;
    let started = b
        .last_frame
        .map_or_else(Instant::now, |t| t + Duration::from_secs_f32(dt));
    b.raw_input_hook(ctx, &mut input);
    let mut out = ctx.run_ui(input, |ui| {
        b.logic(ui.ctx(), &mut driver.frame);
        b.ui_at(ui, &driver.frame, started);
    });
    out.textures_delta.clear();
    let n = ctx.cumulative_pass_nr_for(ROOT);
    let mut calls = driver.calls.lock().unwrap();
    let count = calls.len();
    let mut valid = 0;
    let mut next = Duration::MAX;
    for (p, d) in calls.drain(..) {
        if p == n || p + 1 == n {
            valid += 1;
            next = next.min(d);
        }
    }
    (
        next,
        out.platform_output.num_completed_passes,
        out.viewport_output[&ROOT].repaint_delay,
        count,
        valid,
    )
}
fn lane(ctx: &mut Driver, policy: RepaintPolicy) -> EguiApp<Recorder> {
    let mut b = EguiApp::with_audio(lane_demo::build_app(42), String::new(), Recorder::default());
    assert!(b.app.startup_errors().is_empty());
    b.app.insert_resource(policy);
    game(&mut b, ctx, raw(0.), 0.); // 先建立稳定布局
    for i in 1..=600 {
        let mut input = raw(i as f64 / 60.);
        if i == 1 || i == 400 {
            click(&mut input, u8::from(i == 400));
        }
        game(&mut b, ctx, input, STEP);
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
    let battle = mode == "battle" || mode == "baseline";
    let continuous = battle || mode == "paused";
    let timer = mode == "timer";
    assert!(continuous || timer || mode == "wait");
    let mut ctx = Driver::new();
    let policy = if mode == "paused" || mode == "baseline" {
        RepaintPolicy::Continuous
    } else {
        RepaintPolicy::WhenFrozen
    };
    let mut b = lane(&mut ctx, policy);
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
            next = game(&mut b, &mut ctx, input, STEP).0;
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
        let (delay, passes, output, calls, valid) = game(&mut b, &mut ctx, input, dt);
        assert!(valid > 0 && delay == output && (!continuous || delay.is_zero()));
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
            output.as_nanos(),
            calls,
            valid,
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
        let resume = game(&mut b, &mut ctx, input, (wake - last).as_secs_f32());
        assert!(resume.0.is_zero() && resume.4 > 0);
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
            assert!(
                game(
                    &mut b,
                    &mut ctx,
                    raw(base + wake.as_secs_f64() + i as f64 / 60.),
                    STEP,
                )
                .0
                .is_zero()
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
    for (at, start, cost, passes, frame, tick, delay, output, calls, valid) in rows {
        println!("{at},{start},{cost},{passes},{frame},{tick},{delay},{output},{calls},{valid}");
    }
}

// 对照单独编译，计时构建不安装观察系统。
#[cfg(test)]
mod checks {
    use super::*;
    use lane_demo::rules::{self, LaneAssets, LaneFact, LaneFactKind};
    use trellia_audio::AudioRequest;
    use trellia_core::Stage;
    use trellia_gfx::{AnimationEvent, Animator, Sprite};

    #[derive(Default, Debug, PartialEq)]
    struct Trace {
        states: Vec<rules::LaneState>,
        events: Vec<(u64, String)>,
        facts: Vec<(u64, u32, LaneFact)>,
    }

    #[test]
    fn matched_battle() {
        let mut runs = vec![];
        for policy in [RepaintPolicy::Continuous, RepaintPolicy::WhenFrozen] {
            let mut d = Driver::new();
            let mut b = lane(&mut d, policy);
            b.audio.0.clear();
            let assets = *b.app.world().resources.expect::<LaneAssets>();
            b.app
                .world_mut()
                .spawn((Sprite::new(assets.atlas), Animator::new(assets.bite)));
            b.app
                .insert_resource(Trace::default())
                .add_system(Stage::Render, |w| {
                    let s = rules::lane(w).unwrap().1;
                    let trace = w.resources.expect_mut::<Trace>();
                    trace.states.push(s);
                    for e in w.events.frame_batch::<AnimationEvent>() {
                        trace.events.push((e.tick, e.value.event.clone()));
                    }
                    for e in w.events.frame_batch::<LaneFact>() {
                        trace.facts.push((e.tick, e.ordinal, e.value));
                    }
                });
            for i in 601..=2400 {
                let (deadline, passes, _, _, valid) =
                    game(&mut b, &mut d, raw(i as f64 / 60.), STEP);
                assert!(deadline.is_zero() && passes == 1 && valid > 0);
                assert_eq!(time(&b.app).fixed_tick, i);
                assert_eq!(
                    b.app.world().resources.expect::<Trace>().facts.len(),
                    b.audio.0.len()
                );
            }
            let trace = b.app.world_mut().resources.remove::<Trace>().unwrap();
            assert_eq!(trace.states.len(), 1800);
            assert_eq!(
                trace.events,
                (620..2400)
                    .step_by(50)
                    .map(|t| (t, "bite_hit".into()))
                    .collect::<Vec<_>>()
            );
            assert_eq!(trace.facts.len(), 39);
            for ((_, _, fact), req) in trace.facts.iter().zip(b.audio.0) {
                let expected = match fact.kind {
                    LaneFactKind::Shot { .. } => assets.blip,
                    LaneFactKind::Hit { .. } => assets.hit,
                };
                assert!(matches!(req,AudioRequest::PlaySfx{clip,..} if clip==expected));
            }
            println!(
                "{policy:?} states={} events={} facts=sounds={}",
                trace.states.len(),
                trace.events.len(),
                trace.facts.len()
            );
            runs.push(trace);
        }
        assert_eq!(runs[0], runs[1]);
    }

    #[test]
    fn panel_and_smooth_ui_keep_paused_lane_live() {
        let mut d = Driver::new();
        let mut b = lane(&mut d, RepaintPolicy::WhenFrozen);
        b.app.insert_resource(false);
        add_ui_hook(&mut b.app, |w, c| {
            if *w.resources.expect::<bool>() {
                c.request_repaint();
            }
        });
        let mut now = 10.;
        let mut next = Duration::ZERO;
        for (keys, panel, smooth) in [
            (vec![egui::Key::Escape], false, false),
            (vec![egui::Key::F1], true, false),
            (vec![egui::Key::F1], false, false),
            (vec![], false, true),
            (vec![], false, false),
        ] {
            b.app.insert_resource(smooth);
            for i in 0..40 {
                if i != 0 && next == Duration::MAX {
                    break;
                }
                now += STEP as f64;
                let mut input = raw(now);
                if i == 0 {
                    for &key in &keys {
                        tap(&mut input, key);
                    }
                }
                next = game(&mut b, &mut d, input, STEP).0;
                if panel || smooth {
                    assert!(next.is_zero());
                }
                assert_eq!(time(&b.app).fixed_tick, 601);
            }
            assert_eq!(next == Duration::MAX, !(panel || smooth));
        }
        let mut r = raw(now + 60.);
        tap(&mut r, egui::Key::Space);
        let next = game(&mut b, &mut d, r, 60.).0;
        assert!(
            next.is_zero()
                && b.app
                    .world()
                    .resources
                    .expect::<Input>()
                    .key_just_pressed(Key::Space)
        );
        assert_eq!(time(&b.app).discarded_real_dt, 60.);
        assert_eq!(
            b.app.world().resources.expect::<SceneStack>().top_name(),
            Some("Battle")
        );
    }
}
