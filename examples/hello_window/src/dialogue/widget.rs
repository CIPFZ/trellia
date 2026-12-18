//! 对话控件：布局、输入归属、绘制、历史与按需刷新（K1、K3，ADR-031 第 8～10 条）。
//!
//! 每遍都重建显示；交付、输入和阅读时间每个外帧只在首次就绪的那一遍消费一次。

use std::sync::Arc;
use std::time::Duration;

use trellia::egui::{
    self, Align2, Color32, CornerRadius, EventFilter, FontFamily, FontId, Galley, Id, Key, LayerId,
    Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2 as EVec2, WidgetInfo, WidgetType,
};
use trellia::prelude::{SimulationControl, Viewport, World};

use super::KeyboardPolicy;
use super::font::{BODY_FAMILY, BodyFont, definitions};
use super::layout::Layout;
use super::reader::{Delivery, Intent, Phase, Prefs, Reader};
use super::shaping::{self, Key as LayoutKey, LayoutCache, Style, line_job, truncated};
use super::story::Story;
#[cfg(feature = "story")]
use super::story_host::StoryMailbox;

pub(super) const PANEL_ID: &str = "trellia-dialogue-panel";
const HISTORY_CACHE_BYTES: usize = 256 * 1024;
const DIALOGUE_CACHE_BYTES: usize = 64 * 1024;

/// 控件与宿主之间的信箱。意图由控件写入，交付由宿主写入。
#[derive(Default, Debug)]
pub(crate) struct Mailbox {
    /// 待宿主处理的意图。
    pub intents: Vec<Intent>,
    /// 待控件应用的交付。
    pub deliveries: Vec<Delivery>,
    /// 读者请求重新开篇。
    pub restart: bool,
}

impl Mailbox {
    fn pending_for_host(&self) -> bool {
        !self.intents.is_empty() || self.restart
    }
}

/// 演示窗口可调的阅读设置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Settings {
    /// 对话框宽度占可见画面宽度的比例。
    pub width: f32,
    /// 正文字号（UI 点）。
    pub font_size: f32,
    /// 阅读偏好。
    pub prefs: Prefs,
    /// 设置面板初始是否展开。
    pub panel: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 0.9,
            font_size: 24.0,
            prefs: Prefs::default(),
            panel: true,
        }
    }
}

/// 交互目标。选项带所属选择点的代次，旧布局的目标不会作用于新选项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// 对话框正文：确认。
    Body,
    /// 选项。
    Choice {
        /// 选择点代次。
        visit: u64,
        /// 选项下标。
        index: usize,
    },
    /// 打开历史。
    HistoryOpen,
    /// 关闭历史。
    HistoryClose,
    /// 历史层其余区域：拦截但不做事。
    HistoryModal,
    #[cfg(feature = "story")]
    Story(story_ui::Tool),
    /// 重新开始。
    Restart,
}

/// 控件统计，供回放与性能核对。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct UiStats {
    /// 运行的 UI 遍数。
    pub passes: u32,
    /// 消费时间与输入的外帧数。
    pub frames: u32,
    /// 生效的指针激活次数。
    pub activations: u32,
    /// 被忽略的键盘自动重复。
    pub repeats: u32,
    /// 布局不稳定时忽略的按下。
    pub unstable_presses: u32,
    /// 取消的按下（离窗、失焦、目标或代次变化）。
    pub cancelled: u32,
    /// 立即刷新请求次数。
    pub repaint_now: u32,
    /// 期限刷新请求次数。
    pub repaint_after: u32,
    /// 最近一次期限。
    pub last_delay: Option<Duration>,
    /// 历史中实际排版的记录数（累计，每遍计）。
    pub history_laid: u32,
    /// 隐藏恢复后重设阅读基准的次数。
    pub interrupts: u32,
}

/// 帧末焦点保持：所有控件都处理完之后运行。
///
/// - 没有任何控件持有键盘焦点且策略要求时，把焦点交给面板。下一帧开头 `EguiInput`
///   的键盘分流因此能看到它，编辑框等交出焦点的那一帧之后不会有按键漏给游戏。
/// - 面板持有焦点时在这里锁定 Tab、方向键和 Esc，由面板自己处理。egui 在一遍之中
///   重建焦点控件（再次请求焦点、辅助功能请求等）会清空锁定，帧末设置不受绘制顺序影响。
#[derive(Default)]
struct KeepFocus {
    claim: bool,
}

