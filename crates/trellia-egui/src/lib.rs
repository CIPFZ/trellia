//! # trellia-egui
//!
//! 职责：基于 eframe 的窗口后端：采集输入并翻译为 `FrameInput`、驱动 `App::frame`、
//! 用 egui Painter 绘制 `DrawList`（letterbox）、调用 UI 回调（场景 UI、调试面板）、
//! 用 rodio 执行音频请求（`RodioBackend`）。
//!
//! 对应用例：UC-20、UC-24、UC-25、UC-40、UC-41、UC-42、UC-50、UC-51、UC-52、UC-70、UC-87。
//!
//! 不负责：游戏逻辑、WASM / Web、手柄输入、自定义着色器。

#![forbid(unsafe_code)]

mod audio;
mod canvas;
pub use canvas::{Canvas, CanvasDevice, CanvasError};
mod fonts;
mod paint;
mod recovery;
mod repaint;
pub use repaint::RepaintPolicy;
mod texture;

use texture::WindowTextures;
pub use texture::{
    TextureDiagnostics, TextureIssue, TextureLimits, TexturePreflight, TextureReason, TextureStage,
};

pub use audio::RodioBackend;
pub use fonts::{CJK_FONT_NAME, FontIssue, font_definitions, inspect_font};

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::bail;
use trellia_assets::{Assets, Image};
use trellia_audio::{AudioBackend, AudioClip, AudioQueue};
use trellia_core::{App, Vec2};
use trellia_gfx::{DrawList, Viewport};

/// 窗口运行配置（SPEC.md 11.1，字段语义见 ADR-005）。对应 UC-20。
#[derive(Clone, Debug)]
pub struct RunConfig {
    /// 窗口标题（初始值；运行中可通过 [`WindowStatus`] 修改）。
    pub title: String,
    /// 设计分辨率；组装 App 时传给 `GfxPlugin::new`，`run` 会校验二者一致。
    pub logical_size: Vec2,
    /// 初始窗口尺寸（egui 逻辑点）。
    pub initial_window_px: (u32, u32),
    /// 是否开启垂直同步。
    pub vsync: bool,
    /// 资产根目录；组装 App 时传给 `AssetsPlugin`，后端不读取。
    pub asset_root: Option<PathBuf>,
    /// 追加的字体文件（如 CJK 子集，TTF / OTF），作为 egui 默认字体之后的回退字体（ADR-010）。
    pub font_path: Option<PathBuf>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            title: "Trellia".into(),
            logical_size: Vec2::new(1280.0, 720.0),
            initial_window_px: (1280, 720),
            vsync: true,
            asset_root: None,
            font_path: None,
        }
    }
}

/// 资源（仅 egui 后端插入，ADR-005）：窗口标题与上一帧 CPU 耗时。对应 UC-70。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowStatus {
    /// 窗口标题；修改后后端在帧末更新。
    pub title: String,
    /// 最近 60 帧的平均 CPU 帧耗时（毫秒）：eframe 统计的整帧 CPU 时间
    /// （`App::frame`、DrawList 转换、UI、tessellation 与绘制提交，不含 vsync 等待）。
    pub cpu_frame_ms: f32,
}

