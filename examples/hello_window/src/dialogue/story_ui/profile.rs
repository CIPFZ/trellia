//! UC-86。只处理已核实的阅读投影。一次输入批产生至多一个请求，后续遍只能撤销。
use super::*;
use crate::dialogue::story_host::{ProfileCmd as Cmd, ProfilePhase as Stage, ProfileView};
use egui::{Event, PointerButton};

#[path = "profile/paint.rs"]
mod paint;
pub(in crate::dialogue) use paint::PROFILE_TEXT;

#[derive(Default)]
pub(in crate::dialogue::widget) struct State {
    view: Option<ProfileView>,
    pub(super) dismissed: bool,
    pub(super) new_lamp: bool,
    focus: Option<Tool>,
    queued: bool,
    frame: Option<u64>,
    shown: Option<Stamp>,
}

#[derive(PartialEq)]
struct Stamp {
    key: Option<LayoutKey>,
    page: usize,
    shown: u32,
    focus: Option<Id>,
    controls: Vec<(Target, Rect, LayerId)>,
}

impl State {
    pub(super) fn active(&self) -> bool {
        self.view.is_some()
    }
    pub(in crate::dialogue::widget) fn s5(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.node == "S5")
    }
    pub(in crate::dialogue::widget) fn confirming(&self, ui: &DialogueUi) -> bool {
        self.s5()
            && !self.dismissed
            && (self.queued || ui.reader.phase() == Phase::Full)
            && ui.reader.page() + 1 == ui.reader.layout().pages.len()
            && !ui.reader.history_open()
            && !ui.ctrl.preferences
    }
    fn invalidate(&mut self) {
        self.shown = None;
        self.focus = None;
        self.new_lamp = false;
    }
}

// egui 在 InputState 中按 keys_down 重算 repeat。失焦会清空键集，须同时看改写前的标志。
#[derive(Default)]
struct RawRepeat(bool);
impl egui::Plugin for RawRepeat {
    fn debug_name(&self) -> &'static str {
        "trellia-profile-repeat"
    }
    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if ctx.current_pass_index() == 0 {
            self.0 = input.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key {
                        pressed: true,
                        repeat: true,
                        ..
                    }
                )
            });
        }
    }
}
pub(super) fn capture(ui: &mut DialogueUi, ctx: &egui::Context, blocked: bool) {
    ctx.plugin_or_default::<RawRepeat>();
    ui.ctrl.profile.new_lamp = false;
    if blocked || ui.ctrl.blocked {
        ui.ctrl.profile.invalidate();
    }
}

pub(super) fn receive(ui: &mut DialogueUi, view: ProfileView) {
    ui.ctrl.profile.queued = false;
    if ui.ctrl.profile.view.as_ref() != Some(&view) {
        ui.ctrl.profile.view = Some(view);
        ui.ctrl.profile.invalidate();
        ui.ctrl.message.clear();
        ui.clear_hits();
        ui.ctrl
            .events
            .retain(|e| matches!(e, Event::Key { pressed: false, .. }));
    }
}

pub(in crate::dialogue::widget) fn reserve(geo: &mut Geometry) {
    // 常驻栏、菜单与确认说明占用上方间隙。末页不改变正文视口。
    geo.visible.min.y += paint::HEADER;
    if geo.panel.width() < 340. && geo.visible.width() >= 370. {
        geo.panel.set_width(340.);
        geo.panel = geo.panel.translate(EVec2::new(
            geo.visible.center().x - geo.panel.center().x,
            0.,
        ));
        geo.text.min.x = geo.panel.left() + geo.pad;
        geo.text.max.x = geo.panel.right() - geo.pad;
    }
}

/// UC-86。用上一遍完整区域检查层次，包括没有命中按钮但遮住正文的窗口。
pub(in crate::dialogue) fn profile_visible(ctx: &egui::Context) -> bool {
    ctx.memory(|m| {
        let panel = LayerId::new(Order::Middle, Id::new("trellia-dialogue-panel-area"));
        let bar = LayerId::new(Order::Foreground, Id::new("trellia-profile"));
        [panel, bar].into_iter().all(|id| {
            let Some(rect) = m.area_rect(id.id) else {
                return false;
            };
            let mut above = false;
            m.areas().visible_last_frame(&id)
                && m.layer_id_at(rect.center()) == Some(id)
                && !m.layer_ids().any(|layer| {
                    if layer == id {
                        above = true;
                        return false;
                    }
                    above
                        && m.areas().is_visible(&layer)
                        && m.area_rect(layer.id)
                            .is_some_and(|r| r.is_positive() && rect.intersect(r).is_positive())
                })
        })
    })
}