impl egui::Plugin for KeepFocus {
    fn debug_name(&self) -> &'static str {
        "trellia-dialogue-focus"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let claim = std::mem::take(&mut self.claim);
        let panel = Id::new(PANEL_ID);
        ui.memory_mut(|m| {
            if claim && m.focused().is_none() {
                m.request_focus(panel);
            }
            m.set_focus_lock_filter(
                panel,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
}

/// 长历史的可变行高索引（K3“长历史”）。
#[derive(Default)]
struct HistoryView {
    heights: Vec<f32>,
    key: Option<(u32, u32, u32, u32)>,
    fix: Option<f32>,
    opened: bool,
}

/// 对话控件状态（World 资源）。
pub(crate) struct DialogueUi {
    /// 阅读状态。
    pub reader: Reader,
    /// 设置。
    pub settings: Settings,
    font: Option<BodyFont>,
    fonts_gen: u32,
    fonts_ready: bool,
    cache: LayoutCache,
    history_cache: LayoutCache,
    key: Option<LayoutKey>,
    targets: Vec<(Target, Rect, LayerId)>,
    sig: Option<(Rect, f32, Geometry, u32)>,
    #[cfg(feature = "story")]
    ctrl: story_ui::Controls,
    scroll: f32,
    max_scroll: f32,
    follow: Option<usize>,
    pressed: Option<(Target, u64)>,
    generation: u64,
    state_sig: (Phase, usize, u64, bool),
    consumed_frame: Option<u64>,
    want_focus: bool,
    keyboard: KeyboardPolicy,
    held: Vec<Key>,
    stale: Vec<Key>,
    trunc: Option<(Arc<Galley>, usize, Arc<Galley>)>,
    history: HistoryView,
    /// 统计。
    pub stats: UiStats,
}

impl DialogueUi {
    /// 以可选正文字体创建。
    pub(crate) fn new(
        font: Option<BodyFont>,
        settings: Settings,
        keyboard: KeyboardPolicy,
    ) -> Self {
        Self {
            reader: Reader::new(settings.prefs),
            settings,
            font,
            fonts_gen: 0,
            fonts_ready: false,
            cache: LayoutCache::new(DIALOGUE_CACHE_BYTES),
            history_cache: LayoutCache::new(HISTORY_CACHE_BYTES),
            key: None,
            targets: Vec::new(),
            sig: None,
            #[cfg(feature = "story")]
            ctrl: Default::default(),
            scroll: 0.,
            max_scroll: 0.,
            follow: None,
            pressed: None,
            generation: 0,
            state_sig: (Phase::Idle, 0, 0, false),
            consumed_frame: None,
            want_focus: true,
            keyboard,
            held: Vec::new(),
            stale: Vec::new(),
            trunc: None,
            history: HistoryView::default(),
            stats: UiStats::default(),
        }
    }

    /// 正文排版缓存统计。
    pub(crate) fn cache_stats(&self) -> shaping::CacheStats {
        self.cache.stats
    }

    /// 历史排版缓存统计。
    pub(crate) fn history_stats(&self) -> shaping::CacheStats {
        self.history_cache.stats
    }

    /// 上一遍记录的交互目标矩形。
    #[cfg(test)]
    pub(crate) fn target_rect(&self, target: Target) -> Option<Rect> {
        self.targets
            .iter()
            .rev()
            .find(|(t, _, _)| *t == target)
            .map(|(_, r, _)| *r)
    }

    fn blocked(&self) -> bool {
        #[cfg(feature = "story")]
        {
            self.ctrl.blocked
        }
        #[cfg(not(feature = "story"))]
        {
            false
        }
    }
    fn toolbar(&self) -> bool {
        #[cfg(feature = "story")]
        {
            self.ctrl.toolbar()
        }
        #[cfg(not(feature = "story"))]
        {
            false
        }
    }

    fn compact(&self, geo: &Geometry) -> bool {
        self.toolbar() && geo.visible.width() < 520.
    }

    fn dynamic(&self) -> bool {
        #[cfg(feature = "story")]
        {
            self.ctrl.live
        }
        #[cfg(not(feature = "story"))]
        {
            false
        }
    }
    fn clear_hits(&mut self) {
        self.pressed = None;
        self.targets.clear();
        self.generation += 1;
    }

    fn body_style(&self) -> Style {
        Style {
            family: FontFamily::Name(BODY_FAMILY.into()),
            size: self.settings.font_size,
            spacing: 1.45,
            color: Color32::from_gray(240),
        }
    }

    fn label_style() -> Style {
        Style {
            family: FontFamily::Name(BODY_FAMILY.into()),
            size: 18.0,
            spacing: 1.3,
            color: Color32::from_gray(235),
        }
    }

    // 阶段、页、等待点或历史变化后，旧的按下不再有效。
    fn bump_generation(&mut self) {
        let r = &self.reader;
        let sig = (
            r.phase(),
            r.page(),
            r.choice_visit()
                .or_else(|| r.line().map(|l| l.visit))
                .unwrap_or_default(),
            r.history_open(),
        );
        // 模态切换时本遍旧矩形一律失效，不能让同帧的新按下绑定到旧按钮。
        if self.dynamic() && sig.3 != self.state_sig.3 {
            self.clear_hits();
        }
        if sig != self.state_sig {
            self.state_sig = sig;
            self.generation += 1;
        }
    }
}

/// 布局矩形（UI 点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    /// 可见游戏画面（扣除黑边）。
    pub visible: Rect,
    /// 对话框。
    pub panel: Rect,
    /// 正文区。
    pub text: Rect,
    /// 内边距。
    pub pad: f32,
    /// 标签行高。
    pub label: f32,
}

/// 以视口的实际缩放和黑边偏移求可见画面（物理像素 ÷ 每点像素数），再锚定对话框（K1 布局规则）。
pub(crate) fn geometry(
    viewport: &Viewport,
    ppp: f32,
    width: f32,
    label: f32,
    pitch: f32,
) -> Geometry {
    let min = viewport.offset_px / ppp;
    let size = viewport.logical_size * viewport.scale / ppp;
    let visible = Rect::from_min_size(Pos2::new(min.x, min.y), EVec2::new(size.x, size.y));
    // 窄窗口先消减间距。
    let margin = (visible.width() * 0.025).clamp(4.0, 24.0);
    let pad = (visible.width() * 0.02).clamp(6.0, 20.0);
    let avail_w = (visible.width() - 2.0 * margin).max(1.0);
    let w = (avail_w * width.clamp(0.3, 1.0)).max(avail_w.min(240.0));
    let chrome = 2.0 * pad + label * 2.6;
    let h = (visible.height() * 0.34)
        .max(chrome + pitch)
        .min((visible.height() - 2.0 * margin).max(chrome + pitch));
    let panel = Rect::from_min_size(
        Pos2::new(visible.center().x - w / 2.0, visible.bottom() - margin - h),
        EVec2::new(w, h),
    );
    let text = Rect::from_min_max(
        Pos2::new(panel.left() + pad, panel.top() + pad + label * 1.2),
        Pos2::new(panel.right() - pad, panel.bottom() - pad - label * 1.4),
    );
    Geometry {
        visible,
        panel,
        text,
        pad,
        label,
    }
}

fn duration_of(seconds: f64) -> Duration {
    Duration::from_nanos((seconds.max(0.0) * 1e9).round() as u64)
}

/// 场景 UI 入口：每遍调用。对应 UC-11、UC-25、UC-40～42。
pub(crate) fn dialogue_ui(world: &mut World, ctx: &egui::Context) {
    let Some(mut ui) = world.resources.remove::<DialogueUi>() else {
        return;
    };
    let Some(mut mailbox) = world.resources.remove::<Mailbox>() else {
        world.resources.insert(ui);
        return;
    };
    run(&mut ui, &mut mailbox, world, ctx);
    world.resources.insert(mailbox);
    world.resources.insert(ui);
}

fn run(ui: &mut DialogueUi, mailbox: &mut Mailbox, world: &mut World, ctx: &egui::Context) {
    ui.stats.passes += 1;

    let body_family = FontFamily::Name(BODY_FAMILY.into());
    if !ui.fonts_ready || !ctx.fonts(|f| f.families().contains(&body_family)) {
        if !ui.fonts_ready {
            ctx.set_fonts(definitions(ui.font.as_ref()));
            ui.fonts_ready = true;
            ui.fonts_gen += 1;
        }
        // 字体在下一遍生效。
        ctx.request_discard("安装正文字体");
        ctx.request_repaint();
        ui.stats.repaint_now += 1;
        return;
    }
    let Some(viewport) = world.resources.get::<Viewport>().copied() else {
        return;
    };
    let ppp = ctx.pixels_per_point();
    let body = ui.body_style();
    let label = DialogueUi::label_style();
    let label_h = shaping::EguiMeasure::new(ctx, &label).line_height();
    let pitch = shaping::EguiMeasure::new(ctx, &body).pitch();
    let mut geo = geometry(&viewport, ppp, ui.settings.width, label_h, pitch);
    #[cfg(feature = "story")]
    if world
        .resources
        .get::<StoryMailbox>()
        .is_some_and(|m| m.local.is_some())
    {
        geo.visible.min.y += story_ui::local::STATUS;
    }
    // 窄窗为顶栏留出位置。先调整正文视口，再算分页与恢复锚点。
    if ui.compact(&geo) {
        let shift = (geo.visible.top() + 35. - geo.panel.top() - geo.pad).max(0.);
        geo.panel.min.y += shift;
        geo.text.min.y += shift;
        #[cfg(feature = "story")]
        if ui.ctrl.local.is_some() {
            // 顶部另有两行存档状态。缩小说话人字号，保留正文和页脚。
            geo.text.min.y = geo.panel.top() + geo.pad + 15.;
        }
    }
    #[cfg(feature = "story")]
    let profile = world
        .resources
        .get::<StoryMailbox>()
        .is_some_and(|m| m.profile.is_some());
    #[cfg(feature = "story")]
    if profile {
        story_ui::profile::reserve(&mut geo);
    }
    let sig = (ctx.content_rect(), ppp, geo, ui.fonts_gen);
    let stable = ui.sig == Some(sig);
    if !stable {
        ui.follow = None;
    }
    let fonts_gen = ui.fonts_gen;
    let (tw, th) = (geo.text.width(), geo.text.height());
    let key_of = |text: &str| LayoutKey::new(text, &body, tw, th, ppp, fonts_gen);
    let build = |text: &str| {
        #[cfg(feature = "story")]
        if profile {
            return super::layout::profile_layout(
                text,
                tw,
                th,
                &mut shaping::EguiMeasure::new(ctx, &body),
            );
        }
        shaping::build(ctx, &body, text, tw, th)
    };

    let strict = ui.dynamic();
    // 1. 本外帧首次就绪：处理隐藏中断、同步时钟、应用交付。
    let frame = ctx.cumulative_frame_nr();
    let first = !ui.blocked() && ui.consumed_frame != Some(frame);
    let now = duration_of(ctx.input(|i| i.time));
    if first {
        ui.consumed_frame = Some(frame);
        ui.stats.frames += 1;
        #[cfg(feature = "story")]
        if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
            if m.blocked() {
                return;
            }
            story_ui::receive(ui, m, now, &key_of, &build);
        }
        // 隐藏恢复先重设基准，再把时钟推进到本帧：新交付的对白从本帧起计时。
        if !strict
            && world
                .resources
                .get::<SimulationControl>()
                .is_some_and(SimulationControl::clock_reset_applied)
        {
            ui.reader.interrupt(now);
            ui.stats.interrupts += 1;
        }
        if !strict {
            ui.reader.sync(now);
        }
        for delivery in std::mem::take(&mut mailbox.deliveries) {
            let new_line = matches!(delivery, Delivery::Line(_));
            let cache = &mut ui.cache;
            let mut key = None;
            ui.reader.deliver(delivery, |text| {
                let k = key_of(text);
                key = Some(k);
                cache.for_text(k, text, strict, || build(text))
            });
            if key.is_some() {
                ui.key = key;
                ui.trunc = None;
            }
            if new_line || ui.reader.phase() == Phase::Choice {
                let panel = Id::new(PANEL_ID);
                ui.want_focus |= ctx.memory(|m| m.focused().is_none() || m.has_focus(panel));
            }
            ui.bump_generation();
        }
    }
    // 2. 宽度、字号、缩放或字体变化：以已显示的完整字素重新定位。
    if let Some(text) = ui.reader.text() {
        let key = key_of(&text);
        if ui.key != Some(key) {
            let layout = ui.cache.for_text(key, &text, strict, || build(&text));
            ui.reader.relayout(layout);
            ui.key = Some(key);
            ui.trunc = None;
            ui.bump_generation();
        }
    }
    #[cfg(feature = "story")]
    if profile && let Some(m) = world.resources.get_mut::<StoryMailbox>() {
        story_ui::profile::run(ui, m, ctx, &geo, first, stable, now);
        ui.sig = Some(sig);
        schedule(ui, mailbox, ctx);
        return;
    }
    // 3. 输入按处理前的状态解释，再推进时钟。
    if first {
        #[cfg(feature = "story")]
        let was_open = ui.ctrl.preferences;
        handle_input(ui, mailbox, ctx, stable, now);
        #[cfg(feature = "story")]
        if ui.ctrl.preferences || ui.ctrl.modal() || ui.ctrl.storage.is_some() {
            ui.reader.pause();
        } else if was_open {
            ui.reader.interrupt(now);
        }
        ui.reader.tick(now);
        #[cfg(feature = "story")]
        if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
            story_ui::submit(ui, m, now);
        }
        ui.bump_generation();
    }

