//! 外帧拒绝异常时间时，控制请求、余量和下一次正常推进仍然有效。
#![forbid(unsafe_code)]
use trellia_core::{App, FrameInput, InputEvent, SimulationControl, Stage, Time};

const DT: f32 = Time::FIXED_DT;
const INVALID: [f32; 3] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];

fn control(app: &mut App) -> &mut SimulationControl {
    app.world_mut().resources.expect_mut()
}

fn frame(app: &mut App, real_dt: f32, scale: f32, events: Vec<InputEvent>) -> Time {
    app.world_mut().resources.expect_mut::<Time>().time_scale = scale;
    app.frame(FrameInput {
        real_dt,
        events,
        ..Default::default()
    });
    let t = *app.world().resources.expect::<Time>();
    assert_eq!(t.real_dt.to_bits(), real_dt.to_bits());
    assert_eq!(t.time_scale.to_bits(), scale.to_bits());
    t
}

fn check(t: Time, ticks: u32, alpha: f32) {
    assert!((0.0..1.0).contains(&t.alpha), "{t:?}");
    assert!((t.alpha - alpha).abs() < 1e-5, "{t:?}");
    assert_eq!(t.ticks_this_frame, ticks);
    assert!(t.discarded_real_dt.is_finite() && t.dropped_simulation_dt.is_finite());
}

#[test]
fn recovery_over_sixty_frames() {
    let mut results = Vec::new();
    for (dt, scale) in [(DT, 1.0), (DT, f32::NAN), (f32::INFINITY, 0.0)] {
        let mut app = App::new();
        let mut t = frame(&mut app, dt, scale, vec![]);
        for _ in 0..60 {
            t = frame(&mut app, DT, 1.0, vec![]);
        }
        eprintln!(
            "first=({dt}, {scale}) tick={} alpha={}",
            t.fixed_tick, t.alpha
        );
        results.push(t);
    }
    for (t, expected) in results.into_iter().zip([61, 60, 60]) {
        assert_eq!((t.frame, t.fixed_tick), (61, expected));
        check(t, 1, 0.0);
    }
}

fn reject(dt: f32, scale: f32) {
    let mut app = App::new();
    check(frame(&mut app, DT / 2.0, 1.0, vec![]), 0, 0.5);
    let bad = frame(&mut app, dt, scale, vec![]);
    check(bad, 0, 0.5);
    assert!(bad.dropped_simulation_dt.abs() < f32::EPSILON);
    assert!(bad.discarded_real_dt.abs() < f32::EPSILON);
    check(frame(&mut app, DT / 2.0, 1.0, vec![]), 1, 0.0);
}

#[test]
fn invalid_deltas_and_scales_preserve_remainder() {
    for bad in INVALID {
        reject(bad, 1.0);
        reject(DT, bad);
        reject(bad, 0.0);
    }
}

#[test]
fn scaled_overflow_is_rejected_before_overload_handling() {
    reject(f32::MAX, 2.0);
}

#[test]
fn finite_inputs_keep_clamping_and_overload_rules() {
    reject(-1.0, 1.0);
    reject(DT, -1.0);
    reject(f32::MAX, 0.0);
    let mut app = App::new();
    check(frame(&mut app, DT, f32::MAX, vec![]), 4, 0.0);
    let large = frame(&mut app, 1.0, 1.0, vec![]);
    check(large, 5, 0.0);
    assert!((large.dropped_simulation_dt - (1.0 - 5.0 * DT)).abs() < 1e-6);
}

#[test]
fn control_consumes_requests_even_when_time_is_invalid() {
    let mut app = App::new();
    check(frame(&mut app, DT / 2.0, 1.0, vec![]), 0, 0.5);
    control(&mut app).set_debug_paused(true);
    control(&mut app).request_step();
    control(&mut app).request_clock_reset();
    app.step_ticks(2);
    assert!(control(&mut app).step_pending());
    let step = frame(&mut app, f32::INFINITY, f32::NAN, vec![]);
    check(step, 1, 0.5);
    assert_eq!((step.frame, step.fixed_tick), (2, 3));
    assert!(!control(&mut app).step_pending());
    assert!(control(&mut app).clock_reset_applied());
    let paused = frame(&mut app, DT, f32::NAN, vec![]);
    check(paused, 0, 0.5);
    assert!((paused.discarded_real_dt - DT).abs() < f32::EPSILON);
    assert!(!control(&mut app).clock_reset_applied());
    control(&mut app).set_pause_on_focus_loss(true);
    control(&mut app).request_step();
    check(
        frame(&mut app, f32::NAN, 1.0, vec![InputEvent::Focused(false)]),
        0,
        0.5,
    );
    assert!(!control(&mut app).step_pending());
    check(
        frame(&mut app, DT, 1.0, vec![InputEvent::Focused(true)]),
        0,
        0.5,
    );
    control(&mut app).set_debug_paused(false);
    control(&mut app).request_step();
    check(frame(&mut app, DT, f32::INFINITY, vec![]), 0, 0.5);
    assert!(!control(&mut app).step_pending());
    check(frame(&mut app, DT / 2.0, 1.0, vec![]), 1, 0.0);
}

#[test]
fn fixed_dt_writes_cannot_change_budget_or_interpolation() {
    let mut app = App::new();
    app.add_system(Stage::PreUpdate, |world| {
        world.resources.expect_mut::<Time>().fixed_dt = f32::NAN;
    });
    for bad in INVALID.into_iter().chain([0.0, -DT, DT * 2.0]) {
        app.world_mut().resources.expect_mut::<Time>().fixed_dt = bad;
        let t = frame(&mut app, DT, 1.0, vec![]);
        check(t, 1, 0.0);
        assert_eq!(t.fixed_dt.to_bits(), DT.to_bits());
    }
}
