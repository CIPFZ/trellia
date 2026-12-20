//! UC-83、UC-84、UC-85、UC-86。示例内唯一会话、进度与有序交接。只有场景 Update 推进故事。
use std::{collections::BTreeSet, sync::Arc};

use super::{
    BodyFont, DialogueConfig, Field, FieldScene, FontSource, KeyboardPolicy, LOGICAL, ReadingScene,
    RepaintPolicy,
    widget::{
        DialogueUi, Mailbox, Settings,
        story_ui::{self, Display},
    },
};
use trellia::{
    assets::AudioKind,
    prelude::*,
    scene::add_ui_hook,
    story::{
        Action, Chapter, Commit, Event as Notice, ReadKey, Reading, Session, Snapshot, Stop,
        Ticket, View,
    },
};

mod admission;
mod local;
pub(super) mod profile;
pub use profile::build_game_profile_app;
pub(super) use profile::{ProfileCmd, ProfilePhase, ProfileView};
mod store;
use local::{Disk, attach_local};
#[cfg(test)]
mod tests;

const FOG: &[u8] = include_bytes!("../../../../crates/trellia-story/examples/fog.ron");

/// 用内置《雾里的回信》创建阅读示例，进度槽只在该窗口存活期间有效。对应 UC-83。
///
/// # Errors
/// 内置章节校验、字体预检或会话初始化失败时返回诊断，窗口尚未创建。
pub fn build_story_app(
    font: FontSource,
    freeze: bool,
    keyboard: KeyboardPolicy,
) -> Result<App, String> {
    build_story_app_with(font, freeze, keyboard, Launch::Embedded)
}

/// 阅读示例互斥的章节和进度槽来源。对应 UC-84、UC-85。
pub enum Launch {
    /// 内置《雾里的回信》，与 [`build_story_app`] 等价。对应 UC-83。
    Embedded,
    /// 试读已编译的独立章节，宿主仍须检查全部文案。对应 UC-84。
    Preview(Arc<Chapter>),
    /// 内置章的本地手动槽。仅接受用户指定的已有专用目录绝对路径。对应 UC-85。
    Local(std::path::PathBuf),
}

impl Launch {
    fn prepare(self) -> Result<(Arc<Chapter>, bool), String> {
        match self {
            Self::Embedded | Self::Local(_) => Ok((
                Arc::new(Chapter::from_ron(FOG).map_err(|e| e.to_string())?),
                false,
            )),
            Self::Preview(chapter) => {
                admission::admit(&chapter)?;
                Ok((chapter, true))
            }
        }
    }
}

/// 新建独立的阅读示例。仅本地槽在启动时检查目录，始终从开篇开始。对应 UC-84、UC-85。
///
/// # Errors
/// 目录、章节、显示限额、字体预检或会话初始化失败时，返回启动诊断。
pub fn build_story_app_with(
    font: FontSource,
    freeze: bool,
    keyboard: KeyboardPolicy,
    launch: Launch,
) -> Result<App, String> {
    let dir = match &launch {
        Launch::Local(path) => Some(path.clone()),
        _ => None,
    };
    let (chapter, external) = launch.prepare()?;
    let mut required = String::from(story_ui::UI_TEXT);
    required.push_str("背景点击模拟步游戏按键旁白没有可跳过的已读对白没有保存的进度已停止跳过操作仍在等待阅读请求已达上限");
    if dir.is_some() {
        required.push_str(story_ui::LOCAL_TEXT);
        required.push_str(local::MESSAGES);
    }
    let font = if external {
        required.push_str("剧情试读进度仅本次有效已保存操作未完成0123456789");
        admission::font(&chapter, font, required)?
    } else {
        for text in chapter.display_texts() {
            required.push_str(text);
        }
        BodyFont::load(font, &required).map_err(|e| e.to_string())?
    };
    let mut app = assemble_mode(
        chapter,
        DialogueConfig {
            font: Some(font),
            freeze,
            keyboard,
        },
        external,
    )?;
    if let Some(path) = dir {
        attach_local(&mut app, &path)?;
    }
    Ok(app)
}

