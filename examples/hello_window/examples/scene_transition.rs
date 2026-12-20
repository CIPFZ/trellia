//! 用中性测试面板观察准备、取消、失败与帧末替换（UC-30～32、60、62）。
#![forbid(unsafe_code)]

use hello_window::dialogue::FontSource;
use trellia::{
    egui::{self, Align2, Color32, Context, Frame, Id, RichText, Sense, Ui},
    egui_backend::{RepaintPolicy, TextureLimits},
    gfx::preload::Limits,
    prelude::*,
    transition::{SceneTransition, Status},
    ui::{Theme, primary, secondary},
};

const SMALL: &str = "demo/placeholder_8x8.png";
const ATLAS: &str = "demo/walker.atlas.ron";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let font = std::env::var_os("TRELLIA_UI_FONT")
        .map(std::path::PathBuf::from)
        .or_else(|| FontSource::system().map(|source| source.path))
        .ok_or("未找到中文字体，请将 TRELLIA_UI_FONT 设为中文字体文件路径")?;
    let cfg = trellia::RunConfig {
        title: "Trellia · 场景切换".into(),
        initial_window_px: (760, 600),
        font_path: Some(font),
        ..Default::default()
    };
    trellia::run_egui(build(&cfg)?, cfg)?;
    Ok(())
}

fn build(cfg: &trellia::RunConfig) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin {
        root: cfg.asset_root.clone(),
    })
    .add_plugin(GfxPlugin::new(cfg.logical_size));
    let r = &mut app.world_mut().resources;
    let server = r
        .get::<AssetServer>()
        .ok_or("找不到 assets，请设置 TRELLIA_ASSETS")?;
    let transition = SceneTransition::new(
        server,
        Limits {
            max_images: 1,
            ..Limits::default()
        },
    )?;
    // 初始面板走同步入口，切换时复用同一路径。
    let image = server.load_image(SMALL)?;
    r.get_mut::<Assets<Image>>()
        .ok_or("缺少图片表")?
        .add_with_path(SMALL, image);
    app.insert_resource(Demo {
        transition,
        action: None,
        limit: false,
        from_fault: false,
        delay: 0.,
        focus: true,
    })
    .insert_resource(RepaintPolicy::WhenFrozen)
    .add_plugin(ScenePlugin::new(Panel::new("A")))
    .add_system(Stage::PostUpdate, drive);
    Ok(app)
}