    // 4. 绘制并记录本遍的交互目标。
    ui.targets.clear();
    draw_panel(ui, ctx, &geo, &body, &label);
    #[cfg(feature = "story")]
    let modal = ui.ctrl.modal();
    #[cfg(not(feature = "story"))]
    let modal = false;
    let show_choices = !modal
        && ui.reader.choice_visit().is_some()
        && matches!(ui.reader.phase(), Phase::Choice | Phase::Pending)
        && !ui.reader.history_open();
    draw_choices(ui, ctx, &geo, &label, ppp, show_choices);
    #[cfg(feature = "story")]
    let display = ui.ctrl.display.clone();
    let mut entries = Vec::new();
    if ui.reader.history_open() {
        if let Some(s) = world.resources.get::<Story>() {
            entries.extend(
                s.history()
                    .iter()
                    .map(|e| (e.speaker.unwrap_or("·"), e.text.as_str())),
            );
        }
        #[cfg(feature = "story")]
        if let Some(d) = &display {
            entries = story_ui::entries(d, ui.ctrl.review);
        }
    }
    #[cfg(feature = "story")]
    if !modal && let Some(m) = world.resources.get::<StoryMailbox>() {
        story_ui::tools(ui, ctx, &geo, &label, m);
    }
    draw_history(ui, ctx, &geo, &body, &label, &entries, ppp);
    draw_settings(ui, ctx, first, &geo);
    #[cfg(feature = "story")]
    if ui.ctrl.local.is_some() {
        story_ui::local::draw(ui, ctx, &geo, &label);
    }
    #[cfg(feature = "story")]
    if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
        m.history = ui.reader.history_open();
    }
    ui.sig = Some(sig);
    schedule(ui, mailbox, ctx);
}