fn assemble_mode(
    chapter: Arc<Chapter>,
    config: DialogueConfig,
    external: bool,
) -> Result<App, String> {
    let mut app = assemble(chapter, config)?;
    app.world_mut()
        .resources
        .get_mut::<StoryMailbox>()
        .ok_or("host 初始化阅读界面失败")?
        .external = external;
    Ok(app)
}

pub(super) fn assemble(chapter: Arc<Chapter>, config: DialogueConfig) -> Result<App, String> {
    assemble_layer(chapter, config, false)
}

fn assemble_layer(
    chapter: Arc<Chapter>,
    config: DialogueConfig,
    block_updates: bool,
) -> Result<App, String> {
    let (session, entry) = Session::start(chapter.clone()).map_err(|err| err.to_string())?;
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(LOGICAL))
        .add_plugin(AudioPlugin)
        .insert_resource(Field::default())
        .insert_resource(RepaintPolicy::WhenFrozen)
        .insert_resource(StoryMailbox::new(session.view(), config.keyboard))
        .insert_resource(Mailbox::default())
        .insert_resource(DialogueUi::new(
            config.font,
            Settings::default(),
            config.keyboard,
        ));
    let bell = app
        .world_mut()
        .resources
        .expect_mut::<Assets<AudioClip>>()
        .add(AudioBytes {
            bytes: Arc::from(include_bytes!("../../../../assets/demo/blip.ogg").as_slice()),
            kind: AudioKind::Ogg,
        });
    app.insert_resource(Host {
        local: None,
        chapter,
        session,
        seen: BTreeSet::new(),
        slot: None,
        bell,
        outbox: entry.events,
    });
    add_ui_hook(&mut app, local::capture);
    add_ui_hook(&mut app, story_ui::capture);
    app.add_plugin(ScenePlugin::new(FieldScene))
        .add_system(Stage::Render, dispatch);
    add_ui_hook(&mut app, schedule);
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(ReadingScene {
            freeze: config.freeze,
            block_updates,
        });
    Ok(app)
}

