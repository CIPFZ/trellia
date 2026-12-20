//! UC-83、UC-84、UC-85 会话与阅读控件的单次交接。阅读器只保存展示和待确认凭据。
use super::*;
use crate::dialogue::{
    reader::StoryPage,
    story_host::{Op, Reply, Token},
};
use trellia::story::{Action, CheckpointId, View};

#[path = "story_ui/profile.rs"]
pub(super) mod profile;
pub(in crate::dialogue) use profile::{PROFILE_TEXT, profile_visible};
#[path = "story_ui/local.rs"]
pub(super) mod local;
use crate::dialogue::story_host::{LocalAction, LocalPhase, LocalView};

pub(in crate::dialogue) const LOCAL_TEXT: &str = "另存最新可见剩余正式临时本地存档只读选择版本未核验第代处理中的刷新确认取消预览上一页下一页尚无0123456789/·";

#[cfg(test)]
#[path = "story_ui_tests.rs"]
mod tests;

pub(in crate::dialogue) const UI_TEXT: &str = "历史返回下一页继续请选择重新开始结局阅读设置对话框宽度字号字秒立即显示自动阅读返回对话打开历史排版次命中缓存刷新请求立即定时帧快进停止保存读档回看回到已截断条";
#[derive(Clone, Debug)]
pub(in crate::dialogue) struct Display {
    page: Arc<StoryPage>,
    rows: Vec<(Arc<str>, Arc<str>)>,
    marks: Vec<(CheckpointId, String)>,
    cut: bool,
    source: Option<(String, String)>,
}
pub(in crate::dialogue) fn project(view: View<'_>) -> Display {
    let p = view.point();
    let page = Arc::new(StoryPage {
        visit: view.visit(),
        text: p.text().map(Arc::from),
        speaker: p.speaker().filter(|s| !s.is_empty()).map(Arc::from),
        ending: p.is_end().then(|| p.node().to_owned()),
        choices: p
            .options()
            .map(|(i, t)| (Arc::from(i), Arc::from(t)))
            .collect(),
        leads_to_choice: view.leads_to_choice(),
    });
    // 同一句跨次出现时只保留一份文案。选择边的标签由当时的来源解析。
    let mut strings = std::collections::BTreeMap::new();
    let mut rows: Vec<_> = view
        .history()
        .map(|e| {
            if let Some(id) = e.choice {
                let label = e
                    .from
                    .options()
                    .find(|(i, _)| *i == id)
                    .map_or(id, |(_, t)| t);
                (Arc::from("▶"), Arc::from(label))
            } else {
                let t = e.from.text().unwrap_or_default();
                (
                    Arc::from(e.from.speaker().filter(|s| !s.is_empty()).unwrap_or("旁白")),
                    Arc::clone(strings.entry(t).or_insert_with(|| Arc::from(t))),
                )
            }
        })
        .collect();
    if p.advance().is_some()
        && let Some(text) = &page.text
    {
        rows.push((
            Arc::from(p.speaker().filter(|s| !s.is_empty()).unwrap_or("旁白")),
            text.clone(),
        ));
    }
    Display {
        page,
        rows,
        marks: view
            .checkpoints()
            .map(|(id, p)| (id, p.node().to_owned()))
            .collect(),
        cut: view.truncated(),
        source: p
            .line_id()
            .zip(p.revision())
            .map(|(id, rev)| (id.to_owned(), rev.to_owned())),
    }
}