fn schedule(ui: &mut DialogueUi, mailbox: &mut Mailbox, ctx: &egui::Context) {
    if ui.blocked() {
        ui.targets.clear();
        return;
    }

    // 5. 交出意图，并为仍需推进的工作申请最早期限。只追加请求，不取消其他所有者的请求。
    mailbox.intents.extend(ui.reader.take_intents());
    if mailbox.pending_for_host() {
        ctx.request_repaint();
        ui.stats.repaint_now += 1;
    } else if let Some(deadline) = ui.reader.next_deadline() {
        let delay = deadline.saturating_sub(ui.reader.clock().elapsed());
        ctx.request_repaint_after(delay);
        ui.stats.repaint_after += 1;
        ui.stats.last_delay = Some(delay);
    }
}

fn hit(ui: &DialogueUi, ctx: &egui::Context, pos: Pos2) -> Option<Target> {
    // 以上一遍的层次和矩形判断：其他窗口盖住时不归对话框。后登记者在上层。
    let layer = ctx.layer_id_at(pos)?;
    ui.targets
        .iter()
        .rev()
        .find(|(_, r, l)| *l == layer && r.contains(pos))
        .map(|(t, _, _)| *t)
}

fn handle_input(
    ui: &mut DialogueUi,
    mailbox: &mut Mailbox,
    ctx: &egui::Context,
    stable: bool,
    now: Duration,
) {
    // 与 EguiInput 的分流依据一致：上一帧结束时面板持有键盘焦点，按键才归对话框。
    let keyboard = ctx.memory(|m| m.had_focus_last_frame(Id::new(PANEL_ID)));
    // 尺寸或缩放变化后，按在旧布局上的指针不再对应任何目标。
    if !stable && ui.pressed.take().is_some() {
        ui.stats.cancelled += 1;
    }
    #[cfg(feature = "story")]
    let events = if ui.dynamic() {
        std::mem::take(&mut ui.ctrl.events)
    } else {
        ctx.input(|i| i.events.clone())
    };
    #[cfg(not(feature = "story"))]
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        // egui 在失焦时清空按键状态并据此改写 repeat，恢复后仍按住的键会被当作新按下。
        // 失焦前按住、尚未看到松开的键，其后的按下都视为延续。
        match &event {
            egui::Event::Key {
                key, pressed: true, ..
            } if ui.stale.contains(key) => {
                ui.stats.repeats += 1;
                continue;
            }
            egui::Event::Key {
                key, pressed: true, ..
            } if !ui.held.contains(key) => ui.held.push(*key),
            egui::Event::Key {
                key,
                pressed: false,
                ..
            } => {
                ui.held.retain(|k| k != key);
                ui.stale.retain(|k| k != key);
            }
            egui::Event::WindowFocused(false) => {
                for key in std::mem::take(&mut ui.held) {
                    if !ui.stale.contains(&key) {
                        ui.stale.push(key);
                    }
                }
            }
            _ => {}
        }
        #[cfg(feature = "story")]
        if ui.dynamic() && story_ui::consume(ui, &event, keyboard) {
            continue;
        }
        match event {
            egui::Event::Key {
                repeat: true,
                pressed: true,
                ..
            } => ui.stats.repeats += 1,
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if keyboard => match key {
                Key::Enter | Key::Space if !ui.reader.history_open() => ui.reader.confirm(),
                Key::Tab => ui.reader.move_focus(!modifiers.shift),
                Key::ArrowDown | Key::ArrowRight => ui.reader.move_focus(true),
                Key::ArrowUp | Key::ArrowLeft => ui.reader.move_focus(false),
                Key::Escape | Key::H if ui.reader.history_open() => ui.reader.close_history(now),
                Key::H => ui.reader.open_history(),
                _ => {}
            },
            egui::Event::MouseWheel { delta, .. }
                if ui.max_scroll > 0.
                    && ui.reader.phase() == Phase::Choice
                    && !ui.reader.history_open()
                    && ctx.input(|i| {
                        i.pointer.hover_pos().is_some_and(|p| {
                            ui.targets.iter().any(|(t, r, _)| {
                                matches!(t, Target::Choice { .. }) && r.contains(p)
                            })
                        })
                    }) =>
            {
                ui.scroll = (ui.scroll - delta.y).clamp(0., ui.max_scroll);
                ui.clear_hits();
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => {
                if ui.pressed.take().is_some() {
                    ui.stats.cancelled += 1;
                }
                if stable {
                    ui.pressed = hit(ui, ctx, pos).map(|t| (t, ui.generation));
                } else {
                    // 首帧或尺寸、缩放刚变化：旧矩形不可信。
                    ui.stats.unstable_presses += 1;
                }
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => {
                let Some((target, generation)) = ui.pressed.take() else {
                    continue;
                };
                if generation != ui.generation || hit(ui, ctx, pos) != Some(target) {
                    ui.stats.cancelled += 1;
                    continue;
                }
                ui.stats.activations += 1;
                activate(ui, mailbox, target, now);
                ui.want_focus = true;
            }
            egui::Event::PointerGone | egui::Event::WindowFocused(false)
                if ui.pressed.take().is_some() =>
            {
                ui.stats.cancelled += 1;
            }
            _ => {}
        }
        ui.bump_generation();
    }
}

fn activate(ui: &mut DialogueUi, mailbox: &mut Mailbox, target: Target, now: Duration) {
    // 存取已排队时不能再打开其他模态层，避免它们截走忙态的取消操作。
    #[cfg(feature = "story")]
    if ui.ctrl.storage.is_some()
        && matches!(
            target,
            Target::HistoryOpen | Target::Story(story_ui::Tool::Review | story_ui::Tool::Settings)
        )
    {
        return;
    }
    #[cfg(feature = "story")]
    if ui.dynamic()
        && ui.reader.phase() == Phase::Pending
        && !matches!(target, Target::Story(story_ui::Tool::Skip))
    {
        return;
    }
    match target {
        #[cfg(feature = "story")]
        Target::Story(tool) => story_ui::activate(ui, tool),
        // 等待选择时点对话框正文不代选焦点项，只有点选项或键盘确认才选择。
        Target::Body if ui.reader.phase() == Phase::Choice => ui.reader.counts.ignored += 1,
        Target::Body => ui.reader.confirm(),
        Target::Choice { visit, index } => {
            if ui.reader.choice_visit() == Some(visit) {
                ui.reader.select(index);
            }
        }
        Target::HistoryOpen => {
            #[cfg(feature = "story")]
            {
                ui.ctrl.review = false;
            }
            ui.reader.open_history();
        }
        Target::HistoryClose => ui.reader.close_history(now),
        Target::HistoryModal => {}
        Target::Restart => {
            if ui.reader.phase() == Phase::Ended {
                #[cfg(feature = "story")]
                if ui.dynamic() {
                    story_ui::activate(ui, story_ui::Tool::Restart);
                    return;
                }
                mailbox.restart = true;
            }
        }
    }
}

fn paint_line(
    ui: &mut DialogueUi,
    painter: &egui::Painter,
    pos: Pos2,
    galley: Arc<Galley>,
    glyphs: usize,
    whole: bool,
) {
    if whole {
        painter.galley(pos, galley, Color32::WHITE);
        return;
    }
    if glyphs == 0 {
        return;
    }
    // 同一整行 Galley 与同一字形数复用截断结果；图集重建后 Galley 变化，自动重做。
    let reuse = ui
        .trunc
        .as_ref()
        .filter(|(full, n, _)| Arc::ptr_eq(full, &galley) && *n == glyphs)
        .map(|(_, _, cut)| cut.clone());
    let cut = reuse.unwrap_or_else(|| {
        let cut = truncated(&galley, glyphs);
        ui.trunc = Some((galley, glyphs, cut.clone()));
        cut
    });
    painter.galley(pos, cut, Color32::WHITE);
}

/// 在固定位置显示一个常驻 Area。每帧都显示（可为空），新内容出现时不经历 egui 的隐形定尺寸遍。
fn area<R>(
    ctx: &egui::Context,
    name: &str,
    interactive: bool,
    order: Order,
    rect: Rect,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (LayerId, R) {
    let out = egui::Area::new(Id::new(name))
        .fade_in(!matches!(
            name,
            "trellia-profile"
                | "trellia-compact-settings"
                | "trellia-local-menu"
                | "trellia-local-status"
        ))
        .enabled(interactive)
        .interactable(interactive)
        .order(order)
        .fixed_pos(rect.min)
        .constrain(false)
        .movable(false)
        .show(ctx, |a| {
            a.set_clip_rect(ctx.content_rect());
            let r = add(a);
            a.allocate_rect(rect, Sense::hover());
            r
        });
    (out.response.layer_id, out.inner)
}

fn button_rect(
    painter: &egui::Painter,
    text: &str,
    font: &FontId,
    min: Pos2,
) -> (Rect, Arc<Galley>) {
    let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::from_gray(235));
    let rect = Rect::from_min_size(min, galley.size() + EVec2::new(16.0, 8.0));
    (rect, galley)
}

fn paint_button(painter: &egui::Painter, rect: Rect, galley: Arc<Galley>, fill: Color32) {
    painter.rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, Color32::from_gray(150)),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + EVec2::new(8.0, 4.0), galley, Color32::WHITE);
}

