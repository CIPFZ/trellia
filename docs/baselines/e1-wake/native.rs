//! 可选原生窗口复查。只记录回调，沿用实际后端的时钟、请求和垂直同步。
use super::*;
use trellia_core::{Input, Key, Time};
use trellia_scene::{EguiInput, SceneStack};

struct Monitor {
    inner: EguiApp,
    paused_at: Option<Instant>,
    start: Option<Instant>,
    space: Option<Instant>,
    frames: usize,
    passes: usize,
    logic: usize,
    finished: bool,
}
impl eframe::App for Monitor {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: egui::Key::Space,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        }) {
            self.space.get_or_insert_with(Instant::now);
        }
        self.inner.raw_input_hook(ctx, raw);
    }
    fn logic(&mut self, ctx: &egui::Context, f: &mut eframe::Frame) {
        if self.start.is_some() && !self.finished {
            self.logic += 1;
        }
        self.inner.logic(ctx, f);
    }
    fn ui(&mut self, ui: &mut egui::Ui, f: &mut eframe::Frame) {
        self.inner.ui(ui, f);
        if self.finished {
            return;
        }
        let first = ui.ctx().current_pass_index() == 0;
        let r = &self.inner.app.world().resources;
        let paused = r.expect::<SceneStack>().top_name() == Some("Paused");
        if let Some(t) = self.start {
            self.passes += 1;
            self.frames += usize::from(first);
            if first && !paused {
                self.finished = true;
                println!(
                    "end elapsed_s={:.6} outer={} passes={} logic={} time={:?}",
                    t.elapsed().as_secs_f64(),
                    self.frames,
                    self.passes,
                    self.logic,
                    r.expect::<Time>()
                );
                if r.expect::<Input>().key_just_pressed(Key::Space)
                    && let Some(s) = self.space
                {
                    println!("raw_space_to_first_ui_end_ns={}", s.elapsed().as_nanos());
                }
            }
        } else if first && paused {
            if self
                .paused_at
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs()
                >= 5
            {
                self.start = Some(Instant::now());
                self.space = None;
                println!("start");
            }
        } else if !paused {
            self.paused_at = None;
        }
    }
}
pub(super) fn measure() {
    let cfg = RunConfig::default();
    let mut opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default().with_inner_size([1280., 720.]),
        ..Default::default()
    };
    opts.glow_options.vsync = cfg.vsync;
    let mut app = lane_demo::build_app(42);
    assert!(app.startup_errors().is_empty());
    eframe::run_native(
        "E1 - Esc to pause, Space to resume",
        opts,
        Box::new(move |cc| {
            cc.egui_ctx.add_plugin(EguiInput::default());
            app.insert_resource(WindowStatus::default());
            Ok(Box::new(Monitor {
                inner: EguiApp::new(app, String::new()),
                paused_at: None,
                start: None,
                space: None,
                frames: 0,
                passes: 0,
                logic: 0,
                finished: false,
            }))
        }),
    )
    .unwrap();
}
