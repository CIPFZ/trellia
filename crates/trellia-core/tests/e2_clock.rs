//! ADR-025 时钟中断只影响一次外帧，纯模拟不读取它。
#![forbid(unsafe_code)]
use trellia_core::{App, FrameInput, SimulationControl, Time};
fn tick(a: &mut App, real_dt: f32) -> Time {
    a.frame(FrameInput {
        real_dt,
        ..Default::default()
    });
    *a.world().resources.expect()
}
fn control(a: &mut App) -> &mut SimulationControl {
    a.world_mut().resources.expect_mut()
}

#[test]
fn clock_reset_coalesces_across_pure_simulation_and_preserves_scale_and_remainder() {
    let mut a = App::new();
    a.world_mut().resources.expect_mut::<Time>().time_scale = 2.;
    let before = tick(&mut a, Time::FIXED_DT / 4.);
    control(&mut a).request_clock_reset();
    control(&mut a).request_clock_reset();
    a.step_ticks(3);
    let t = tick(&mut a, 60.);
    assert_eq!((t.fixed_tick, t.ticks_this_frame, t.frame), (3, 0, 2));
    assert_eq!(
        (t.real_dt, t.discarded_real_dt, t.dropped_simulation_dt),
        (60., 60., 0.)
    );
    assert_eq!((t.time_scale, t.alpha), (2., before.alpha));
    assert!(!control(&mut a).is_paused());
    assert_eq!(tick(&mut a, Time::FIXED_DT / 4.).fixed_tick, 4);
    assert_eq!(tick(&mut a, 60.).ticks_this_frame, 5);
}

#[test]
fn scene_freeze_consumes_reset_even_if_step_denied() {
    let mut a = App::new();
    control(&mut a).set_scene_policy(true, true);
    control(&mut a).request_clock_reset();
    control(&mut a).request_step();
    assert_eq!(tick(&mut a, 60.).fixed_tick, 0);
    assert!(!control(&mut a).step_pending());
    control(&mut a).set_scene_policy(false, false);
    assert_eq!(tick(&mut a, Time::FIXED_DT).fixed_tick, 1);
}

// ADR-031：冻结帧的 discarded_real_dt 恒等于 real_dt，阅读时钟只能靠该查询识别中断。
#[test]
fn clock_reset_applied_marks_only_the_consuming_frame() {
    let mut a = App::new();
    control(&mut a).set_scene_policy(true, false);
    let frozen = tick(&mut a, 60.);
    assert_eq!(frozen.discarded_real_dt, 60.);
    assert!(!control(&mut a).clock_reset_applied());
    control(&mut a).request_clock_reset();
    assert!(
        !control(&mut a).clock_reset_applied(),
        "请求尚未被帧准备消费"
    );
    let resumed = tick(&mut a, 60.);
    assert_eq!(resumed.discarded_real_dt, frozen.discarded_real_dt);
    assert!(control(&mut a).clock_reset_applied());
    a.step_ticks(2);
    assert!(
        control(&mut a).clock_reset_applied(),
        "纯模拟不改变外帧记录"
    );
    tick(&mut a, 60.);
    assert!(!control(&mut a).clock_reset_applied());
}