fn draw_panel(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    geo: &Geometry,
    body: &Style,
    label: &Style,
) {
    let panel_id = Id::new(PANEL_ID);
    let label_font = FontId::new(label.size, label.family.clone());
    let (layer, targets) = area(
        ctx,
        "trellia-dialogue-panel-area",
        !ui.blocked(),
        Order::Middle,
        geo.panel,
        |a| {
            let painter = a.painter().clone();
            let resp = a.interact(geo.panel, panel_id, Sense::click());
            let spoken = ui.reader.text().unwrap_or_default();
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &spoken));
            // 键盘归属由宿主策略决定；其他控件（设置、编辑框）持有焦点时都不抢。
            let nobody = a.memory(|m| m.focused().is_none());
            let history = ui.reader.history_open();
            #[cfg(feature = "story")]
            let history = history || ui.ctrl.modal();
            let keep = !ui.blocked()
                && match ui.keyboard {
                    KeyboardPolicy::Exclusive => true,
                    KeyboardPolicy::Shared => history,
                };
            a.ctx().plugin_or_default::<KeepFocus>().lock().claim = keep;
            let claim = !ui.blocked()
                && match ui.keyboard {
                    // 首帧、点了背景之后收回键盘：阅读期间回车、空格总归对话框。
                    KeyboardPolicy::Exclusive => ui.want_focus || nobody,
                    // 非阻塞对白只在模态历史期间临时持有，返回后交还给游戏。
                    KeyboardPolicy::Shared => history && (ui.want_focus || nobody),
                };
            ui.want_focus = false;
            if claim {
                resp.request_focus();
            } else if ui.keyboard == KeyboardPolicy::Shared && !history && resp.has_focus() {
                resp.surrender_focus();
            }
            let focused = resp.has_focus();
            let ring = focused && ui.reader.phase() != Phase::Choice;
            painter.rect(
                geo.panel,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(18, 24, 38, 232),
                Stroke::new(
                    if ring { 3.0 } else { 1.0 },
                    if ring {
                        Color32::from_rgb(255, 210, 120)
                    } else {
                        Color32::from_gray(90)
                    },
                ),
                StrokeKind::Inside,
            );
            // 选项占满窄窗的阅读区时，正文仍可通过回看单独阅读。
            let separate = ui.compact(geo) && ui.reader.phase() == Phase::Choice;
            if !separate {
                let speaker = ui.reader.speaker();
                let speaker_font = label_font.clone();
                #[cfg(feature = "story")]
                let speaker_font = if ui.ctrl.local.is_some() && ui.compact(geo) {
                    FontId::new(12., label.family.clone())
                } else {
                    speaker_font
                };
                painter.text(
                    Pos2::new(geo.panel.left() + geo.pad, geo.panel.top() + geo.pad),
                    Align2::LEFT_TOP,
                    speaker,
                    speaker_font,
                    Color32::from_rgb(255, 210, 120),
                );
                // 正文：整段成排后按可见范围绘制，逐字只改变截断位置。
                let layout: Arc<Layout> = ui.reader.layout().clone();
                if let Some(text) = ui.reader.text() {
                    let mut y = geo.text.top();
                    for (idx, glyphs, whole) in
                        layout.visible_lines(ui.reader.page(), ui.reader.shown())
                    {
                        let l = &layout.lines[idx];
                        let galley =
                            a.fonts_mut(|f| f.layout_job(line_job(&text[l.range.clone()], body)));
                        paint_line(
                            ui,
                            &painter,
                            Pos2::new(geo.text.left(), y),
                            galley,
                            glyphs,
                            whole,
                        );
                        y += l.pitch;
                    }
                }
            }
            let footer = geo.panel.bottom() - geo.pad;
            let pages = ui.reader.layout().pages.len().max(1);
            let hint = match ui.reader.phase() {
                #[cfg(feature = "story")]
                Phase::Full if ui.ctrl.profile.s5() && ui.reader.page() + 1 == pages => "",
                Phase::Full if ui.reader.page() + 1 < pages => "▼ 下一页",
                Phase::Full => "▼ 继续",
                Phase::Choice => "请选择",
                Phase::Pending => "…",
                _ => "",
            };
            painter.text(
                Pos2::new(geo.panel.right() - geo.pad, footer),
                Align2::RIGHT_BOTTOM,
                format!("{}/{pages}  {hint}", ui.reader.page() + 1),
                label_font.clone(),
                Color32::from_gray(200),
            );
            #[cfg(feature = "story")]
            if ui.ctrl.profile.confirming(ui) {
                return Vec::new();
            }
            let top = footer - geo.label - 8.0;
            let at = Pos2::new(geo.panel.left() + geo.pad, top);
            let (hrect, hgalley) = button_rect(&painter, "历史", &label_font, at);
            paint_button(&painter, hrect, hgalley, Color32::from_gray(50));
            a.interact(
                hrect,
                Id::new("trellia-dialogue-history-open"),
                Sense::CLICK,
            )
            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "历史"));
            let mut targets = vec![(Target::Body, geo.panel), (Target::HistoryOpen, hrect)];
            if let Some(ending) = ui.reader.ending() {
                let text = if ui.toolbar() {
                    "结局 · 重新开始".to_owned()
                } else {
                    format!("结局 {ending} · 重新开始")
                };
                let at = Pos2::new(hrect.right() + 12.0, top);
                let (rrect, rgalley) = button_rect(&painter, &text, &label_font, at);
                paint_button(&painter, rrect, rgalley, Color32::from_rgb(70, 60, 30));
                a.interact(rrect, Id::new("trellia-dialogue-restart"), Sense::CLICK)
                    .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "重新开始"));
                targets.push((Target::Restart, rrect));
            }
            targets
        },
    );
    ui.targets
        .extend(targets.into_iter().map(|(t, r)| (t, r, layer)));
}