pub(super) fn entries(display: &Display, review: bool) -> Vec<(&str, &str)> {
    if review {
        return display
            .page
            .text
            .as_deref()
            .map(|text| (display.page.speaker.as_deref().unwrap_or("旁白"), text))
            .into_iter()
            .collect();
    }
    display
        .rows
        .iter()
        .map(|(speaker, text)| (speaker.as_ref(), text.as_ref()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::dialogue) enum Tool {
    Save,
    Restore,
    Skip,
    Review,
    Settings,
    Back(usize),
    Version(u64),
    Previous,
    Next,
    Refresh,
    Confirm,
    Cancel,
    Restart,
    Reopen,
    Exit,
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) profile: profile::State,
    pub(super) external: bool,
    pub(super) local: Option<LocalView>,
    pub(super) storage: Option<LocalAction>,
    selected: usize,
    page_size: usize,
    pub(super) preferences: bool,
    pub(super) live: bool,
    pub(super) display: Option<Arc<Display>>,
    pub(super) blocked: bool,
    pub(super) review: bool,
    pub(super) events: Vec<egui::Event>,
    pending: Option<Token>,
    operation: Option<Op>,
    message: String,
    save: bool,
    cancel: bool,
    stop_press: Option<(Token, Rect)>,
    interrupted: bool,
    run: Option<Token>,
    composing: bool,
    ignore_keys: bool,
}

impl Controls {
    pub(super) fn modal(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(|v| v.phase != LocalPhase::Idle)
    }
    pub(super) fn toolbar(&self) -> bool {
        self.external || self.local.is_some() || self.profile.active()
    }

    pub(super) fn review_title(&self) -> Option<String> {
        if !self.review {
            return None;
        }
        if self.external || self.profile.active() {
            return Some("回看".into());
        }
        let (id, revision) = self.display.as_ref()?.source.as_ref()?;
        Some(format!("回看 · {id} · {revision}"))
    }
}

// 此钩子在场景 UI 之前执行，完全遮挡时也能处理旧按下与中断。
pub(in crate::dialogue) fn capture(world: &mut World, ctx: &egui::Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    let Some(m) = world.resources.get::<StoryMailbox>() else {
        return;
    };
    let external = m.external;
    let profile = m.profile.is_some();
    let run = m.skip();
    let blocked = m.blocked() || !ctx.input(|i| i.focused);
    let reset = world
        .resources
        .get::<SimulationControl>()
        .is_some_and(SimulationControl::clock_reset_applied);
    let Some(ui) = world.resources.get_mut::<DialogueUi>() else {
        return;
    };
    ui.ctrl.live = true;
    if profile {
        profile::capture(ui, ctx, blocked || reset);
    }
    ui.ctrl.external = external;
    let events = ctx.input(|i| i.events.clone());
    ui.ctrl.ignore_keys =
        ui.ctrl.composing || events.iter().any(|e| matches!(e, egui::Event::Ime(_)));
    for event in &events {
        if let egui::Event::Ime(ime) = event {
            ui.ctrl.composing = matches!(ime,egui::ImeEvent::Preedit {text,..} if !text.is_empty());
        }
    }
    ui.ctrl.interrupted |= reset || ui.ctrl.blocked;
    ui.ctrl.blocked = blocked;
    if blocked || reset {
        ui.ctrl.stop_press = None;
        ui.clear_hits();
        ui.reader.pause();
        ui.ctrl.events.clear();
        for key in std::mem::take(&mut ui.held) {
            if !ui.stale.contains(&key) {
                ui.stale.push(key)
            }
        }
        for event in events {
            if let egui::Event::Key {
                key,
                pressed: false,
                ..
            } = event
            {
                ui.stale.retain(|k| *k != key);
            }
        }
        ctx.memory_mut(|mem| mem.surrender_focus(Id::new(PANEL_ID)));
    } else {
        if let Some(run) = run {
            let target = Target::Story(Tool::Skip);
            let keyboard = ctx.memory(|mem| mem.had_focus_last_frame(Id::new(PANEL_ID)));
            for event in &events {
                match event {
                    egui::Event::Key {
                        key: key @ (Key::K | Key::Escape),
                        pressed: true,
                        repeat: false,
                        ..
                    } if keyboard && !ui.ctrl.ignore_keys && !ui.stale.contains(key) => {
                        ui.ctrl.cancel = true
                    }
                    egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        ..
                    } => {
                        let button = ui
                            .target_for_skip()
                            .filter(|_| hit(ui, ctx, *pos) == Some(target))
                            .filter(|_| {
                                ui.sig.is_some_and(|(rect, ppp, ..)| {
                                    rect == ctx.content_rect() && ppp == ctx.pixels_per_point()
                                })
                            })
                            .map(|rect| (run.clone(), rect));
                        if *pressed {
                            ui.ctrl.stop_press = button;
                        } else if ui.ctrl.stop_press.take().is_some_and(|p| Some(p) == button) {
                            ui.ctrl.cancel = true;
                        }
                    }
                    egui::Event::WindowFocused(false) | egui::Event::PointerGone => {
                        ui.ctrl.stop_press = None
                    }
                    _ => {}
                }
            }
        } else {
            ui.ctrl.stop_press = None;
        }
        ui.ctrl.events = events;
    }
}