enum Action {
    Start(&'static str, bool),
    Cancel,
    Retry,
    Confirm,
}

struct Demo {
    transition: SceneTransition,
    action: Option<Action>,
    limit: bool,
    from_fault: bool,
    delay: f32,
    focus: bool,
}

fn drive(w: &mut World) {
    let Some(mut demo) = w.resources.remove::<Demo>() else {
        return;
    };
    let side = w
        .resources
        .get::<TextureLimits>()
        .map(|v| v.effective_max_side);
    let t = &mut demo.transition;
    let before = t.status();
    // UI 只发出意图。含 RON 读取的请求和重试、确认前的复查都在此处各执行一次。
    match demo.action.take() {
        Some(Action::Start(target, fault)) => {
            demo.limit = fault;
            demo.from_fault = fault;
            t.request(Panel::new(target), &[SMALL], &[ATLAS]);
            demo.delay = 0.;
        }
        Some(Action::Retry) => {
            demo.limit = false;
            t.retry();
            demo.delay = 0.;
        }
        Some(Action::Cancel) => t.cancel(),
        Some(Action::Confirm) if t.commit(w, side) => demo.from_fault = false,
        Some(Action::Confirm) | None => {}
    }
    if t.status() == Status::Loading {
        // 两张夹具都很小。示例特意隔半秒才接收下一项，让缓存命中时也能中途取消。
        demo.delay -= w.resources.expect::<Time>().real_dt;
        if demo.delay <= 0. {
            t.pump(w, if demo.limit { Some(8) } else { side });
            demo.delay = 0.55;
        }
    }
    demo.focus |= before != t.status();
    w.resources.insert(demo);
}

struct Panel {
    name: &'static str,
    count: u32,
    sample: [bool; 64],
}
impl Panel {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            count: 0,
            sample: [false; 64],
        }
    }

    fn body(&mut self, ui: &mut Ui, demo: &mut Demo, theme: Theme, images: usize, atlases: usize) {
        let next = if self.name == "A" { "B" } else { "A" };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("场景切换").strong().color(theme.accent));
            ui.weak(format!("已登记   {images} 张图片  /  {atlases} 份图集"));
        });
        ui.add_space(4.);
        Frame::new()
            .fill(theme.control)
            .inner_margin(16.)
            .corner_radius(14.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    // 当前图片的 8 × 8 采样。A 显示棋盘红色通道，B 显示图集首帧的不透明区域。
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(96.), Sense::hover());
                    for (i, &on) in self.sample.iter().enumerate() {
                        let center =
                            rect.min + egui::vec2((i % 8) as f32 + 0.5, (i / 8) as f32 + 0.5) * 12.;
                        ui.painter().circle_filled(
                            center,
                            4.,
                            if on { theme.accent } else { theme.border },
                        );
                    }
                    ui.add_space(10.);
                    ui.vertical(|ui| {
                        ui.heading(format!("测试面板 {}", self.name));
                        ui.label(if self.name == "A" {
                            "图片采样  /  红色通道"
                        } else {
                            "图集采样  /  不透明度"
                        });
                        ui.weak(format!("本页计数   {:02}", self.count));
                    });
                });
            });
        ui.add_space(2.);
        let status = demo.transition.status();
        let (done, total) = demo.transition.progress();
        match status {
            Status::Idle => {
                ui.label(format!("下一页 · 面板 {next}"));
                ui.add(egui::ProgressBar::new(0.).desired_height(7.));
                ui.weak("准备一张图片和一份图集，确认后切换。");
            }
            Status::Loading | Status::Ready | Status::Failed => {
                let (title, color) = match status {
                    Status::Ready => ("已就绪", theme.accent),
                    Status::Failed => ("准备失败", Color32::from_rgb(255, 177, 137)),
                    _ => ("准备中", theme.text),
                };
                ui.colored_label(
                    color,
                    format!("面板 {next}   ·   {title}      {done} / {total}"),
                );
                ui.add(
                    egui::ProgressBar::new(done as f32 / total as f32)
                        .fill(color)
                        .desired_height(7.),
                );
                if let Some(error) = demo.transition.error() {
                    if demo.limit
                        && matches!(error,AssetError::Validation{path,..} if path.ends_with("walker.png"))
                    {
                        ui.label("walker.png 的边长超过演练上限 8 px。恢复后可重新准备。");
                    } else {
                        ui.label(error.to_string());
                    }
                } else if status == Status::Ready {
                    ui.weak("资源已通过检查。可以切换，也可以留在本页。");
                } else {
                    ui.weak("当前面板仍可操作。按 Esc 取消。");
                }
            }
        }
        ui.add_space(4.);
        // 重排仍布局控件，但只在首遍接收一个动作。新状态的第一帧仅恢复焦点。
        let active = ui.ctx().current_pass_index() == 0
            && !demo.focus
            && ui.input(|i| i.focused && !i.events.contains(&egui::Event::WindowFocused(false)));
        let button = |ui: &mut Ui, text: &str, emphasis: bool| {
            ui.push_id((self.name, text), |ui| {
                if emphasis {
                    primary(ui, text)
                } else {
                    secondary(ui, text)
                }
            })
            .inner
        };
        ui.horizontal_wrapped(|ui| {
            let (first, action) = match status {
                Status::Idle => (
                    button(ui, &format!("准备 {next}"), true),
                    Action::Start(next, false),
                ),
                Status::Loading => (button(ui, "取消准备", false), Action::Cancel),
                Status::Ready => (button(ui, &format!("切换到 {next}"), true), Action::Confirm),
                Status::Failed => (
                    button(
                        ui,
                        if demo.limit {
                            "恢复并重试"
                        } else {
                            "重试"
                        },
                        true,
                    ),
                    Action::Retry,
                ),
            };
            let focus_fault = status == Status::Idle && demo.from_fault;
            if demo.focus && !focus_fault {
                first.request_focus();
            }
            if active && first.clicked() {
                demo.action = Some(action);
            }
            if status == Status::Idle {
                let fault = button(ui, "演练超限", false);
                if demo.focus && focus_fault {
                    fault.request_focus();
                }
                if active && fault.clicked() {
                    demo.action.get_or_insert(Action::Start(next, true));
                }
            } else if status != Status::Loading && button(ui, "留在本页", false).clicked() && active
            {
                demo.action.get_or_insert(Action::Cancel);
            }
            if button(ui, "计数 +1", false).clicked() && active && demo.action.is_none() {
                self.count = self.count.saturating_add(1);
                // 计数标签位于按钮上方，冻结窗口需要再画一次。
                ui.ctx().request_discard("update counter");
                ui.ctx().request_repaint();
            }
        });
        demo.focus = false;
        ui.add_space(3.);
        ui.separator();
        ui.weak("Tab  移动焦点      回车  选择      Esc  取消");
    }
}

