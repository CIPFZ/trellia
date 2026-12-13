//! E1 锁定版本的 egui 输出与回调对照。所有时刻来自合成输入。
#![forbid(unsafe_code)]
use egui::{Context, RawInput, ViewportId};
use std::sync::{Arc, Mutex};
use std::time::Duration as D;
const PERIOD: D = D::from_millis(250);

fn run(ctx: &Context, t: f64, mut draw: impl FnMut(&Context)) -> D {
    let mut out = ctx.run_ui(
        RawInput {
            time: Some(t),
            ..Default::default()
        },
        |u| draw(u.ctx()),
    );
    out.textures_delta.clear();
    out.viewport_output[&ViewportId::ROOT].repaint_delay
}
fn warm() -> Context {
    let ctx = Context::default();
    for i in 0..8 {
        run(&ctx, i as f64 / 60., |_| {});
    }
    ctx
}
#[test]
fn empty_and_timed_root_after_warmup() {
    for timer in [false, true] {
        let ctx = warm();
        let delay = if timer {
            PERIOD - D::from_secs_f32(RawInput::default().predicted_dt)
        } else {
            D::MAX
        };
        for i in 8..128 {
            assert_eq!(
                run(&ctx, i as f64 / 60., |c| if timer {
                    c.request_repaint_after(PERIOD)
                }),
                delay
            );
        }
    }
}
#[test]
fn earliest_deadline_has_to_be_rearmed_and_can_be_early() {
    let ctx = warm();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    ctx.set_request_repaint_callback(move |r| log.lock().unwrap().push(r.delay));
    let lead = D::from_secs_f32(RawInput::default().predicted_dt);
    let wait = run(&ctx, 1., |c| {
        for ms in [500, 250, 400, 250] {
            c.request_repaint_after(D::from_millis(ms));
        }
    });
    assert_eq!(wait, PERIOD - lead);
    assert_eq!(*seen.lock().unwrap(), [2 * PERIOD - lead, wait]);
    // 距逻辑期限还剩 predicted_dt，正延迟折为零，不提前触发业务。
    assert_eq!(
        run(&ctx, 1. + wait.as_secs_f64(), |c| c
            .request_repaint_after(PERIOD - wait)),
        D::ZERO
    );
    assert_eq!(run(&ctx, 1.25, |c| c.request_repaint_after(PERIOD)), wait);
    assert_eq!(run(&ctx, 1.5, |_| {}), D::MAX);
}
#[test]
fn immediate_and_external_callback_settle_without_mouse_motion() {
    let ctx = warm();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    ctx.set_request_repaint_callback(move |r| log.lock().unwrap().push((r.viewport_id, r.delay)));
    let worker = ctx.clone();
    std::thread::spawn(move || {
        worker.request_repaint();
        worker.request_repaint();
    })
    .join()
    .unwrap();
    assert_eq!(*seen.lock().unwrap(), [(ViewportId::ROOT, D::ZERO)]);
    assert_eq!(run(&ctx, 1., |_| {}), D::ZERO);
    assert_eq!(run(&ctx, 2., |_| {}), D::MAX);
    assert_eq!(run(&ctx, 3., |c| c.request_repaint()), D::ZERO);
    assert_eq!(run(&ctx, 4., |_| {}), D::ZERO);
    assert_eq!(run(&ctx, 5., |_| {}), D::MAX);
    assert_eq!(seen.lock().unwrap().len(), 4);
}

#[test]
fn first_pass_timer_can_be_stale_even_with_finite_output() {
    for repeat in [false, true] {
        let ctx = warm();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        ctx.set_request_repaint_callback(move |r| {
            log.lock().unwrap().push(r.current_cumulative_pass_nr)
        });
        let delay = run(&ctx, 1., |c| {
            let first = c.current_pass_index() == 0;
            if first || repeat {
                c.request_repaint_after(PERIOD);
            }
            if first {
                c.request_discard("试验首遍期限");
            }
        });
        assert_eq!(
            delay,
            PERIOD - D::from_secs_f32(RawInput::default().predicted_dt)
        );
        let current = ctx.cumulative_pass_nr_for(ViewportId::ROOT);
        // eframe native/run.rs 处理 UserEvent 时的代际过滤。
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1 + usize::from(repeat));
        assert_eq!(
            calls.iter().any(|&nr| nr == current || nr + 1 == current),
            repeat
        );
    }
}