pub(super) fn receive(
    ui: &mut DialogueUi,
    m: &mut StoryMailbox,
    now: Duration,
    key_of: &impl Fn(&str) -> LayoutKey,
    build: &impl Fn(&str) -> Layout,
) {
    let restored = local::receive(ui, m, now);
    if let Some(v) = m.profile.clone() {
        profile::receive(ui, v);
    }
    if std::mem::take(&mut m.resumed) {
        ui.ctrl.events.clear();
        ui.clear_hits();
        ui.ctrl.interrupted = true;
    }
    if std::mem::take(&mut ui.ctrl.interrupted) {
        ui.stats.interrupts += 1;
        if ui.ctrl.pending.is_none() {
            ui.reader.interrupt(now);
        }
    }
    ui.reader.sync(now);
    ui.ctrl.run = m.skip();
    let Some(reply) = m.take(ui.ctrl.pending.as_ref()) else {
        return;
    };
    ui.ctrl.pending = None;
    ui.ctrl.message.clear();
    // 不让上一展示期间的确认作用到刚到达的内容；连续快进只接收本次取消。
    ui.ctrl.events.retain(|e| {
        matches!(
            e,
            egui::Event::Key { pressed: false, .. } | egui::Event::WindowFocused(_)
        )
    });
    ui.clear_hits();
    let (display, rebound) = match reply {
        Reply::Sync(d) => (d, true),
        Reply::Commit {
            display, rebound, ..
        } => {
            if ui.ctrl.profile.active() {
                ui.ctrl.profile.new_lamp = m.take_lamp();
            }
            (display, rebound)
        }
        Reply::Reject(message) => {
            if ui.ctrl.profile.active() && message == "已取消确认" {
                ui.ctrl.profile.dismissed = true;
            }
            ui.ctrl.message = if ui.ctrl.external {
                "操作未完成".into()
            } else {
                message
            };
            ui.reader.reject();
            ui.settings.prefs.auto = false;
            ui.reader.interrupt(now);
            return;
        }
    };
    ui.ctrl.profile.dismissed = false;
    let page = display.page.clone();
    ui.ctrl.display = Some(Arc::new(display));
    ui.ctrl.review = false;
    ui.history = HistoryView::default();
    ui.scroll = 0.;
    ui.follow = None;
    ui.key = page.text.as_deref().map(key_of);
    let layout = match (ui.key, page.text.as_deref()) {
        (Some(key), Some(text)) => ui.cache.for_text(key, text, true, || build(text)),
        _ => Arc::default(),
    };
    ui.trunc = None;
    if ui.ctrl.profile.s5() || rebound || !page.choices.is_empty() || page.ending.is_some() {
        ui.settings.prefs.auto = false;
        ui.reader.set_prefs(ui.settings.prefs);
    }
    ui.reader.show(page, layout);
    if restored && ui.reader.phase() == Phase::Reveal {
        ui.reader.confirm();
    }
    ui.reader.interrupt(now);
    ui.bump_generation();
}

impl DialogueUi {
    fn target_for_skip(&self) -> Option<Rect> {
        self.targets
            .iter()
            .find(|(t, _, _)| *t == Target::Story(Tool::Skip))
            .map(|(_, r, _)| *r)
    }
}

pub(super) fn submit(ui: &mut DialogueUi, m: &mut StoryMailbox, now: Duration) {
    if std::mem::take(&mut ui.ctrl.cancel)
        && let Some(run) = ui.ctrl.run.take()
    {
        m.cancel_skip(&run);
    }
    let storage = ui.ctrl.storage.take();
    if storage.is_some() {
        ui.settings.prefs.auto = false;
        ui.reader.set_prefs(ui.settings.prefs);
        if let Some(run) = ui.ctrl.run.take() {
            m.cancel_skip(&run);
        }
    }
    if std::mem::take(&mut ui.ctrl.save) {
        m.save();
    }
    if ui.ctrl.pending.is_some() {
        return;
    }
    let operation = ui
        .ctrl
        .operation
        .take()
        .or_else(|| ui.reader.request.take().map(Op::Apply))
        .or_else(|| {
            (!ui.reader.history_open() && m.skip().is_some()).then_some(Op::Apply(Action::SkipRead))
        });
    if let Some(op) = operation {
        match m.submit(op) {
            Ok(token) => {
                ui.ctrl.pending = Some(token);
                ui.reader.wait();
            }
            Err(message) => {
                ui.reader.reject();
                ui.reader.interrupt(now);
                ui.settings.prefs.auto = false;
                ui.ctrl.message = if ui.ctrl.external {
                    "操作未完成".into()
                } else {
                    message
                };
            }
        }
        ui.bump_generation();
    }
    // 普通阅读和保存竞争时，先把阅读请求交给场景更新。
    if let Some(action) = storage
        && !m.local_action(action)
        && !ui.ctrl.modal()
        && ui.ctrl.pending.is_none()
    {
        ui.reader.interrupt(now);
    }
}