impl Scene for Panel {
    fn name(&self) -> &'static str {
        self.name
    }
    fn freezes_simulation(&self) -> bool {
        true
    }
    fn on_enter(&mut self, w: &mut World) {
        let images = w.resources.expect::<Assets<Image>>();
        let (handle, src, channel) = if self.name == "A" {
            let Some(key) = images.handle_by_path(SMALL) else {
                return;
            };
            (key, Rect::from_min_size(Vec2::ZERO, Vec2::splat(8.)), 0)
        } else {
            let atlases = w.resources.expect::<Assets<Atlas>>();
            let Some(atlas) = atlases.handle_by_path(ATLAS).and_then(|k| atlases.get(k)) else {
                return;
            };
            (atlas.image, atlas.frames[0].src_px, 3)
        };
        if let Some(image) = images.get(handle) {
            for (i, on) in self.sample.iter_mut().enumerate() {
                let uv = Vec2::new((i % 8) as f32 + 0.5, (i / 8) as f32 + 0.5) / 8.;
                let pos = src.min + src.size() * uv;
                let offset = (pos.y as usize * image.width as usize + pos.x as usize) * 4;
                *on = image.rgba.get(offset + channel).is_some_and(|v| *v > 127);
            }
        }
    }
    fn ui(&mut self, w: &mut World, ctx: &Context) {
        let images = w.resources.expect::<Assets<Image>>().len();
        let atlases = w.resources.expect::<Assets<Atlas>>().len();
        let demo = w.resources.expect_mut::<Demo>();
        let mut theme = Theme::dark();
        if self.name == "B" {
            theme.accent = Color32::from_rgb(255, 205, 134);
        }
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0., theme.background);
        let pad = 24_f32.min(screen.width() * 0.055);
        egui::Area::new(Id::new("scene_transition"))
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .sense(Sense::hover())
            .show(ctx, |ui| {
                theme.apply(ui);
                Frame::window(ui.style())
                    .corner_radius(20.)
                    .inner_margin(pad)
                    .show(ui, |ui| {
                        ui.set_width((screen.width() - 2. * pad - 32.).clamp(1., 496.));
                        ui.set_max_height(screen.height());
                        egui::ScrollArea::vertical()
                            .max_height((screen.height() - 2. * pad - 32.).max(1.))
                            .min_scrolled_height(1.)
                            .show(ui, |ui| {
                                self.body(ui, demo, theme, images, atlases);
                            });
                    });
            });
        if ctx.current_pass_index() == 0
            && demo.transition.status() != Status::Idle
            && ctx.input(|i| i.focused && i.key_pressed(egui::Key::Escape))
        {
            demo.action = Some(Action::Cancel);
        }
        if demo.action.is_some() || demo.transition.status() == Status::Loading {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Key::{Enter, Escape, Tab};

    fn tap(r: &mut HeadlessRunner, key: egui::Key) {
        let events = [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into();
        r.frame_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            1. / 60.,
        );
        r.frames(2);
    }
    fn status(r: &HeadlessRunner) -> Status {
        r.app()
            .world()
            .resources
            .expect::<Demo>()
            .transition
            .status()
    }
    fn finish(r: &mut HeadlessRunner) {
        while status(r) == Status::Loading {
            r.frame_ui(Default::default(), 0.2);
            std::thread::yield_now();
        }
        r.frames(2);
    }

    #[test]
    fn keyboard_cancels_restores_focus_retries_and_commits() {
        let mut r = trellia::run_headless(build(&trellia::RunConfig::default()).unwrap());
        r.frames(4);
        tap(&mut r, Enter);
        assert_eq!(status(&r), Status::Loading);
        tap(&mut r, Escape);
        assert_eq!(status(&r), Status::Idle);
        tap(&mut r, Tab);
        tap(&mut r, Enter);
        finish(&mut r);
        assert_eq!(status(&r), Status::Failed);
        tap(&mut r, Escape);
        tap(&mut r, Enter);
        finish(&mut r);
        assert_eq!(status(&r), Status::Failed);
        tap(&mut r, Enter);
        finish(&mut r);
        assert_eq!(status(&r), Status::Ready);
        tap(&mut r, Escape);
        assert_eq!(status(&r), Status::Idle);
        tap(&mut r, Tab);
        tap(&mut r, Enter);
        assert_eq!(status(&r), Status::Idle);
        for target in ["B", "A"] {
            tap(&mut r, Tab);
            tap(&mut r, Enter);
            finish(&mut r);
            assert_eq!(status(&r), Status::Ready);
            tap(&mut r, Enter);
            assert_eq!(status(&r), Status::Idle);
            assert_eq!(
                r.app().world().resources.expect::<SceneStack>().top_name(),
                Some(target)
            );
            if target == "B" {
                tap(&mut r, Tab);
                tap(&mut r, Tab);
            }
        }
    }

    #[test]
    fn pointer_actions_are_once_per_frame_across_relayout() {
        let mut app = build(&trellia::RunConfig::default()).unwrap();
        let mut panel = Panel::new("A");
        let ctx = Context::default();
        let mut frame = |panel: &mut Panel, click: Option<usize>| {
            let mut rects = ctx.interactive_rects_last_pass();
            rects.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
            let events = click.map_or_else(Vec::new, |i| {
                let pos = rects[i].center();
                [true, false]
                    .map(|pressed| egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .into()
            });
            let w = app.world_mut();
            w.resources.expect_mut::<Time>().real_dt = 0.2;
            drive(w);
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    panel.ui(w, ui.ctx());
                    if ui.ctx().current_pass_index() == 0 {
                        ui.ctx().request_discard("test re-layout");
                    }
                },
            )
            .textures_delta
            .clear();
            w.resources.expect::<Demo>().transition.status()
        };
        for _ in 0..4 {
            frame(&mut panel, None);
        }
        assert_eq!(ctx.interactive_rects_last_pass().len(), 3);
        frame(&mut panel, Some(2));
        frame(&mut panel, None);
        assert_eq!(panel.count, 1);
        frame(&mut panel, Some(1));
        assert_eq!(frame(&mut panel, None), Status::Loading);
        while frame(&mut panel, None) == Status::Loading {
            std::thread::yield_now();
        }
        assert_eq!(frame(&mut panel, None), Status::Failed);
        assert_eq!(ctx.interactive_rects_last_pass().len(), 3);
        assert_eq!(panel.count, 1);
        frame(&mut panel, Some(2));
        frame(&mut panel, None);
        assert_eq!(panel.count, 2);
        frame(&mut panel, Some(0));
        while frame(&mut panel, None) == Status::Loading {
            std::thread::yield_now();
        }
        assert_eq!(frame(&mut panel, None), Status::Ready);
        frame(&mut panel, Some(1));
        assert_eq!(frame(&mut panel, None), Status::Idle);
        assert_eq!(panel.count, 2);
    }
}