fn has(ui: &DialogueUi, t: Target) -> bool {
    ui.targets.iter().any(|(old, ..)| *old == t)
}
fn story(tool: Tool) -> Target {
    Target::Story(tool)
}

enum Intent {
    Press(Target),
    Move(bool),
    // 即使当前目标禁用，其按键也不能与另一意图一起通过。
    Conflict,
}

fn key_intent(ui: &DialogueUi, key: Key, shift: bool) -> Option<Intent> {
    let history = ui.reader.history_open();
    let confirming = has(ui, story(Tool::Confirm));
    let t = match key {
        Key::Escape | Key::H if history => Target::HistoryClose,
        Key::Escape if ui.ctrl.preferences => story(Tool::Settings),
        Key::Escape if ui.ctrl.run.is_some() => story(Tool::Skip),
        Key::Escape => story(Tool::Cancel),
        Key::Enter | Key::Space if confirming => {
            return Some(
                ui.ctrl
                    .profile
                    .focus
                    .map_or(Intent::Conflict, |f| Intent::Press(story(f))),
            );
        }
        Key::Enter | Key::Space if ui.reader.phase() == Phase::Choice => Target::Choice {
            visit: ui.reader.choice_visit()?,
            index: ui.reader.focus(),
        },
        Key::Enter | Key::Space => Target::Body,
        Key::ArrowUp | Key::ArrowLeft => return Some(Intent::Move(false)),
        Key::ArrowDown | Key::ArrowRight => return Some(Intent::Move(true)),
        Key::Tab => return Some(Intent::Move(!shift)),
        Key::S => story(Tool::Save),
        Key::L => story(Tool::Restore),
        Key::R => story(Tool::Restart),
        Key::K => story(Tool::Skip),
        Key::H => Target::HistoryOpen,
        Key::B => {
            let i = ui.ctrl.display.as_ref()?.marks.len().checked_sub(2)?;
            story(Tool::Back(i))
        }
        _ => return None,
    };
    Some(Intent::Press(t))
}

fn input(ui: &mut DialogueUi, ctx: &egui::Context, stable: bool) -> Option<Intent> {
    let panel = Id::new(PANEL_ID);
    let keyboard = (ui.keyboard == KeyboardPolicy::Exclusive || ui.reader.history_open())
        && ctx.memory(|m| m.had_focus_last_frame(panel) && m.has_focus(panel));
    let mut invalid =
        !stable || ui.ctrl.ignore_keys || ctx.plugin_or_default::<RawRepeat>().lock().0;
    let mut actions = Vec::new();
    for e in std::mem::take(&mut ui.ctrl.events) {
        match e {
            Event::WindowFocused(false) | Event::PointerGone | Event::Ime(_) => invalid = true,
            Event::Key {
                key,
                pressed: false,
                ..
            } => {
                ui.held.retain(|k| *k != key);
                ui.stale.retain(|k| *k != key);
            }
            Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => {
                if repeat || ui.held.contains(&key) || ui.stale.contains(&key) {
                    invalid = true;
                    continue;
                }
                ui.held.push(key);
                if keyboard && let Some(intent) = key_intent(ui, key, modifiers.shift) {
                    actions.push(intent)
                }
            }
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed,
                pos,
                ..
            } => {
                let target = hit(ui, ctx, pos).map(|t| (t, ui.generation));
                if pressed {
                    if ui.pressed.is_some() || !actions.is_empty() {
                        actions.push(Intent::Conflict)
                    }
                    ui.pressed = target;
                } else if let Some(old) = ui.pressed.take()
                    && target == Some(old)
                {
                    actions.push(Intent::Press(old.0));
                }
            }
            _ => {}
        }
    }
    if invalid || (ui.pressed.is_some() && !actions.is_empty()) {
        ui.pressed = None;
        ui.ctrl.profile.focus = None;
        return None;
    }
    if has(ui, story(Tool::Cancel))
        && actions
            .iter()
            .any(|a| matches!(a, Intent::Press(Target::Story(Tool::Cancel))))
    {
        return Some(Intent::Press(story(Tool::Cancel)));
    }
    match actions.len() {
        0 => None,
        1 => actions.pop(),
        _ => Some(Intent::Conflict),
    }
}