pub(super) fn activate(ui: &mut DialogueUi, tool: Tool) {
    if ui.ctrl.local.is_some() && !ui.reader.history_open() && local::activate(ui, tool) {
        return;
    }
    // 回溯只属于历史层。只读回看与历史都不接收下层工具。
    if ui.reader.history_open() != matches!(tool, Tool::Back(_))
        || (ui.reader.history_open() && ui.ctrl.review)
    {
        return;
    }
    if tool == Tool::Settings {
        ui.ctrl.preferences = !ui.ctrl.preferences;
        ui.clear_hits();
        return;
    }
    if tool == Tool::Skip && ui.ctrl.run.is_some() {
        ui.ctrl.cancel = true;
        return;
    }
    if tool == Tool::Save {
        ui.ctrl.save = true;
        ui.ctrl.message.clear();
        return;
    }
    if ui.reader.phase() == Phase::Pending {
        return;
    }
    let op = match tool {
        Tool::Restore => Op::Restore,
        Tool::Restart if ui.reader.phase() == Phase::Ended => Op::Restart,
        Tool::Skip => Op::Apply(Action::SkipRead),
        Tool::Back(i) => {
            let Some((id, _)) = ui.ctrl.display.as_ref().and_then(|d| d.marks.get(i)) else {
                return;
            };
            Op::Apply(Action::Back(id.clone()))
        }
        Tool::Review if ui.reader.text().is_some() => {
            ui.ctrl.review = true;
            ui.reader.open_history();
            ui.want_focus = true;
            return;
        }
        _ => return,
    };
    ui.ctrl.operation = Some(op);
    ui.reader.wait();
}

pub(super) fn consume(ui: &mut DialogueUi, event: &egui::Event, keyboard: bool) -> bool {
    let egui::Event::Key {
        key,
        pressed: true,
        repeat: false,
        ..
    } = event
    else {
        return false;
    };
    if ui.ctrl.preferences {
        if *key == Key::Escape && !ui.ctrl.ignore_keys {
            ui.ctrl.preferences = false;
            ui.clear_hits();
        }
        return true;
    }
    if !keyboard || ui.ctrl.ignore_keys {
        return true;
    }
    if ui.ctrl.local.is_some() && !ui.reader.history_open() && local::key(ui, *key) {
        return true;
    }
    let tool = if ui.reader.history_open() {
        match key {
            Key::B if !ui.ctrl.review => ui
                .ctrl
                .display
                .as_ref()
                .and_then(|d| d.marks.len().checked_sub(2))
                .map(Tool::Back),
            _ => None,
        }
    } else {
        ui.ctrl.review = false;
        match key {
            Key::K => Some(Tool::Skip),
            Key::S => Some(Tool::Save),
            Key::L => Some(Tool::Restore),
            Key::R => Some(Tool::Restart),
            _ => None,
        }
    };
    if let Some(tool) = tool {
        activate(ui, tool);
        ui.bump_generation();
        return true;
    }
    ui.reader.phase() == Phase::Pending
}