/// 以 eframe 窗口运行 App，直到窗口关闭或 `AppExit` 被置位。对应 UC-20、UC-40、UC-42、UC-87。
///
/// 根窗口明确隐藏时丢弃积压操作及恢复首批的混合操作。对仍按住的键，
/// 收到同键松开后才接收新按下。游戏应在取消时放弃未完成的交互。
///
/// # Errors
///
/// App 启动错误、缺少 `GfxPlugin`、`logical_size` 不一致、`font_path` 不可读或无法解析、
/// eframe 初始化失败，或根窗口能力与必需纹理预检失败时返回错误。字体错误在创建窗口前返回，
/// 可下转为 [FontIssue]；后两类纹理错误可下转为 [TextureIssue]。
pub fn run(mut app: App, cfg: RunConfig) -> anyhow::Result<()> {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();
    if !app.startup_errors().is_empty() {
        bail!("启动失败:\n{}", app.startup_errors().join("\n"));
    }
    let Some(viewport) = app.world().resources.get::<Viewport>() else {
        bail!("App 未添加 GfxPlugin（需要 Viewport 与 DrawList 资源）");
    };
    if (viewport.logical_size - cfg.logical_size)
        .abs()
        .max_element()
        > 0.5
    {
        bail!(
            "RunConfig.logical_size {:?} 与 GfxPlugin 的 {:?} 不一致",
            cfg.logical_size,
            viewport.logical_size
        );
    }
    app.insert_resource(WindowStatus {
        title: cfg.title.clone(),
        cpu_frame_ms: 0.0,
    });

    let (w, h) = cfg.initial_window_px;
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(cfg.title.clone())
            .with_inner_size([w as f32, h as f32]),
        renderer: eframe::Renderer::Glow,
        ..eframe::NativeOptions::default()
    };
    options.glow_options.vsync = cfg.vsync;
    // 打开窗口前读取并解析一次；未配置时不解析、不启动线程（ADR-034）。
    let font = cfg
        .font_path
        .as_deref()
        .map(fonts::load_extra)
        .transpose()?;
    let title = cfg.title.clone();
    // run_native 返回后仍可取回首个失败，状态仅属于本次运行。
    let fatal = std::sync::Arc::new(std::sync::OnceLock::new());
    let channel = fatal.clone();
    let result = eframe::run_native(
        &cfg.title,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.add_plugin(trellia_scene::EguiInput::default());
            if let Some(data) = font {
                fonts::setup_fonts(&cc.egui_ctx, data);
            }
            let mut backend = EguiApp::new(app, title, &cc.egui_ctx);
            backend.window.fatal = channel;
            Ok(Box::new(backend))
        }),
    );
    finish_window(result, fatal.get())
}

// eframe 的 AppCreation 将原始错误装箱。显式保留 source 以便调用方检查根因类型。
#[derive(Debug)]
struct CreationError(Box<dyn std::error::Error + Send + Sync>);
impl std::fmt::Display for CreationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("创建应用失败")
    }
}
impl std::error::Error for CreationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

fn finish_window(result: eframe::Result, first: Option<&TextureIssue>) -> anyhow::Result<()> {
    if let Some(issue) = first {
        return Err(issue.clone().into());
    }
    result.map_err(|error| {
        // NoGlutinConfigs 的源不要求 Send + Sync，跨 anyhow 边界保留其逐层文本。
        let cause = match error {
            eframe::Error::AppCreation(e) => anyhow::Error::new(CreationError(e)),
            eframe::Error::Winit(e) => anyhow::Error::new(e).context("创建窗口"),
            eframe::Error::WinitEventLoop(e) => anyhow::Error::new(e).context("窗口事件循环"),
            eframe::Error::Glutin(e) => anyhow::Error::new(e).context("GL 上下文"),
            eframe::Error::OpenGL(e) => anyhow::Error::new(e).context("Glow Painter"),
            eframe::Error::NoGlutinConfigs(template, e) => {
                let mut chain = Vec::new();
                let mut source = e.as_ref();
                while let Some(next) = source.source() {
                    chain.push(source.to_string());
                    source = next;
                }
                let mut cause = anyhow::Error::msg(source.to_string());
                for message in chain.into_iter().rev() {
                    cause = cause.context(message);
                }
                cause.context(format!("没有匹配的 GL 配置 {template:?}"))
            }
        };
        cause.context("Glow 窗口初始化或运行失败")
    })
}