fn activate(
    ui: &mut DialogueUi,
    m: &mut StoryMailbox,
    intent: Intent,
    now: Duration,
) -> Option<Cmd> {
    use Tool::*;
    let Intent::Press(target) = intent else {
        if let Intent::Move(forward) = intent {
            if has(ui, story(Confirm)) {
                ui.ctrl.profile.focus = Some(match ui.ctrl.profile.focus {
                    Some(Confirm) if has(ui, story(Cancel)) => Cancel,
                    None if !forward && has(ui, story(Cancel)) => Cancel,
                    _ => Confirm,
                });
                ui.pressed = None;
            } else if has(ui, Target::Body) {
                ui.reader.move_focus(forward);
            }
        }
        return None;
    };
    if !has(ui, target) {
        return None;
    }
    let stage = &m.profile.as_ref()?.phase;
    match target {
        Target::Story(Exit) => m.profile_exit(),
        Target::Story(Confirm) => {
            return Some(match stage {
                Stage::Preview { .. } => Cmd::Load,
                Stage::Overwrite => Cmd::Overwrite,
                Stage::Unknown => Cmd::Check,
                Stage::Reset => Cmd::Reset,
                Stage::Idle if ui.ctrl.profile.confirming(ui) => {
                    let (_, cancel, layer) =
                        *ui.targets.iter().find(|(t, ..)| *t == story(Cancel))?;
                    Cmd::Confirm { cancel, layer }
                }
                _ => return None,
            });
        }
        Target::Story(Cancel) if *stage != Stage::Idle => return Some(Cmd::Cancel),
        Target::Story(Cancel | Reopen) => {
            ui.ctrl.profile.dismissed = target == story(Cancel);
            ui.ctrl.profile.focus = None;
            ui.ctrl.message.clear();
            ui.clear_hits();
        }
        Target::Story(Save) => return Some(Cmd::Save),
        Target::Story(Restore) => return Some(Cmd::Preview),
        Target::Restart | Target::Story(Restart) => return Some(Cmd::Restart),
        Target::Story(Skip) if m.skip().is_some() => ui.ctrl.cancel = true,
        Target::Story(Skip) => return Some(Cmd::Apply(Action::SkipRead)),
        Target::Story(Back(i)) => {
            let (id, _) = ui.ctrl.display.as_ref()?.marks.get(i)?;
            return Some(Cmd::Apply(Action::Back(id.clone())));
        }
        Target::Story(Settings) => {
            ui.ctrl.preferences = !ui.ctrl.preferences;
            if !ui.ctrl.preferences {
                ui.reader.interrupt(now);
            }
            ui.clear_hits();
        }
        Target::HistoryOpen | Target::Story(Review) => {
            ui.ctrl.review = target == story(Review);
            ui.reader.open_history();
        }
        Target::HistoryClose => ui.reader.close_history(now),
        Target::Body
            if ui.reader.phase() != Phase::Choice
                && !(ui.ctrl.profile.s5()
                    && ui.reader.phase() == Phase::Full
                    && ui.reader.page() + 1 == ui.reader.layout().pages.len()) =>
        {
            ui.reader.confirm()
        }
        Target::Choice { visit, index } if ui.reader.choice_visit() == Some(visit) => {
            ui.reader.select(index)
        }
        _ => {}
    }
    None
}

fn submit(ui: &mut DialogueUi, m: &mut StoryMailbox, ctx: &egui::Context, cmd: Cmd, now: Duration) {
    ui.ctrl.message.clear();
    let confirm = matches!(cmd, Cmd::Confirm { .. });
    if !matches!(cmd, Cmd::Apply(Action::Advance)) {
        ui.settings.prefs.auto = false;
        ui.reader.set_prefs(ui.settings.prefs);
    }
    match m.profile_submit(cmd, ctx) {
        Ok(token) => {
            ui.ctrl.profile.queued = confirm;
            if let Some(token) = token {
                ui.ctrl.pending = Some(token);
                ui.reader.wait();
            }
            ctx.request_repaint();
        }
        Err(message) => {
            ui.ctrl.message = message;
            ui.reader.reject();
            ui.reader.interrupt(now);
        }
    }
}