pub(super) fn tools(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    geo: &Geometry,
    label: &Style,
    m: &StoryMailbox,
) {
    let compact = ui.compact(geo);
    let font = FontId::new(if compact { 14. } else { label.size }, label.family.clone());
    let min = Pos2::new(geo.visible.right() - geo.pad, geo.visible.top() + 4.);
    let (layer, buttons) = area(
        ctx,
        "trellia-story-tools",
        !ui.blocked(),
        // 点过正文面板后它可能成为 Middle 顶层。试读工具不能随之失去命中。
        if ui.ctrl.toolbar() && !ui.reader.history_open() {
            Order::Foreground
        } else {
            Order::Middle
        },
        Rect::from_min_max(
            Pos2::new((min.x - 320.).max(geo.visible.left()), min.y),
            min + EVec2::new(0., if compact { 30. } else { geo.label + 10. }),
        ),
        |a| {
            let mut x = min.x;
            let mut out = vec![];
            if !ui.reader.history_open() {
                for (tool, title) in [
                    (Tool::Restore, "读档"),
                    (Tool::Save, "保存"),
                    (
                        Tool::Skip,
                        if m.skip().is_some() {
                            "停止"
                        } else {
                            "快进"
                        },
                    ),
                    (Tool::Review, "回看"),
                    (
                        Tool::Settings,
                        if ui.ctrl.preferences {
                            "返回"
                        } else {
                            "设置"
                        },
                    ),
                ] {
                    if tool == Tool::Settings && !ui.ctrl.toolbar() {
                        continue;
                    }
                    if tool == Tool::Review && ui.reader.text().is_none() {
                        continue;
                    }
                    let disabled =
                        tool == Tool::Save && m.local.as_ref().is_some_and(|v| !v.writable);
                    let title = if disabled { "只读" } else { title };
                    let (mut rect, g) = button_rect(a.painter(), title, &font, Pos2::new(x, min.y));
                    rect = rect.translate(EVec2::new(-rect.width(), 0.));
                    x = rect.left() - 6.;
                    if ui.ctrl.preferences && tool != Tool::Settings {
                        continue;
                    }
                    if disabled {
                        a.interact(rect, Id::new("local-read-only"), Sense::CLICK);
                        paint_button(a.painter(), rect, g, Color32::from_gray(40));
                        continue;
                    }
                    paint_button(a.painter(), rect, g, Color32::from_rgb(48, 62, 89));
                    a.interact(rect, Id::new(("story-tool", title)), Sense::CLICK);
                    out.push((Target::Story(tool), rect));
                }
                if m.local.is_some() {
                    return out;
                }
                let message = if !ui.ctrl.message.is_empty() {
                    ui.ctrl.message.clone()
                } else {
                    m.saved.as_ref().map_or_else(String::new, |id| {
                        if ui.ctrl.external {
                            "已保存".into()
                        } else {
                            format!("已保存 {id}")
                        }
                    })
                };
                if ui.ctrl.external {
                    a.painter().text(
                        Pos2::new(x, min.y + 4.),
                        Align2::RIGHT_TOP,
                        message,
                        FontId::new(if compact { 11. } else { 14. }, label.family.clone()),
                        Color32::WHITE,
                    );
                } else {
                    a.painter().text(
                        min + EVec2::new(0., geo.label + 10.),
                        Align2::RIGHT_TOP,
                        message,
                        font.clone(),
                        Color32::WHITE,
                    );
                }
            }
            out
        },
    );
    ui.targets
        .extend(buttons.into_iter().map(|(t, r)| (t, r, layer)));
}

pub(super) fn back_buttons(
    ctrl: &Controls,
    a: &mut egui::Ui,
    mut list: Rect,
    mut actions: Vec<(Target, Rect)>,
    font: &FontId,
) -> (Rect, Vec<(Target, Rect)>) {
    let Some(d) = &ctrl.display else {
        return (list, actions);
    };
    if ctrl.review {
        return (list, actions);
    }
    let mut pos = list.min;
    if ctrl.toolbar() && d.marks.len() > 1 {
        let prefix = a.painter().text(
            pos + EVec2::new(0., 4.),
            Align2::LEFT_TOP,
            "回到",
            font.clone(),
            Color32::WHITE,
        );
        pos.x = prefix.right() + 6.;
    }
    for (index, (_, node)) in d
        .marks
        .iter()
        .take(d.marks.len().saturating_sub(1))
        .enumerate()
    {
        let title = if ctrl.toolbar() {
            (index + 1).to_string()
        } else {
            format!("回到 {} {node}", index + 1)
        };
        let (mut r, g) = button_rect(a.painter(), &title, font, pos);
        if r.right() > list.right() {
            pos.x = list.left();
            pos.y = r.bottom() + 4.;
            r = r.translate(pos - r.min);
        }
        paint_button(a.painter(), r, g, Color32::from_rgb(48, 62, 89));
        a.interact(r, Id::new(("story-back", index)), Sense::CLICK);
        actions.push((Target::Story(Tool::Back(index)), r));
        pos.x = r.right() + 6.;
        list.min.y = r.bottom() + 5.;
    }
    if d.cut || !ctrl.message.is_empty() {
        a.painter().text(
            list.min,
            Align2::LEFT_TOP,
            if ctrl.message.is_empty() {
                "历史已截断"
            } else {
                &ctrl.message
            },
            font.clone(),
            Color32::WHITE,
        );
        list.min.y += font.size * 1.5;
    }
    (list, actions)
}

#[cfg(test)]
#[path = "story_ui/profile_tests.rs"]
mod profile_tests;