struct EguiApp<B = RodioBackend> {
    app: App,
    audio: B,
    // 仅窗口设备后端需要逐遍检查和主动撤销，不扩展公共 AudioBackend。
    audio_pending: fn(&B) -> bool,
    close_audio: fn(&mut B),
    window: WindowTextures,
    textures: paint::TextureCache,
    repaint: repaint::WindowRepaint,
    recovery: recovery::Recovery,
    last_frame: Option<Instant>,
    shown_title: String,
    frame_ms: VecDeque<f32>,
    audio_wake: AudioWake,
}

/// 音频设备维护的窗口侧状态：恢复提示与下次维护期限（ADR-028）。
struct AudioWake {
    focused: bool,
    hidden: bool,
    resumed: bool,
    due: Option<Instant>,
}

impl Default for AudioWake {
    fn default() -> Self {
        Self {
            focused: true,
            hidden: false,
            resumed: false,
            due: None,
        }
    }
}

impl AudioWake {
    /// 根窗口重新获得焦点或从明确隐藏恢复时，提示后端可重新探测设备。
    fn observe(&mut self, raw: &egui::RawInput) {
        let hidden = raw.viewport().visible() == Some(false);
        self.resumed |= (raw.focused && !self.focused) || (self.hidden && !hidden);
        self.focused = raw.focused;
        self.hidden = hidden;
    }
}

impl EguiApp {
    fn new(app: App, title: String, ctx: &egui::Context) -> Self {
        let audio = RodioBackend::new();
        audio.attach_window(ctx);
        let mut window = Self::with_audio(app, title, audio);
        window.audio_pending = RodioBackend::needs_maintenance;
        window.close_audio = RodioBackend::close;
        window
    }
}

impl<B: AudioBackend> EguiApp<B> {
    fn with_audio(mut app: App, title: String, audio: B) -> Self {
        app.insert_resource(TextureDiagnostics::default());
        Self {
            app,
            audio,
            audio_pending: |_| false,
            close_audio: |_| {},
            window: WindowTextures::default(),
            textures: paint::TextureCache::default(),
            repaint: Default::default(),
            recovery: Default::default(),
            last_frame: None,
            shown_title: title,
            frame_ms: VecDeque::with_capacity(60),
            audio_wake: AudioWake::default(),
        }
    }

    /// 取走本帧音频请求交给后端，再维护一次输出设备。
    fn play_audio(&mut self) {
        let world = self.app.world_mut();
        if let Some(queue) = world.resources.get_mut::<AudioQueue>() {
            let requests: Vec<_> = queue.drain().collect();
            if !requests.is_empty() {
                let empty = Assets::<AudioClip>::default();
                let clips = world.resources.get::<Assets<AudioClip>>().unwrap_or(&empty);
                for req in requests {
                    self.audio.handle(req, clips);
                }
            }
        }
        let resumed = std::mem::take(&mut self.audio_wake.resumed);
        self.audio_wake.due = self.audio.maintain(Instant::now(), resumed);
    }

    // 重排只重复构建显示内容。模拟、输入和音频消费每个外层帧各一次。
    fn run_pass(&mut self, ui: &egui::Ui, dt: f32) -> Option<bool> {
        let ctx = ui.ctx();
        let first = ctx.current_pass_index() == 0;
        let limits = self.window.limits(ctx.input(|i| i.max_texture_side));
        if first && self.window.fatal.get().is_none() {
            self.window.before_frame(self.app.world_mut(), limits);
        }
        if self.window.fatal.get().is_some() {
            (self.close_audio)(&mut self.audio);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return None;
        }
        let exit = first.then(|| {
            self.repaint.before_game(self.app.world_mut());
            let mut input = trellia_scene::EguiInput::collect(ctx, dt);
            trellia_gfx::SpritePickingPlugin::prepare_hover(self.app.world_mut(), || {
                trellia_scene::EguiInput::blocks_hover(ctx)
            });
            // 真实失焦仍交给现有焦点语义。纯遮挡取消不伪造松开。
            if self.recovery.root_ui()
                && !input
                    .events
                    .contains(&trellia_core::InputEvent::Focused(false))
            {
                // 在 PointerGone 之前取消按住，录下的帧即可重建相同输入。
                input.events.insert(0, trellia_core::InputEvent::CancelHeld);
            }
            self.app.frame(input).exit_requested
        });
        self.paint(ui, limits);
        trellia_scene::run_ui_hooks(self.app.world_mut(), ctx);
        if let Some(exit) = exit
            && !self.repaint.closing
        {
            // 退出帧仍交付一次，但先撤销设备链路，避免维护启动新任务。
            if exit {
                (self.close_audio)(&mut self.audio);
            }
            self.play_audio();
        }
        exit
    }