fn draw_choices(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    geo: &Geometry,
    label: &Style,
    ppp: f32,
    show: bool,
) {
    let compact = ui.compact(geo);
    // 本地存档常驻栏下，在 320×180 同时留出两项完整点击区域。
    #[cfg(feature = "story")]
    let dense = compact && ui.ctrl.local.is_some();
    #[cfg(not(feature = "story"))]
    let dense = false;
    let style = Style {
        size: if dense {
            14.
        } else if compact {
            16.
        } else {
            label.size * 1.1
        },
        ..label.clone()
    };
    let width = geo.panel.width().min(560.0);
    // 试读选项宽至少 240 点，为前缀与两侧留白合计至多 40 点。
    let pad = if ui.toolbar() {
        geo.pad.min(14.)
    } else {
        geo.pad
    };
    let inner = (width - 2.0 * pad - 12.0).max(20.0);
    // 长选项换行变高，不用省略号。
    let mut boxes = Vec::new();
    let strict = ui.dynamic();
    if show {
        for option in ui.reader.options() {
            let key = LayoutKey::new(option.1, &style, inner, f32::INFINITY, ppp, ui.fonts_gen);
            let layout = ui.cache.for_text(key, option.1, strict, || {
                shaping::build(ctx, &style, option.1, inner, f32::INFINITY)
            });
            let h = if dense && layout.lines.len() == 1 {
                22.
            } else {
                layout.lines.iter().map(|l| l.pitch).sum::<f32>() + geo.pad
            };
            boxes.push((option, layout, h));
        }
    }
    let gap = if dense { 2. } else { (geo.pad * 0.6).max(4.0) };
    let total: f32 =
        boxes.iter().map(|b| b.2).sum::<f32>() + gap * boxes.len().saturating_sub(1) as f32;
    let start = geo.visible.top()
        + if compact {
            35.
        } else if strict {
            geo.label * 2. + 18.
        } else {
            0.
        };
    let mut room = (geo.panel.top() - start - 2.0 * gap).max(0.0);
    // 小窗口里把选项层扩展到页脚上方，保留工具栏、历史与全文回看。
    // 单个选项过高或选项太多时，仍由同一个可滚动视口显示。
    if strict && room < geo.label * 1.5 + geo.pad {
        let footer = geo.panel.bottom() - geo.pad - geo.label - 8.;
        room = (footer - start - 2. * gap).max(room);
    }
    let top = start + gap + ((room - total) / 2.0).max(0.0);
    let left = geo.visible.center().x - width / 2.0;
    ui.max_scroll = (total - room).max(0.);
    let focus = ui.reader.focus();
    if ui.follow != Some(focus) && focus < boxes.len() {
        let y = boxes[..focus].iter().map(|b| b.2 + gap).sum::<f32>();
        if y < ui.scroll || y + boxes[focus].2 > ui.scroll + room {
            ui.scroll = y.min((y + boxes[focus].2 - room).max(0.));
        }
        ui.follow = Some(focus);
    }
    // 打开历史或回看只隐藏选项，不丢掉进入模态层前的滚动位置。
    if show {
        ui.scroll = ui.scroll.clamp(0., ui.max_scroll);
    }
    let size = if boxes.is_empty() {
        EVec2::ZERO
    } else {
        EVec2::new(width, total.min(room))
    };
    let bounds = Rect::from_min_size(Pos2::new(left, top), size);
    let pending = ui.reader.phase() == Phase::Pending;
    let visit = ui.reader.choice_visit().unwrap_or_default();
    let (layer, targets) = area(
        ctx,
        "trellia-dialogue-choices",
        !ui.blocked(),
        Order::Foreground,
        bounds,
        |a| {
            let painter = a.painter().clone();
            let mut targets = Vec::new();
            let painter = painter.with_clip_rect(bounds);
            let mut y = top - ui.scroll;
            for (i, (option, layout, h)) in boxes.iter().enumerate() {
                let rect = Rect::from_min_size(Pos2::new(left, y), EVec2::new(width, *h));
                y += h + gap;
                let active = rect.intersect(bounds);
                if !active.is_positive() {
                    continue;
                }
                let focused = focus == i;
                painter.rect(
                    rect,
                    CornerRadius::same(8),
                    if focused {
                        Color32::from_rgb(60, 70, 110)
                    } else {
                        Color32::from_rgba_unmultiplied(30, 36, 56, 235)
                    },
                    Stroke::new(
                        if focused { 3.0 } else { 1.0 },
                        if focused {
                            Color32::from_rgb(255, 210, 120)
                        } else {
                            Color32::from_gray(110)
                        },
                    ),
                    StrokeKind::Inside,
                );
                // 字形墨迹在框内垂直居中：行盒含字体的下沉与行距，按行盒居中会整体偏上。
                let galleys: Vec<_> = layout
                    .lines
                    .iter()
                    .map(|l| {
                        let piece = &option.1[l.range.clone()];
                        let g = a.fonts_mut(|f| f.layout_job(line_job(piece, &style)));
                        (g, l.pitch)
                    })
                    .collect();
                let ink = |g: &Galley| {
                    let b = g.mesh_bounds;
                    if b.is_finite() {
                        (b.min.y, b.max.y)
                    } else {
                        (0.0, g.size().y)
                    }
                };
                let above: f32 = galleys.iter().rev().skip(1).map(|g| g.1).sum();
                let top = galleys.first().map_or(0.0, |g| ink(&g.0).0);
                let bottom = above + galleys.last().map_or(0.0, |g| ink(&g.0).1);
                let mut ly = ((rect.center().y - (top + bottom) / 2.0) * ppp).round() / ppp;
                // 焦点不只靠颜色：另有前缀记号，与首行墨迹垂直居中。
                if focused && let Some((first, _)) = galleys.first() {
                    let (t, b) = ink(first);
                    painter.text(
                        Pos2::new(rect.left() + 4.0, ly + (t + b) / 2.0),
                        Align2::LEFT_CENTER,
                        "▶",
                        FontId::new(style.size * 0.7, style.family.clone()),
                        Color32::from_rgb(255, 210, 120),
                    );
                }
                for (g, pitch) in galleys {
                    painter.galley(Pos2::new(rect.left() + pad + 12.0, ly), g, Color32::WHITE);
                    ly += pitch;
                }
                let id = Id::new(("trellia-dialogue-choice", visit, option.0));
                a.interact(active, id, Sense::CLICK)
                    .widget_info(|| WidgetInfo::labeled(WidgetType::Button, !pending, option.1));
                targets.push((Target::Choice { visit, index: i }, active));
            }
            targets
        },
    );
    ui.targets
        .extend(targets.into_iter().map(|(t, r)| (t, r, layer)));
}

