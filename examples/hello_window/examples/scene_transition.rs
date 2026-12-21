//! 用中性测试面板观察准备、取消、失败与帧末替换后的实体清理（UC-04、30～32、51、53、60、62）。
#![forbid(unsafe_code)]

use hello_window::dialogue::FontSource;
use trellia::{
    egui::{self, Align2, Color32, Context, Frame, Id, RichText, Sense, Ui},
    egui_backend::{RepaintPolicy, TextureLimits},
    gfx::preload::Limits,
    prelude::*,
    transition::{SceneAssets, SceneTransition, Status},
    ui::{Theme, primary, secondary},
};

const SMALL: &str = "demo/placeholder_8x8.png";
const ATLAS: &str = "demo/walker.atlas.ron";
const WALK: &str = "demo/walker_walk.anim.ron";
const MUSIC: &str = "demo/loop.ogg";
const GROUP: SceneAssets<'static> = SceneAssets {
    images: &[SMALL],
    atlases: &[ATLAS],
    clips: &[(WALK, ATLAS)],
    audio: &[MUSIC],
};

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
    let mut app = build(&cfg)?;
    if std::env::args_os().any(|arg| arg == "--mute") {
        app.world_mut().resources.expect_mut::<Demo>().muted = true;
    }
    trellia::run_egui(app, cfg)?;
    Ok(())
}

fn build(cfg: &trellia::RunConfig) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin {
        root: cfg.asset_root.clone(),
    })
    .add_plugin(GfxPlugin::new(cfg.logical_size))
    .add_plugin(AudioPlugin);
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
        fault: Fault::None,
        muted: false,
        from_fault: false,
        delay: 0.,
        focus: true,
    })
    .insert_resource(RepaintPolicy::WhenFrozen)
    .add_plugin(ScenePlugin::new(Panel::new("A")))
    .add_system(Stage::PostUpdate, drive);
    app.world_mut().spawn((Global,));
    Ok(app)
}