    fn paint(&mut self, ui: &egui::Ui, limits: TextureLimits) {
        let ctx = ui.ctx();
        let world = self.app.world_mut();
        let viewport = *world.resources.expect::<Viewport>();
        let Some(mut list) = world.resources.remove::<DrawList>() else {
            self.textures
                .prepare(ctx, &[], world.resources.get::<Assets<Image>>(), limits);
            let diagnostics = world.resources.expect_mut::<TextureDiagnostics>();
            diagnostics.update(Default::default());
            diagnostics.update_draw(Default::default());
            return;
        };
        let cmds = list.sorted();
        let issues =
            self.textures
                .prepare(ctx, cmds, world.resources.get::<Assets<Image>>(), limits);
        let diagnostics = world.resources.expect_mut::<TextureDiagnostics>();
        diagnostics.update(issues);
        let map = paint::Mapper {
            viewport,
            pixels_per_point: ctx.pixels_per_point(),
        };
        let painter = ui.painter();
        // letterbox 区域与逻辑区域底色均为黑色；逻辑区域外的内容被裁剪
        painter.rect_filled(ctx.content_rect(), 0.0, egui::Color32::BLACK);
        let clip = egui::Rect::from_min_max(map.pos(Vec2::ZERO), map.pos(viewport.logical_size));
        let errors = paint::paint(&painter.with_clip_rect(clip), cmds, map, &self.textures);
        diagnostics.update_draw(errors);
        world.resources.insert(list);
    }
}

impl<B: AudioBackend> eframe::App for EguiApp<B> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id == egui::ViewportId::ROOT {
            if raw.viewport().close_requested() {
                (self.close_audio)(&mut self.audio);
            }
            self.repaint.begin_input();
            self.audio_wake.observe(raw);
        }
        self.recovery.filter(ctx, raw);
        self.window.observe(raw);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.repaint.logic(self.app.world(), ctx);
        if self.window.fatal.get().is_some() {
            (self.close_audio)(&mut self.audio);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.ui_at(ui, frame, Instant::now());
    }
}