fn draw_history(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    geo: &Geometry,
    body: &Style,
    label: &Style,
    entries: &[(&str, &str)],
    ppp: f32,
) {
    let enabled = !ui.blocked();
    if !ui.reader.history_open() {
        if ui.history.opened {
            ui.history = HistoryView::default();
        }
        let empty = Rect::from_min_size(geo.visible.min, EVec2::ZERO);
        let _ = area(
            ctx,
            "trellia-dialogue-history",
            enabled,
            Order::Foreground,
            empty,
            |_| (),
        );
        return;
    }
    let rect = geo.visible.shrink(geo.pad);
    let compact = ui.compact(geo);
    let label_font = FontId::new(if compact { 14. } else { label.size }, label.family.clone());
    let fonts_gen = ui.fonts_gen;
    let strict = ui.dynamic();
    #[cfg(feature = "story")]
    let ctrl = &ui.ctrl;
    let history = &mut ui.history;
    let cache = &mut ui.history_cache;
    let stats = &mut ui.stats;
    let (layer, targets) = area(
        ctx,
        "trellia-dialogue-history",
        enabled,
        Order::Foreground,
        rect,
        |a| {
            let painter = a.painter().clone();
            painter.rect(
                rect,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(8, 10, 18, 245),
                Stroke::new(1.0, Color32::from_gray(120)),
                StrokeKind::Inside,
            );
            // 整个历史层拦截指针。
            a.interact(
                rect,
                Id::new("trellia-dialogue-history-modal"),
                Sense::CLICK,
            );
            let close =
                painter.layout_no_wrap("返回 (Esc)".into(), label_font.clone(), Color32::WHITE);
            let crect = Rect::from_min_size(
                Pos2::new(
                    rect.right() - close.size().x - 16.0 - geo.pad,
                    rect.top() + geo.pad,
                ),
                close.size() + EVec2::new(16.0, 8.0),
            );
            paint_button(&painter, crect, close, Color32::from_gray(60));
            a.interact(
                crect,
                Id::new("trellia-dialogue-history-close"),
                Sense::CLICK,
            )
            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "返回"));
            let title = format!("历史（{} 条）", entries.len());
            #[cfg(feature = "story")]
            let title = ctrl.review_title().unwrap_or(title);
            painter.text(
                Pos2::new(rect.left() + geo.pad, rect.top() + geo.pad),
                Align2::LEFT_TOP,
                title,
                label_font.clone(),
                Color32::from_rgb(255, 210, 120),
            );
            let list = Rect::from_min_max(
                Pos2::new(rect.left() + geo.pad, crect.bottom() + geo.pad),
                Pos2::new(rect.right() - geo.pad, rect.bottom() - geo.pad),
            );
            let actions = vec![(Target::HistoryModal, rect), (Target::HistoryClose, crect)];
            #[cfg(feature = "story")]
            let (list, actions) = story_ui::back_buttons(ctrl, a, list, actions, &label_font);
            #[cfg(feature = "story")]
            let list = if ctrl.toolbar() {
                let mut rect = list;
                rect.min.y = (rect.min.y * ppp).ceil() / ppp;
                rect.min.x = (rect.min.x * ppp).ceil() / ppp;
                rect
            } else {
                list
            };
            let width = (list.width() - 16.0).max(40.0);
            let name_h = label_font.size * 1.3;
            let gap = geo.pad * 0.6;
            let key = (
                width.to_bits(),
                body.size.to_bits(),
                fonts_gen,
                ppp.to_bits(),
            );
            if history.key != Some(key) {
                history.key = Some(key);
                history.heights.clear();
            }
            let estimate = |e: &(&str, &str)| {
                let n = super::segment::grapheme_ends(e.1).len() as f32;
                name_h + (n * body.size / width).ceil().max(1.0) * body.size * body.spacing + gap
            };
            let known = history.heights.len().min(entries.len());
            history.heights.truncate(known);
            history
                .heights
                .extend(entries[known..].iter().map(estimate));
            let total: f32 = history.heights.iter().sum();
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("trellia-dialogue-history-scroll")
                .auto_shrink(false)
                .stick_to_bottom(true)
                .max_height(list.height());
            if !history.opened {
                history.opened = true;
                scroll = scroll.vertical_scroll_offset(total);
            } else if let Some(fix) = history.fix.take() {
                scroll = scroll.vertical_scroll_offset(fix);
            }
            let mut list_ui = a.new_child(egui::UiBuilder::new().max_rect(list));
            #[cfg(feature = "story")]
            if ctrl.toolbar() {
                scroll = scroll.min_scrolled_height(1.);
                list_ui.set_clip_rect(list.intersect(a.clip_rect()));
            }
            let out = scroll.show_viewport(&mut list_ui, |s, viewport| {
                s.set_height(total);
                let origin = s.max_rect().min;
                let margin = viewport.height() * 0.5;
                let p = s.painter().clone();
                let (mut top, mut shift, mut laid) = (0.0, 0.0, 0u32);
                for (i, e) in entries.iter().enumerate() {
                    let h = history.heights[i];
                    if top + h < viewport.min.y - margin {
                        top += h;
                        continue;
                    }
                    if top > viewport.max.y + margin {
                        break;
                    }
                    // 只排视口及相邻预留区；远处保持估算高度。
                    let k = LayoutKey::new(e.1, body, width, f32::INFINITY, ppp, fonts_gen);
                    let layout = cache.for_text(k, e.1, strict, || {
                        shaping::build(s.ctx(), body, e.1, width, f32::INFINITY)
                    });
                    laid += 1;
                    let real = name_h + layout.lines.iter().map(|l| l.pitch).sum::<f32>() + gap;
                    // 窄窗移除末行多余的行距，保留字面高度，方便同时看见说话人和正文。
                    let real = if compact {
                        real - layout
                            .lines
                            .last()
                            .map_or(0., |l| (l.pitch - body.size * 1.5).max(0.))
                    } else {
                        real
                    };
                    if (real - h).abs() > 0.5 {
                        if top + h <= viewport.min.y {
                            shift += real - h;
                        }
                        history.heights[i] = real;
                    }
                    let base = origin + EVec2::new(0.0, top);
                    p.text(
                        base,
                        Align2::LEFT_TOP,
                        e.0,
                        label_font.clone(),
                        Color32::from_rgb(200, 180, 120),
                    );
                    let mut y = base.y + name_h;
                    for l in &layout.lines {
                        let piece = &e.1[l.range.clone()];
                        let g = s.ctx().fonts_mut(|f| f.layout_job(line_job(piece, body)));
                        p.galley(Pos2::new(base.x, y), g, Color32::WHITE);
                        y += l.pitch;
                    }
                    top += real;
                }
                (shift, laid)
            });
            let (shift, laid) = out.inner;
            stats.history_laid += laid;
            // 视口上方的估算高度被实测替换时，保持首个可见记录不跳动。
            if f32::abs(shift) > 0.5 {
                history.fix = Some(out.state.offset.y + shift);
            }
            actions
        },
    );
    // 历史是模态层：其下的对话框与选项目标暂不可用。
    ui.targets.clear();
    ui.targets
        .extend(targets.into_iter().map(|(t, r)| (t, r, layer)));
}