// 演示计数用的组件。归属由 SceneOwner 指定，清理不依赖面板名。
struct Global;
struct PanelItem(&'static str);

fn entity_counts(w: &World) -> [usize; 3] {
    let mut counts = [0, 0, w.query::<&Global>().iter().count()];
    for item in w.query::<&PanelItem>().iter() {
        counts[usize::from(item.0 == "B")] += 1;
    }
    counts
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Limit,
    Missing,
    Binding,
}

enum Action {
    Start(&'static str, Fault),
    Cancel,
    Retry(&'static str),
    Confirm,
}

struct Demo {
    transition: SceneTransition,
    action: Option<Action>,
    fault: Fault,
    muted: bool,
    from_fault: bool,
    delay: f32,
    focus: bool,
}

fn prepare(t: &mut SceneTransition, target: &'static str, fault: Fault) {
    let mut group = GROUP;
    match fault {
        Fault::Missing => group.audio = &["demo/missing.ogg"],
        Fault::Binding => group.clips = &[(WALK, ATLAS), (WALK, "demo/other.atlas.ron")],
        Fault::None | Fault::Limit => {}
    }
    t.request_assets(group, move |ready| Panel {
        image: ready.image(SMALL),
        atlas: ready.atlas(ATLAS),
        clip: ready.clip(WALK),
        music: ready.audio(MUSIC),
        ..Panel::new(target)
    });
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
    // UI 只发出意图。请求和重试、确认前的复查都在此处各执行一次。
    match demo.action.take() {
        Some(Action::Start(target, fault)) => {
            demo.fault = fault;
            demo.from_fault = fault == Fault::Limit;
            prepare(t, target, fault);
            demo.delay = 0.;
        }
        Some(Action::Retry(target)) => {
            // 清单有误需提交修正后的清单；文件或边长问题重试原请求。
            if matches!(demo.fault, Fault::Missing | Fault::Binding) {
                prepare(t, target, Fault::None);
            } else {
                t.retry();
            }
            demo.fault = Fault::None;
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
            t.pump(
                w,
                if demo.fault == Fault::Limit {
                    Some(8)
                } else {
                    side
                },
            );
            demo.delay = 0.55;
        }
    }
    demo.focus |= before != t.status();
    w.resources.insert(demo);
}

struct Panel {
    name: &'static str,
    count: u32,
    image: Option<Handle<Image>>,
    atlas: Option<Handle<Atlas>>,
    clip: Option<Handle<AnimationClip>>,
    music: Option<Handle<AudioClip>>,
    actor: Option<Entity>,
    texture: Option<egui::TextureHandle>,
    uv: egui::Rect,
    sample: [bool; 64],
}
impl Panel {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            count: 0,
            image: None,
            atlas: None,
            clip: None,
            music: None,
            actor: None,
            texture: None,
            uv: egui::Rect::ZERO,
            sample: [false; 64],
        }
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        demo: &mut Demo,
        theme: Theme,
        registered: &str,
        counts: [usize; 3],
    ) {
        let next = if self.name == "A" { "B" } else { "A" };
        let title = RichText::new("场景切换").strong().color(theme.accent);
        if ui.available_width() < 370. {
            ui.label(title);
            ui.weak(registered);
        } else {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.weak(registered);
            });
        }
        let [a, b, global] = counts;
        ui.label(format!("实体    A  {a}     B  {b}     全局  {global}"));
        ui.add_space(4.);
        Frame::new()
            .fill(theme.control)
            .inner_margin(16.)
            .corner_radius(14.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    // A 显示棋盘红色通道，B 显示 Animator 选定的图集区域。
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(96.), Sense::hover());
                    if let Some(texture) = &self.texture {
                        let dst = egui::Rect::from_center_size(rect.center(), egui::vec2(64., 96.));
                        ui.painter()
                            .image(texture.id(), dst, self.uv, Color32::WHITE);
                    } else {
                        for (i, &on) in self.sample.iter().enumerate() {
                            let center = rect.min
                                + egui::vec2((i % 8) as f32 + 0.5, (i / 8) as f32 + 0.5) * 12.;
                            ui.painter().circle_filled(
                                center,
                                4.,
                                if on { theme.accent } else { theme.border },
                            );
                        }
                    }
                    ui.add_space(10.);
                    ui.vertical(|ui| {
                        ui.heading(format!("测试面板 {}", self.name));
                        ui.label(if self.name == "A" {
                            "图片采样  /  红色通道"
                        } else if demo.muted {
                            "行走动画  /  静音"
                        } else {
                            "行走动画  /  循环音乐"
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
                ui.weak("准备图片、图集、动画和音频。");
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
                    if demo.fault == Fault::Limit
                        && matches!(error,AssetError::Validation{path,..} if path.ends_with("walker.png"))
                    {
                        ui.label("walker.png 超出演练上限 8 px。");
                    } else if demo.fault == Fault::Missing
                        && matches!(error, AssetError::Io {path,..} if path.ends_with("missing.ogg"))
                    {
                        ui.label("missing.ogg 读取失败。改用 loop.ogg。");
                    } else if demo.fault == Fault::Binding {
                        ui.label("walker_walk.anim.ron 图集绑定冲突。");
                    } else {
                        ui.label(error.to_string());
                    }
                } else if status == Status::Ready {
                    ui.weak("检查通过。确认切换或留在本页。");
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
                    Action::Start(next, Fault::None),
                ),
                Status::Loading => (button(ui, "取消准备", false), Action::Cancel),
                Status::Ready => (button(ui, &format!("切换到 {next}"), true), Action::Confirm),
                Status::Failed => (
                    button(
                        ui,
                        if demo.fault == Fault::Limit {
                            "恢复并重试"
                        } else if demo.fault != Fault::None {
                            "修正并重试"
                        } else {
                            "重试"
                        },
                        true,
                    ),
                    Action::Retry(next),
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
                    demo.action.get_or_insert(Action::Start(next, Fault::Limit));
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
        if matches!(status, Status::Idle | Status::Loading) {
            ui.weak("故障演练     M  缺少音频      W  片段错绑");
            if active && ui.input(|i| i.modifiers.is_none()) {
                for (key, fault) in [
                    (egui::Key::M, Fault::Missing),
                    (egui::Key::W, Fault::Binding),
                ] {
                    if ui.input(|i| i.key_pressed(key)) {
                        demo.action.get_or_insert(Action::Start(next, fault));
                    }
                }
            }
        }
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
        self.name == "A"
    }
    fn on_enter(&mut self, w: &mut World) {
        let Some(owner) = SceneOwner::current(w) else {
            return;
        };
        // 面板标记延迟创建，B 的动画实体立即创建，退出时一起清理。
        owner.defer(&mut w.commands, (PanelItem(self.name),));
        let muted = w.resources.expect::<Demo>().muted;
        if self.name == "B" {
            if let (Some(atlas), Some(clip)) = (self.atlas, self.clip) {
                let mut sprite = Sprite::new(atlas);
                // 首帧绘制先于新场景的第一个固定步。
                if let Some(first) = w
                    .resources
                    .expect::<Assets<AnimationClip>>()
                    .get(clip)
                    .and_then(|c| c.frames.first())
                {
                    sprite.frame = first.atlas_frame;
                }
                self.actor = owner.spawn(w, (PanelItem(self.name), Animator::new(clip), sprite));
            }
            if !muted && let Some(music) = self.music {
                w.resources
                    .expect_mut::<AudioQueue>()
                    .play_music(music, true);
            }
        } else {
            if !muted && self.music.is_some() {
                w.resources.expect_mut::<AudioQueue>().stop_music();
            }
            let images = w.resources.expect::<Assets<Image>>();
            if let Some(image) = self
                .image
                .or_else(|| images.handle_by_path(SMALL))
                .and_then(|key| images.get(key))
            {
                for (i, on) in self.sample.iter_mut().enumerate() {
                    *on = image.rgba.get(i * 4).is_some_and(|v| *v > 127);
                }
            }
        }
    }
    fn ui(&mut self, w: &mut World, ctx: &Context) {
        let images = w.resources.expect::<Assets<Image>>();
        let atlases = w.resources.expect::<Assets<Atlas>>();
        if let Some(entity) = self.actor
            && let Some(sprite) = w.get::<Sprite>(entity)
            && let Some(atlas) = atlases.get(sprite.atlas)
            && let Some(frame) = atlas.frames.get(sprite.frame)
            && let Some(image) = images.get(atlas.image)
        {
            self.texture.get_or_insert_with(|| {
                ctx.load_texture(
                    ATLAS,
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width as usize, image.height as usize],
                        &image.rgba,
                    ),
                    egui::TextureOptions::NEAREST,
                )
            });
            let uv = |point: Vec2| {
                egui::pos2(point.x / image.width as f32, point.y / image.height as f32)
            };
            self.uv = egui::Rect::from_min_max(uv(frame.src_px.min), uv(frame.src_px.max));
        }
        let registered = format!(
            "已登记  图片 {}   图集 {}   动画 {}   音频 {}",
            images.len(),
            atlases.len(),
            w.resources.expect::<Assets<AnimationClip>>().len(),
            w.resources.expect::<Assets<AudioClip>>().len()
        );
        let counts = entity_counts(w);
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
                                self.body(ui, demo, theme, &registered, counts);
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
    fn group_failures_recover_then_play_once_per_entry() {
        let mut r = trellia::run_headless(build(&trellia::RunConfig::default()).unwrap());
        r.frames(4);
        let global = r
            .app()
            .world()
            .query::<(Entity, &Global)>()
            .iter()
            .next()
            .unwrap()
            .0;
        for target in ["B", "A"] {
            let original = r
                .app()
                .world()
                .query::<(Entity, &PanelItem)>()
                .iter()
                .next()
                .unwrap()
                .0;
            // 中途以另一清单取代原请求，旧结果不能使当前清单就绪。
            tap(&mut r, Enter);
            tap(&mut r, egui::Key::M);
            finish(&mut r);
            assert_eq!(status(&r), Status::Failed);
            assert!(
                r.app()
                    .world()
                    .resources
                    .expect::<Demo>()
                    .transition
                    .error()
                    .unwrap()
                    .to_string()
                    .contains("missing.ogg")
            );
            tap(&mut r, Enter);
            finish(&mut r);
            assert_eq!(status(&r), Status::Ready);
            tap(&mut r, Escape);
            assert!(r.app().world().contains(original));
            tap(&mut r, egui::Key::W);
            finish(&mut r);
            assert_eq!(status(&r), Status::Failed);
            assert!(
                r.app()
                    .world()
                    .resources
                    .expect::<Demo>()
                    .transition
                    .error()
                    .unwrap()
                    .to_string()
                    .contains("walker_walk.anim.ron")
            );
            tap(&mut r, Enter);
            finish(&mut r);
            assert_eq!(status(&r), Status::Ready);
            assert_eq!(
                r.app()
                    .world()
                    .resources
                    .expect::<Demo>()
                    .transition
                    .progress(),
                (4, 4)
            );
            assert!(r.take_audio_log().is_empty());
            assert!(r.app().world().contains(original));
            tap(&mut r, Enter);
            let w = r.app().world();
            assert_eq!(w.resources.expect::<SceneStack>().top_name(), Some(target));
            assert!(!w.contains(original));
            assert!(w.contains(global));
            assert_eq!(
                entity_counts(w),
                if target == "B" { [0, 2, 1] } else { [1, 0, 1] }
            );
            assert_eq!(w.resources.expect::<Assets<AnimationClip>>().len(), 1);
            assert_eq!(w.resources.expect::<Assets<AudioClip>>().len(), 1);
            if target == "B" {
                assert!(matches!(
                    r.take_audio_log().as_slice(),
                    [AudioRequest::PlayMusic { looped: true, .. }]
                ));
                r.frames(20);
                let w = r.app().world();
                let mut sprites = w.query::<&Sprite>();
                assert_eq!(sprites.iter().next().unwrap().frame, 1);
            } else {
                assert_eq!(w.query::<&Sprite>().iter().count(), 0);
                assert!(matches!(
                    r.take_audio_log().as_slice(),
                    [AudioRequest::StopMusic]
                ));
            }
        }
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
