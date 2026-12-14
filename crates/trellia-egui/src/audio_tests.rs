//! 输出设备维护与窗口调度（ADR-025、ADR-028）。
use super::*;
use eframe::App as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use trellia_audio::{AudioPlugin, AudioRequest};
use trellia_core::SimulationControl;

const ROOT: egui::ViewportId = egui::ViewportId::ROOT;

/// 记录维护调用，返回可控的期限。
#[derive(Default)]
struct Probe {
    requests: Vec<AudioRequest>,
    maintained: Vec<bool>,
    due_in: Option<Duration>,
}

impl AudioBackend for Probe {
    fn handle(&mut self, req: AudioRequest, _: &Assets<AudioClip>) {
        self.requests.push(req);
    }

    fn maintain(&mut self, now: Instant, resumed: bool) -> Option<Instant> {
        self.maintained.push(resumed);
        self.due_in.map(|d| now + d)
    }
}

type Calls = Arc<Mutex<Vec<(u64, Duration)>>>;

struct Window {
    b: EguiApp<Probe>,
    ctx: egui::Context,
    calls: Calls,
    t: f64,
}

impl Window {
    fn new(policy: RepaintPolicy, due_in: Option<Duration>) -> Self {
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280., 720.)))
            .add_plugin(AudioPlugin)
            .insert_resource(policy);
        app.world_mut()
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(true);
        let probe = Probe {
            due_in,
            ..Probe::default()
        };
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        let calls = Calls::default();
        let log = calls.clone();
        ctx.set_request_repaint_callback(move |info| {
            if info.viewport_id == ROOT {
                log.lock()
                    .unwrap()
                    .push((info.current_cumulative_pass_nr, info.delay));
            }
        });
        Self {
            b: EguiApp::with_audio(app, String::new(), probe),
            ctx,
            calls,
            t: 0.0,
        }
    }

    /// 一个外帧；`passes > 1` 时首遍请求重排。
    fn frame(&mut self, passes: usize, focused: bool) -> Option<Duration> {
        self.t += 1.0 / 60.0;
        let mut raw = egui::RawInput {
            time: Some(self.t),
            focused,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 720.),
            )),
            ..Default::default()
        };
        self.calls.lock().unwrap().clear();
        self.b.raw_input_hook(&self.ctx, &mut raw);
        let mut f = eframe::Frame::_new_kittest();
        let mut out = self.ctx.run_ui(raw, |ui| {
            self.b.logic(ui.ctx(), &mut f);
            self.b.ui(ui, &mut f);
            if ui.ctx().current_pass_index() + 1 < passes {
                ui.ctx().request_discard("音频维护");
            }
        });
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, passes);
        // 只有最后一遍或其前一遍登记的回调仍被 eframe 接受。
        let n = self.ctx.cumulative_pass_nr_for(ROOT);
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| n == *p || n == *p + 1)
            .map(|(_, d)| *d)
            .min()
    }
}

#[test]
fn maintenance_runs_once_per_outer_frame_and_renews_deadline_each_pass() {
    let mut w = Window::new(RepaintPolicy::WhenFrozen, Some(Duration::from_secs(4)));
    // 先让首帧的暂停裁决和布局工作结束
    for _ in 0..3 {
        w.frame(1, true);
    }
    w.b.audio.maintained.clear();
    for passes in [1, 2, 1, 2] {
        let delay = w.frame(passes, true).expect("冻结窗口仍按设备期限唤醒");
        assert!(
            delay > Duration::from_secs(3) && delay <= Duration::from_secs(4),
            "{delay:?}"
        );
    }
    assert_eq!(w.b.audio.maintained, [false; 4], "重排不重复维护");
    assert!(w.b.audio.requests.is_empty());
}

#[test]
fn exhausted_backend_lets_frozen_window_wait() {
    let mut w = Window::new(RepaintPolicy::WhenFrozen, None);
    w.frame(1, true);
    assert_eq!(w.frame(2, true), None, "没有期限时不定时唤醒");
    let mut c = Window::new(RepaintPolicy::Continuous, None);
    assert_eq!(c.frame(1, true), Some(Duration::ZERO), "默认策略不变");
}

#[test]
fn focus_regain_hints_backend_once() {
    let mut w = Window::new(RepaintPolicy::Continuous, None);
    w.frame(1, true);
    w.frame(1, false);
    w.frame(2, true);
    w.frame(1, true);
    assert_eq!(w.b.audio.maintained, [false, false, true, false]);
}

#[test]
fn retry_request_is_delivered_in_order_with_other_audio() {
    let mut w = Window::new(RepaintPolicy::Continuous, None);
    let q = w.b.app.world_mut().resources.expect_mut::<AudioQueue>();
    q.stop_music();
    q.retry_output();
    w.frame(1, true);
    assert!(matches!(
        w.b.audio.requests.as_slice(),
        [AudioRequest::StopMusic, AudioRequest::RetryOutput]
    ));
    assert_eq!(w.b.audio.maintained.len(), 1);
}