// 旧控件可能仍持有票据。同一次会话的 UI 重建也要撤销原绑定。
#[derive(Clone, Debug)]
struct Binding(Arc<()>);
impl Binding {
    fn new() -> Self {
        Self(Arc::new(()))
    }
}
impl PartialEq for Binding {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Binding {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Token {
    binding: Binding,
    ticket: Ticket,
    attempt: u64,
}

pub(super) enum Op {
    Apply(Action),
    Restore,
    Restart,
}

pub(super) enum Reply {
    Sync(Display),
    Commit {
        display: Display,
        stop: Stop,
        rebound: bool,
    },
    Reject(String),
}

// 单槽移交。回执保留原收件人和提交后绑定，不能用新票据查旧请求。
enum Slot {
    Idle,
    Request(Token, Op),
    Ready {
        recipient: Option<Token>,
        target: Binding,
        reply: Box<Reply>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LocalPhase {
    Idle,
    Busy,
    List,
    Plan {
        generation: u64,
        node: String,
        remaining: (usize, usize),
    },
    Preview {
        generation: u64,
        node: String,
        text: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LocalView {
    pub(super) phase: LocalPhase,
    pub(super) generations: Vec<u64>,
    pub(super) writable: bool,
    pub(super) message: String,
    pub(super) epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LocalAction {
    Save,
    Publish,
    List,
    Select(u64),
    Confirm,
    Cancel,
}

pub(super) struct StoryMailbox {
    pub(super) profile: Option<ProfileView>,
    pub(super) profile_modal: bool,
    bridge: profile::Bridge,
    pub(super) local: Option<LocalView>,
    pub(super) local_request: Option<LocalAction>,
    closing: bool,
    pub(super) external: bool,
    binding: Binding,
    ticket: Ticket,
    attempt: u64,
    slot: Slot,
    skipping: Option<Token>,
    save_requested: bool,
    covered: bool,
    exclusive: bool,
    pub(super) resumed: bool,
    pub(super) saved: Option<String>,
    pub(super) history: bool,
}

impl StoryMailbox {
    pub(super) fn new(view: View<'_>, keyboard: KeyboardPolicy) -> Self {
        let binding = Binding::new();
        Self {
            profile: None,
            profile_modal: false,
            bridge: profile::Bridge::default(),
            external: false,
            local: None,
            local_request: None,
            closing: false,
            binding: binding.clone(),
            ticket: view.ticket(),
            attempt: 0,
            slot: Slot::Ready {
                recipient: None,
                target: binding,
                reply: Box::new(Reply::Sync(story_ui::project(view))),
            },
            skipping: None,
            save_requested: false,
            covered: false,
            exclusive: keyboard == KeyboardPolicy::Exclusive,
            resumed: false,
            saved: None,
            history: false,
        }
    }
    pub(super) fn blocked(&self) -> bool {
        self.covered || self.closing
    }
    pub(super) fn blocks_field_keys(&self) -> bool {
        self.exclusive || self.modal()
    }
    pub(super) fn submit(&mut self, op: Op) -> Result<Token, String> {
        if self.profile.is_some()
            || self.blocked()
            || self.modal()
            || self.local_request.is_some()
            || (self.local.is_some() && matches!(op, Op::Restore))
            || !matches!(self.slot, Slot::Idle)
        {
            return Err("操作仍在等待".into());
        }
        let Some(next) = self.attempt.checked_add(1) else {
            self.skipping = None;
            return Err("阅读请求已达上限".into());
        };
        self.attempt = next;
        let key = Token {
            binding: self.binding.clone(),
            ticket: self.ticket.clone(),
            attempt: self.attempt,
        };
        if matches!(op, Op::Apply(Action::SkipRead)) {
            self.skipping.get_or_insert_with(|| key.clone());
        } else {
            self.skipping = None
        }
        self.slot = Slot::Request(key.clone(), op);
        Ok(key)
    }
    fn ready(&mut self, key: Token, reply: Reply) {
        self.slot = Slot::Ready {
            recipient: Some(key),
            target: self.binding.clone(),
            reply: Box::new(reply),
        };
    }
    pub(super) fn take(&mut self, pending: Option<&Token>) -> Option<Reply> {
        let Slot::Ready {
            recipient, target, ..
        } = &self.slot
        else {
            return None;
        };
        if self.blocked()
            || *target != self.binding
            || recipient.as_ref().is_some_and(|key| Some(key) != pending)
        {
            return None;
        }
        let Slot::Ready { reply, .. } = std::mem::replace(&mut self.slot, Slot::Idle) else {
            unreachable!()
        };
        Some(*reply)
    }
    pub(super) fn save(&mut self) {
        self.save_requested = self.local.is_none() && self.profile.is_none()
    }
    pub(super) fn skip(&self) -> Option<Token> {
        self.skipping.clone()
    }
    pub(super) fn cancel_skip(&mut self, run: &Token) {
        if self.skipping.as_ref() != Some(run) {
            return;
        }
        self.skipping = None;
        if self.profile.is_some() {
            self.profile_revoke();
        }
        if let Slot::Request(key, Op::Apply(Action::SkipRead)) = &self.slot {
            self.ready(key.clone(), Reply::Reject("已停止跳过".into()));
        }
    }
}

struct Host {
    local: Option<Disk>,
    chapter: Arc<Chapter>,
    session: Session,
    seen: BTreeSet<ReadKey>,
    slot: Option<Snapshot>,
    bell: Handle<AudioClip>,
    outbox: Vec<Notice>,
}

impl Host {
    fn execute(&mut self, key: &Token, op: Op) -> Result<Commit, String> {
        match op {
            Op::Apply(action) => self.session.apply(
                &key.ticket,
                action,
                &Reading {
                    language: "zh",
                    variant: "",
                    seen: &self.seen,
                },
            ),
            Op::Restore => self
                .session
                .restore(&key.ticket, self.slot.as_ref().ok_or("没有保存的进度")?),
            Op::Restart => Session::start(self.chapter.clone()).map(|(new, c)| {
                self.session = new;
                c
            }),
        }
        .map_err(|e| e.to_string())
    }
    fn consume(&mut self, m: &mut StoryMailbox) {
        if matches!(m.slot, Slot::Request(..)) {
            let Slot::Request(key, op) = std::mem::replace(&mut m.slot, Slot::Idle) else {
                unreachable!()
            };
            if key.binding != m.binding
                || key.attempt != m.attempt
                || key.ticket != self.session.view().ticket()
            {
                // 已经有更晚的权威位置，旧请求绝不换票重算。
                let mut fresh = StoryMailbox::new(
                    self.session.view(),
                    if m.exclusive {
                        KeyboardPolicy::Exclusive
                    } else {
                        KeyboardPolicy::Shared
                    },
                );
                fresh.external = m.external;
                fresh.local = m.local.take();
                fresh.saved = m.saved.take();
                *m = fresh;
                return;
            }
            let restart = matches!(op, Op::Restart);
            let reply = match self.execute(&key, op) {
                Err(message) => Reply::Reject(message),
                Ok(Commit {
                    stop: Stop::NoChange,
                    ..
                }) => Reply::Reject("没有可跳过的已读对白".into()),
                Ok(Commit { read, events, stop }) => {
                    let rebound = restart || matches!(stop, Stop::Back | Stop::Restored);
                    if rebound {
                        m.binding = Binding::new();
                        m.attempt = 0;
                        self.outbox.clear();
                    }
                    self.seen.extend(read);
                    self.outbox.extend(events);
                    let view = self.session.view();
                    m.ticket = view.ticket();
                    Reply::Commit {
                        display: story_ui::project(view),
                        stop,
                        rebound,
                    }
                }
            };
            if !matches!(
                reply,
                Reply::Commit {
                    stop: Stop::Budget,
                    ..
                }
            ) {
                m.skipping = None;
            }
            m.ready(key, reply);
        }
        if let Some(local) = self.local.as_mut() {
            local.step(m, &self.chapter, &mut self.session, &mut self.outbox);
        } else if std::mem::take(&mut m.save_requested) {
            self.slot = Some(self.session.snapshot());
            m.saved = Some(self.session.view().point().node().to_owned());
        }
    }
}

pub(super) fn choosing(world: &World) -> bool {
    if let Some(choice) = profile::stable_choice(world) {
        return choice;
    }
    world
        .resources
        .get::<Host>()
        .is_some_and(|host| host.session.view().point().options().next().is_some())
}

pub(super) fn update(world: &mut World) {
    if profile::update(world) {
        return;
    }
    if world.resources.expect::<AppExit>().requested {
        local::close(world);
        return;
    }
    if !world.resources.expect::<Input>().focused()
        || world.resources.expect::<StoryMailbox>().blocked()
    {
        return;
    }
    let Some(mut mailbox) = world.resources.remove::<StoryMailbox>() else {
        return;
    };
    world.resources.expect_mut::<Host>().consume(&mut mailbox);
    world.resources.insert(mailbox);
}

pub(super) fn cover(world: &mut World, covered: bool) {
    profile::cover(world, covered);
    if let Some(m) = world.resources.get_mut::<StoryMailbox>() {
        m.covered = covered;
        m.resumed |= !covered;
    }
}
pub(super) fn exit(world: &mut World) {
    profile::close(world);
    world.resources.remove::<Host>();
    world.resources.remove::<StoryMailbox>();
}

// 仅注册到正式示例。CommitScenes 后再取，移除阅读层就同时撤销其未投递事件。
fn dispatch(world: &mut World) {
    if world.resources.expect::<AppExit>().requested {
        return;
    }
    let Some(host) = world.resources.get_mut::<Host>() else {
        return;
    };
    let events = std::mem::take(&mut host.outbox);
    let bell = host.bell;
    if let Some(queue) = world.resources.get_mut::<AudioQueue>() {
        for event in events {
            if matches!(event, Notice::Cue(id) if id == "bell") {
                queue.play_sfx(bell)
            }
        }
    }
}
fn schedule(world: &mut World, ctx: &trellia::egui::Context) {
    profile::schedule(world, ctx);
    if let Some(m) = world.resources.get::<StoryMailbox>()
        && !m.blocked()
        && world.resources.expect::<Input>().focused()
        && (m.local_request.is_some() || m.save_requested || !matches!(m.slot, Slot::Idle))
    {
        ctx.request_repaint();
    }
}