impl<B: AudioBackend> EguiApp<B> {
    fn ui_at(&mut self, ui: &egui::Ui, frame: &eframe::Frame, started: Instant) {
        self.repaint.root_ui();
        let real_dt = self
            .last_frame
            .map_or(0.0, |t| started.duration_since(t).as_secs_f32());
        let ctx = ui.ctx();
        if let Some(exit) = self.run_pass(ui, real_dt) {
            self.last_frame = Some(started);
            self.sync_status(ctx, frame, started);
            if exit && !self.repaint.closing {
                self.repaint.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.window.fatal.get().is_none() && !self.repaint.closing {
            // 设备重试期限由后端持有，每遍按剩余时间续约，避免冻结窗口错过。
            if (self.audio_pending)(&self.audio) {
                ctx.request_repaint();
            } else if let Some(due) = self.audio_wake.due {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
            repaint::schedule(self.app.world(), ctx, &self.shown_title);
        }
    }

    fn sync_status(&mut self, ctx: &egui::Context, frame: &eframe::Frame, started: Instant) {
        // 优先使用 eframe 统计的上一帧完整 CPU 耗时（含 tessellation 与绘制提交，不含 vsync 等待）
        let ms = frame
            .info()
            .cpu_usage
            .unwrap_or_else(|| started.elapsed().as_secs_f32())
            * 1000.0;
        if self.frame_ms.len() == 60 {
            self.frame_ms.pop_front();
        }
        self.frame_ms.push_back(ms);
        let avg = self.frame_ms.iter().sum::<f32>() / self.frame_ms.len() as f32;
        if let Some(status) = self.app.world_mut().resources.get_mut::<WindowStatus>() {
            status.cpu_frame_ms = avg;
            if status.title != self.shown_title {
                self.shown_title.clone_from(&status.title);
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(status.title.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_rejects_app_without_gfx() {
        let err = run(App::new(), RunConfig::default()).unwrap_err();
        assert!(err.to_string().contains("GfxPlugin"), "{err}");
    }

    #[test]
    fn run_rejects_startup_errors() {
        let mut app = App::new();
        app.record_startup_error("读取失败 /a/b.png");
        let err = run(app, RunConfig::default()).unwrap_err();
        assert!(err.to_string().contains("/a/b.png"), "{err}");
    }

    #[test]
    fn run_rejects_logical_size_mismatch() {
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(640.0, 360.0)));
        let err = run(app, RunConfig::default()).unwrap_err();
        assert!(err.to_string().contains("logical_size"), "{err}");
    }

    #[test]
    fn run_rejects_bad_font_before_creating_window() {
        // 这些路径都在 run_native 之前返回；若误放行会尝试打开窗口并在测试中失败。
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/font-preflight");
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("run-corrupt.ttf");
        std::fs::write(&bad, [0u8, 1, 0, 0, 0, 4, 0, 0, 0xAB, 0xAB]).unwrap();
        let missing = dir.join("run-missing.ttf");
        let _ = std::fs::remove_file(&missing);
        for (path, read) in [(bad, false), (missing, true)] {
            let mut app = App::new();
            app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)));
            let cfg = RunConfig {
                font_path: Some(path.clone()),
                ..RunConfig::default()
            };
            let err = run(app, cfg).unwrap_err();
            let issue = err.downcast_ref::<FontIssue>().expect("可下转为 FontIssue");
            assert_eq!(matches!(issue, FontIssue::Read { .. }), read, "{issue}");
            assert!(err.to_string().contains(&*path.to_string_lossy()), "{err}");
        }
    }

    #[test]
    fn window_first_ui_drains_once_and_relayout_defers_only_new_requests() {
        use trellia_audio::{AudioBus, AudioPlugin, AudioRequest};
        use trellia_core::Time;
        #[derive(Default)]
        struct Recorder(Vec<AudioRequest>);
        impl AudioBackend for Recorder {
            fn handle(&mut self, req: AudioRequest, _: &Assets<AudioClip>) {
                self.0.push(req);
            }
        }
        for first_writes in [false, true] {
            let mut app = App::new();
            app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)))
                .add_plugin(AudioPlugin)
                .insert_resource(first_writes);
            trellia_scene::add_ui_hook(&mut app, |w, ctx| {
                if w.resources.expect::<Time>().frame != 1 {
                    return;
                }
                let first = *w.resources.expect::<bool>();
                if ctx.current_pass_index() != 0 {
                    let pending = w.resources.expect::<AudioQueue>().peek().len();
                    w.resources.insert(pending);
                }
                let q = w.resources.expect_mut::<AudioQueue>();
                if ctx.current_pass_index() == 0 {
                    if first {
                        q.stop_music();
                        q.stop_music();
                    }
                    ctx.request_discard("C3");
                } else {
                    if first {
                        q.set_bus_volume(AudioBus::Sfx, 0.5);
                    } else {
                        q.stop_music();
                    }
                }
            });
            let mut backend = EguiApp::with_audio(app, String::new(), Recorder::default());
            let ctx = egui::Context::default();
            ctx.add_plugin(trellia_scene::EguiInput::default());
            let mut passes = 0;
            for frame in 1..=3 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    passes += 1;
                    backend.run_pass(ui, 0.0);
                });
                out.textures_delta.clear();
                let res = &backend.app.world().resources;
                assert_eq!(res.expect::<Time>().frame, frame);
                assert_eq!(*res.expect::<usize>(), 0);
                assert_eq!(
                    res.expect::<AudioQueue>().peek().len(),
                    usize::from(frame == 1)
                );
                let actual = std::mem::take(&mut backend.audio.0);
                match (frame, first_writes) {
                    (1, true) => assert!(matches!(
                        actual.as_slice(),
                        [AudioRequest::StopMusic, AudioRequest::StopMusic]
                    )),
                    (2, true) => assert!(matches!(
                        actual.as_slice(),
                        [AudioRequest::SetBusVolume { .. }]
                    )),
                    (2, false) => assert!(matches!(actual.as_slice(), [AudioRequest::StopMusic])),
                    _ => assert!(actual.is_empty()),
                }
            }
            assert_eq!(passes, 4);
        }
    }

    #[test]
    fn window_relayout_consumes_one_debug_step_and_keeps_next_request() {
        use trellia_core::{SimulationControl, Time};
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)));
        let c = app.world_mut().resources.expect_mut::<SimulationControl>();
        c.set_debug_paused(true);
        c.request_step();
        let mut backend = EguiApp::with_audio(app, String::new(), RodioBackend::silent());
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        let mut passes = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            passes += 1;
            backend.run_pass(ui, 0.0);
            if ui.ctx().current_pass_index() == 0 {
                backend
                    .app
                    .world_mut()
                    .resources
                    .expect_mut::<SimulationControl>()
                    .request_step();
                ui.ctx().request_discard("B4 单步重排");
            }
        });
        output.textures_delta.clear();
        assert_eq!(passes, 2);
        let res = &backend.app.world().resources;
        assert_eq!(
            (res.expect::<Time>().frame, res.expect::<Time>().fixed_tick),
            (1, 1)
        );
        assert!(res.expect::<SimulationControl>().step_pending());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            backend.run_pass(ui, 0.0);
        });
        output.textures_delta.clear();
        let res = &backend.app.world().resources;
        assert_eq!(
            (res.expect::<Time>().frame, res.expect::<Time>().fixed_tick),
            (2, 2)
        );
        assert!(!res.expect::<SimulationControl>().step_pending());
    }

    #[test]
    fn window_relayout_does_not_step_or_inject_twice() {
        use trellia_core::{Input, MouseButton, Time};
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280.0, 720.0)));
        let mut backend = EguiApp::with_audio(app, String::new(), RodioBackend::silent());
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        let mut passes = 0;
        for i in 0..2 {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            if i == 1 {
                raw.events.push(egui::Event::PointerButton {
                    pos: egui::pos2(100.0, 200.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                });
            }
            let mut out = ctx.run_ui(raw, |ui| {
                passes += 1;
                backend.run_pass(ui, Time::FIXED_DT);
                if i == 1 && ui.ctx().current_pass_index() == 0 {
                    ui.ctx().request_discard("B2 重排");
                }
            });
            out.textures_delta.clear();
        }
        let res = &backend.app.world().resources;
        assert_eq!(passes, 3);
        assert_eq!(
            (res.expect::<Time>().frame, res.expect::<Time>().fixed_tick),
            (2, 2)
        );
        assert_eq!(
            res.expect::<Input>()
                .presses(MouseButton::Left)
                .collect::<Vec<_>>(),
            [Vec2::new(100.0, 200.0)]
        );
    }
}

#[cfg(test)]
mod audio_tests;

#[cfg(test)]
mod d4_tests;

#[cfg(test)]
mod d6_tests;

#[cfg(test)]
mod e2_tests;

#[cfg(test)]
mod e4_tests;

#[cfg(test)]
mod affine_tests;

#[cfg(test)]
mod p2_tests;