fn draw_settings(ui: &mut DialogueUi, ctx: &egui::Context, first: bool, _geo: &Geometry) {
    let mut s = ui.settings;
    let mut toggle_history = false;
    let mut controls = |w: &mut egui::Ui| {
        w.add(egui::Slider::new(&mut s.width, 0.4..=1.0).text("对话框宽度"));
        w.add(
            egui::Slider::new(&mut s.font_size, 14.0..=40.0)
                .step_by(1.0)
                .text("字号"),
        );
        w.add(egui::Slider::new(&mut s.prefs.cps, 5..=80).text("字/秒"));
        w.checkbox(&mut s.prefs.instant, "立即显示");
        #[cfg(feature = "story")]
        if ui.ctrl.profile.s5() {
            return;
        }
        w.checkbox(&mut s.prefs.auto, "自动阅读");
    };
    if ui.toolbar() {
        #[cfg(feature = "story")]
        if ui.ctrl.preferences && !ui.reader.history_open() {
            ui.targets
                .retain(|(t, _, _)| *t == Target::Story(story_ui::Tool::Settings));
            let mut r = _geo.visible;
            r.min.y += if ui.compact(_geo) {
                36.
            } else {
                _geo.label + 14.
            };
            area(
                ctx,
                "trellia-compact-settings",
                !ui.blocked(),
                Order::Foreground,
                r,
                |a| {
                    a.painter()
                        .rect_filled(r, 0., Color32::from_rgb(16, 20, 29));
                    let mut child = a.new_child(egui::UiBuilder::new().max_rect(r.shrink(5.)));
                    egui::ScrollArea::vertical()
                        .max_height(r.height() - 10.)
                        .show(&mut child, |w| controls(w));
                },
            );
        }
    } else {
        egui::Window::new("阅读设置")
            .enabled(!ui.blocked())
            .interactable(!ui.blocked())
            .id(Id::new("trellia-dialogue-settings"))
            .default_pos(Pos2::new(12.0, 12.0))
            .collapsible(true)
            .default_open(ui.settings.panel && !ui.dynamic())
            .resizable(false)
            .show(ctx, |w| {
                controls(w);
                let text = if ui.reader.history_open() {
                    "返回对话"
                } else {
                    "打开历史"
                };
                toggle_history = w.button(text).clicked();
                // 排版与刷新统计：人工体验时核对缓存与静止刷新。
                let (c, h, st) = (ui.cache_stats(), ui.history_stats(), ui.stats);
                w.label(format!(
                    "排版 {} 次 · 命中 {} · 缓存 {:.1}/{:.1} KiB",
                    c.builds + h.builds,
                    c.hits + h.hits,
                    (c.bytes + h.bytes) as f32 / 1024.0,
                    (c.peak_bytes + h.peak_bytes) as f32 / 1024.0,
                ));
                w.label(format!(
                    "刷新请求 立即 {} · 定时 {} · 帧 {}",
                    st.repaint_now, st.repaint_after, st.frames
                ));
            });
    }
    if ui.dynamic() && (!first || ui.reader.phase() == Phase::Pending || ui.reader.history_open()) {
        return;
    }
    if s.prefs != ui.settings.prefs {
        ui.reader.set_prefs(s.prefs);
    }
    ui.settings = s;
    if toggle_history {
        if ui.dynamic() {
            ctx.request_repaint();
        }
        if ui.reader.history_open() {
            ui.reader.close_history(duration_of(ctx.input(|i| i.time)));
        } else {
            #[cfg(feature = "story")]
            {
                ui.ctrl.review = false;
            }
            ui.reader.open_history();
            // 历史是模态层：取回键盘以便 Esc 返回（按钮本身会拿走焦点）。
            ui.want_focus = true;
        }
        ui.bump_generation();
    }
}

#[cfg(feature = "story")]
#[path = "story_ui.rs"]
pub(in crate::dialogue) mod story_ui;