pub(in crate::dialogue::widget) fn run(
    ui: &mut DialogueUi,
    m: &mut StoryMailbox,
    ctx: &egui::Context,
    geo: &Geometry,
    first: bool,
    stable: bool,
    now: Duration,
) {
    let Some(view) = m.profile.as_ref().cloned() else {
        return;
    };
    let frame = ctx.cumulative_frame_nr();
    let focused = ctx.memory(|mem| mem.focused());
    let room = paint::fits(ui, ctx, geo);
    let present = !ui.blocked() && !m.blocked() && ctx.input(|i| i.focused);
    let fresh = ui.ctrl.profile.frame.and_then(|f| f.checked_add(1)) == Some(frame);
    let same = stable
        && ui
            .ctrl
            .profile
            .shown
            .as_ref()
            .is_some_and(|s| s.focus == focused && s.key == ui.key);
    let mut cmd = None;
    if first {
        let valid = fresh && same && present;
        let can_confirm = valid
            && (view.phase != Stage::Idle
                || !ui.ctrl.profile.confirming(ui)
                || (profile_visible(ctx)
                    && match ui.keyboard {
                        KeyboardPolicy::Exclusive => focused == Some(Id::new(PANEL_ID)),
                        KeyboardPolicy::Shared => focused.is_none(),
                    }));
        if !can_confirm {
            if matches!(ui.pressed, Some((Target::Story(Tool::Confirm), _))) {
                ui.pressed = None;
            }
            ui.ctrl.profile.focus = None;
        }
        if let Some(intent) = input(ui, ctx, valid) {
            if matches!(intent, Intent::Conflict) {
                ui.settings.prefs.auto = false;
                ui.reader.set_prefs(ui.settings.prefs);
                ui.ctrl.cancel = true;
            } else if can_confirm
                || !matches!(
                    intent,
                    Intent::Press(Target::Story(Tool::Confirm)) | Intent::Move(_)
                )
            {
                cmd = activate(ui, m, intent, now);
            }
        }
        if std::mem::take(&mut ui.ctrl.cancel)
            && let Some(run) = ui.ctrl.run.take()
        {
            m.cancel_skip(&run);
        }
        if view.node == "S5" {
            ui.settings.prefs.auto = false;
            ui.reader.set_prefs(ui.settings.prefs);
            if let Some(run) = m.skip() {
                m.cancel_skip(&run);
            }
        }
        if !room
            || ui.ctrl.preferences
            || view.phase != Stage::Idle
            || cmd.is_some()
            || ui.ctrl.pending.is_some()
        {
            ui.reader.pause();
        } else {
            if ui.reader.clock().paused() {
                ui.reader.interrupt(now);
            }
            ui.reader.tick(now);
        }
        cmd = cmd.or_else(|| ui.reader.request.take().map(Cmd::Apply));
        if cmd.is_none()
            && m.skip().is_some()
            && view.phase == Stage::Idle
            && ui.ctrl.pending.is_none()
            && room
        {
            cmd = Some(Cmd::Apply(Action::SkipRead));
        }
        ui.bump_generation();
    }
    m.history = ui.reader.history_open();
    m.profile_modal = !room || ui.ctrl.profile.confirming(ui) || ui.ctrl.preferences || m.history;
    ui.targets.clear();
    let visible = paint::draw(ui, ctx, geo, &view, first, room);
    let stamp = Stamp {
        key: ui.key,
        page: ui.reader.page(),
        shown: ui.reader.shown(),
        focus: ctx.memory(|mem| mem.focused()),
        controls: ui.targets.clone(),
    };
    let unchanged = same && ui.ctrl.profile.shown.as_ref() == Some(&stamp);
    // 极高或极宽字形导致布局不合格时仍保留退出，其他目标全部失效。
    if !visible {
        m.profile_modal = true;
        cmd = None;
        ui.ctrl.profile.focus = None;
        m.profile_revoke();
    }
    if !present || (!first && !unchanged) {
        m.profile_revoke();
        ui.ctrl.profile.invalidate();
        ui.pressed = None;
        return;
    }
    if !unchanged && matches!(ui.pressed, Some((Target::Story(Tool::Confirm), _))) {
        ui.pressed = None;
    }
    if let Some(cmd) = cmd
        && (!matches!(cmd, Cmd::Confirm { .. }) || unchanged)
    {
        submit(ui, m, ctx, cmd, now);
    }
    ui.ctrl.profile.shown = Some(stamp);
    ui.ctrl.profile.frame = Some(frame);
}
