//! UC-86。独占资料的已核实投影和本次 UI 访问。只有场景 Update 能接受命令。
use super::*;
use std::path::PathBuf;
use trellia::egui::{self, Context, Event};
mod store;
use store::{Error, Kind, Permit, State, Store};
mod worker;
use worker::{Delivery, Job, Transfer, Worker};
mod startup;
pub use startup::build_game_profile_app;
#[cfg(test)]
pub(in crate::dialogue) use startup::{test_app, test_create};
#[cfg(test)]
mod tests;
mod transaction;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::dialogue) enum ProfilePhase {
    Idle,
    Busy,
    Preview {
        node: String,
        text: String,
        source: u64,
    },
    Overwrite,
    Unknown,
    Reset,
    Stopped,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::dialogue) struct ProfileView {
    pub phase: ProfilePhase,
    pub node: String,
    pub lit: bool,
    pub bookmark: bool,
    pub version: u64,
    pub message: String,
    pub epoch: u64,
}
pub(in crate::dialogue) enum ProfileCmd {
    Apply(Action),
    Restart,
    Confirm {
        cancel: egui::Rect,
        layer: egui::LayerId,
    },
    Save,
    Overwrite,
    Preview,
    Load,
    Cancel,
    Check,
    Reset,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Access {
    open: Binding,
    player: u64,
    generation: u64,
    v: u64,
    n: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Tag {
    access: Access,
    token: Token,
}
#[derive(PartialEq)]
struct Layout {
    size: egui::Rect,
    scale: f32,
    settings: Option<(f32, f32)>,
}
impl Layout {
    fn new(ctx: &Context, settings: Option<(f32, f32)>) -> Self {
        Self {
            size: ctx.content_rect(),
            scale: ctx.pixels_per_point(),
            settings,
        }
    }
}
struct Request {
    cmd: ProfileCmd,
    tag: Tag,
    frame: u64,
    root: Context,
    layout: Layout,
    focus: Option<egui::Id>,
    recipient: bool,
    revoked: bool,
}
impl Request {
    fn valid(&self, ctx: &Context, m: &StoryMailbox) -> bool {
        if self.revoked
            || self.root != *ctx
            || self.frame.checked_add(1) != Some(ctx.cumulative_frame_nr())
            || ctx.current_pass_index() != 0
            || ctx.viewport_id() != egui::ViewportId::ROOT
            || self.layout != Layout::new(ctx, m.bridge.settings)
        {
            return false;
        }
        let ProfileCmd::Confirm { cancel, layer } = self.cmd else {
            return true;
        };
        story_ui::profile_visible(ctx)
            && self.focus == ctx.memory(|mem| mem.focused())
            && !ctx.input(|i| i.raw.events.clone()).iter().any(|e| match e {
                Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => {
                    m.exclusive
                        && self.focus == Some(egui::Id::new(crate::dialogue::widget::PANEL_ID))
                }
                Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    pos,
                    ..
                } => cancel.contains(*pos) && ctx.layer_id_at(*pos) == Some(layer),
                Event::PointerGone | Event::Ime(_) => true,
                _ => false,
            })
    }
}
#[derive(Default)]
pub(super) struct Bridge {
    access: Option<Access>,
    request: Option<Request>,
    lamp: Option<Tag>,
    settings: Option<(f32, f32)>,
    was_modal: bool,
}

impl StoryMailbox {
    pub(super) fn profile_blocking(&self) -> bool {
        self.profile.as_ref().is_some_and(|v| {
            self.bridge.was_modal
                || self.profile_modal
                || v.phase != ProfilePhase::Idle
                || self.bridge.request.is_some()
        })
    }
    fn tag(&self) -> Result<Tag, String> {
        Ok(Tag {
            access: self.bridge.access.clone().ok_or("资料已关闭")?,
            token: Token {
                binding: self.binding.clone(),
                ticket: self.ticket.clone(),
                attempt: self.attempt,
            },
        })
    }
    pub(in crate::dialogue) fn profile_submit(
        &mut self,
        cmd: ProfileCmd,
        ctx: &Context,
    ) -> Result<Option<Token>, String> {
        use ProfileCmd::*;
        use ProfilePhase as Phase;
        let Some(view) = &self.profile else {
            return Err("资料已关闭".into());
        };
        if self.blocked()
            || self.external
            || self.local.is_some()
            || self.bridge.request.is_some()
            || !matches!(self.slot, Slot::Idle)
            || !matches!(
                (&view.phase, &cmd),
                (
                    Phase::Idle,
                    Apply(_) | Restart | Confirm { .. } | Save | Preview
                ) | (Phase::Preview { .. }, Load | Cancel)
                    | (Phase::Overwrite, Overwrite | Cancel)
                    | (Phase::Unknown, Check)
                    | (Phase::Reset, Reset)
            )
        {
            return Err("操作仍在等待".into());
        }
        self.attempt = self.attempt.checked_add(1).ok_or("阅读请求已达上限")?;
        let tag = self.tag()?;
        let recipient = matches!(cmd, Apply(_) | Restart | Confirm { .. } | Load);
        let token = recipient.then(|| tag.token.clone());
        if matches!(cmd, Apply(Action::SkipRead)) {
            self.skipping.get_or_insert_with(|| tag.token.clone());
        } else {
            self.skipping = None;
        }
        self.bridge.lamp = None;
        self.bridge.request = Some(Request {
            cmd,
            tag,
            frame: ctx.cumulative_frame_nr(),
            root: ctx.clone(),
            layout: Layout::new(ctx, self.bridge.settings),
            focus: ctx.memory(|mem| mem.focused()),
            recipient,
            revoked: false,
        });
        Ok(token)
    }
    pub(in crate::dialogue) fn profile_revoke(&mut self) {
        if let Some(req) = self.bridge.request.as_mut() {
            req.revoked = true
        }
    }
    pub(in crate::dialogue) fn profile_exit(&mut self) {
        if self.profile.is_some() {
            self.closing = true;
            self.profile_revoke();
        }
    }
    pub(in crate::dialogue) fn take_lamp(&mut self) -> bool {
        let Some(tag) = self.bridge.lamp.take() else {
            return false;
        };
        !self.blocked()
            && matches!(self.slot, Slot::Idle)
            && self.tag().as_ref() == Ok(&tag)
            && tag.access.n == 1
            && self
                .profile
                .as_ref()
                .is_some_and(|v| v.version == tag.access.v && v.lit && v.node == "E1")
    }
    fn show(&mut self, phase: ProfilePhase, message: &str) {
        if let Some(view) = &mut self.profile {
            view.phase = phase;
            view.message = message.to_owned();
            view.epoch = view.epoch.saturating_add(1);
        }
    }
    fn reject(&mut self, request: &Request, message: &str) {
        if self.tag().as_ref() != Ok(&request.tag) || !matches!(self.slot, Slot::Idle) {
            return;
        }
        self.skipping = None;
        if request.recipient {
            self.ready(request.tag.token.clone(), Reply::Reject(message.into()));
        } else if let Some(view) = &self.profile {
            self.show(view.phase.clone(), message);
        }
    }
}

struct Plan {
    tag: Tag,
    post: Ticket,
    new: State,
    commit: Option<Commit>,
    quiet: bool,
    checked: bool,
}
struct Game {
    access: Binding,
    authority: Arc<Chapter>,
    lease: Arc<store::Lease>,
    store: Option<Box<Store>>,
    stable: Ticket,
    choosing: bool,
    current: State,
    plan: Option<Plan>,
    preview: Option<(Tag, Vec<u8>)>,
}
impl Game {
    fn access(&self) -> Access {
        Access {
            open: self.access.clone(),
            player: self.current.player,
            generation: self.current.generation,
            v: self.current.v,
            n: self.current.n,
        }
    }
    fn valid(&self, h: &Host, m: &StoryMailbox, tag: &Tag) -> bool {
        self.access() == tag.access
            && m.tag().as_ref() == Ok(tag)
            && self.stable == m.ticket
            && Arc::ptr_eq(&self.authority, &h.chapter)
            && h.local.is_none()
            && h.slot.is_none()
            && m.profile
                .as_ref()
                .is_some_and(|v| v.version == self.current.v)
            && !m.external
            && m.local.is_none()
    }
}
pub(super) fn stable_choice(world: &World) -> Option<bool> {
    world.resources.get::<Game>().map(|g| g.choosing)
}
// cumulative_frame_nr 在帧结束时就递增，而 raw 此时仍是旧事件。
// 仅允许在根窗口当前首遍内读取它，避免独立 App::frame 冒充下一遍。
#[derive(Default)]
struct RootPass(bool);
impl egui::Plugin for RootPass {
    fn debug_name(&self) -> &'static str {
        "profile-root-pass"
    }
    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        self.0 =
            ui.ctx().viewport_id() == egui::ViewportId::ROOT && ui.ctx().current_pass_index() == 0;
    }
    fn on_end_pass(&mut self, _: &mut egui::Ui) {
        self.0 = false;
    }
}
fn interrupted(world: &World, ctx: &Context) -> bool {
    !ctx.plugin_or_default::<RootPass>().lock().0
        || !world.resources.expect::<Input>().focused()
        || world
            .resources
            .expect::<SimulationControl>()
            .clock_reset_applied()
        || ctx.input(|i| {
            !i.focused
                || i.raw
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
        })
}
fn settings(world: &World) -> Option<(f32, f32)> {
    world
        .resources
        .get::<DialogueUi>()
        .map(|ui| (ui.settings.font_size, ui.settings.width))
}
fn interrupt(world: &mut World) {
    if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
        m.profile_revoke();
        m.bridge.lamp = None;
    }
    if let Some(plan) = world
        .resources
        .get_mut::<Game>()
        .and_then(|g| g.plan.as_mut())
    {
        plan.quiet = true;
    }
}
pub(super) fn cover(world: &mut World, covered: bool) {
    if world.resources.contains::<Game>() {
        interrupt(world);
        if !covered && let Some(worker) = world.resources.get::<Worker>() {
            worker.root.request_repaint();
        }
    }
}
pub(super) fn close(world: &mut World) {
    if world.resources.remove::<Worker>().is_some() {
        world.resources.remove::<Game>();
        if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
            m.bridge = Bridge::default();
            m.closing = true;
        }
    }
}
fn capture(world: &mut World, ctx: &Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    if world.resources.expect::<AppExit>().requested
        || ctx.input(|i| i.viewport().close_requested())
    {
        close(world);
        return;
    }
    if interrupted(world, ctx) {
        interrupt(world)
    }
    let config = settings(world);
    if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
        m.bridge.settings = config;
    }
}
pub(super) fn schedule(world: &mut World, ctx: &Context) {
    let Some(worker) = world.resources.get::<Worker>() else {
        return;
    };
    let m = world.resources.get::<StoryMailbox>();
    if m.is_some_and(|m| m.closing) {
        world.resources.expect_mut::<AppExit>().requested = true;
        close(world);
        ctx.request_repaint();
    } else if !startup::covered(world)
        && m.is_none_or(|m| !m.blocked())
        && ctx.input(|i| i.focused)
        && (worker.ready()
            || startup::creating(world)
            || m.is_some_and(|m| m.bridge.request.is_some()))
    {
        ctx.request_repaint();
    }
}
pub(super) fn update(world: &mut World) -> bool {
    let Some(m) = world.resources.get::<StoryMailbox>() else {
        return false;
    };
    if m.profile.is_none() {
        return false;
    }
    if m.closing
        || world.resources.expect::<AppExit>().requested
        || world
            .resources
            .get::<Worker>()
            .is_none_or(|w| w.root.input(|i| i.viewport().close_requested()))
    {
        world.resources.expect_mut::<AppExit>().requested = true;
        close(world);
        return true;
    }
    let mut m = world.resources.remove::<StoryMailbox>().expect("阅读资料");
    // FieldScene 同帧稍后执行。收回执或取消面板时，本批输入仍属于旧模态。
    m.bridge.was_modal = false;
    m.bridge.was_modal = m.profile_blocking();
    // 上个外帧未呈现的首获凭据不跨帧延期。
    m.bridge.lamp = None;
    let request = m.bridge.request.take();
    let ctx = world.resources.expect::<Worker>().root.clone();
    m.bridge.settings = settings(world);
    let pause = m.blocked() || interrupted(world, &ctx);
    if let Some(req) = &request
        && (pause || !req.valid(&ctx, &m))
    {
        let message = if matches!(req.cmd, ProfileCmd::Confirm { .. }) {
            "已取消确认"
        } else {
            "操作已取消"
        };
        m.reject(req, message);
    } else if pause {
        // 有效结果保留在工作线程的单槽中，恢复时再收。
    } else {
        let mut game = world.resources.remove::<Game>().expect("持锁资料");
        let mut worker = world.resources.remove::<Worker>().expect("资料线程");
        let host = world.resources.expect_mut::<Host>();
        let result = if let Some(req) = request {
            game.accept(host, &mut m, &mut worker, req)
        } else if let Some(result) = worker.poll() {
            result.and_then(|delivery| game.receive(host, &mut m, delivery))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            m.show(ProfilePhase::Stopped, startup::diagnostic(error));
            m.skipping = None;
            m.bridge.lamp = None;
        }
        world.resources.insert(game);
        world.resources.insert(worker);
    }
    world.resources.insert(m);
    if pause {
        interrupt(world)
    }
    true
}
#[cfg(test)]
pub(in crate::dialogue) fn wait_worker(world: &mut World) {
    world.resources.expect_mut::<Worker>().wait();
}
fn s5() -> ReadKey {
    ReadKey {
        work: "fog".into(),
        chapter: "river".into(),
        line: "S5".into(),
        language: "zh".into(),
        revision: "r1".into(),
        variant: String::new(),
    }
}
