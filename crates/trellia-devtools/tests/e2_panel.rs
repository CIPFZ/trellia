//! 实时统计面板由 F1 开关，检查最后一遍之后仍然有可接受的重绘回调。
#![forbid(unsafe_code)]
use std::sync::{Arc, Mutex};
use trellia_core::{App, FrameInput, InputEvent, Key, SimulationControl, Time};
use trellia_devtools::DevtoolsPlugin;
use trellia_scene::run_ui_hooks;

#[test]
fn f1_panel_refreshes_every_pass_and_stops_after_close() {
    let mut app = App::new();
    app.add_plugin(DevtoolsPlugin::default());
    app.world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .set_debug_paused(true);
    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.max_passes = 4.try_into().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    ctx.set_request_repaint_callback(move |r| log.lock().unwrap().push(r));
    for i in 0..64 {
        let events = if i == 0 || i == 32 {
            vec![
                InputEvent::KeyPressed(Key::F1),
                InputEvent::KeyReleased(Key::F1),
            ]
        } else {
            vec![]
        };
        app.frame(FrameInput {
            events,
            real_dt: Time::FIXED_DT,
            ..Default::default()
        });
        calls.lock().unwrap().clear();
        let mut out = ctx.run_ui(
            egui::RawInput {
                time: Some(i as f64 / 60.),
                ..Default::default()
            },
            |u| {
                run_ui_hooks(app.world_mut(), u.ctx());
                if u.ctx().current_pass_index() < 3 {
                    u.ctx().request_discard("E2 panel");
                }
            },
        );
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, 4);
        let n = ctx.cumulative_pass_nr();
        let active = calls
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.delay.is_zero() && r.current_cumulative_pass_nr + 1 >= n);
        if i < 32 {
            assert!(active);
        } else if i > 48 {
            assert!(!active);
        }
    }
    assert_eq!(app.world().resources.expect::<Time>().fixed_tick, 0);
}
