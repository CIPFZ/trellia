//! UC-85。控制本地单槽。场景 Update 独占会话，工作线程只收到其不可变副本。
use super::{
    store::{Error, Listing, Permit, Store},
    *,
};
use std::path::Path;
use trellia::egui::Context;
mod job;
use job::{Job, Output, Work};

pub(super) const MESSAGES: &str = "保存未能确认，请核对第代。未保存请打开读档刷新存档目录只读容量已满请更换专用目录已保存于损坏或不可用临时文件未清理异常保存已取消读档已取消操作未完成尚无存档已恢复正在发布请等待存档任务仍在结束读取失败目录已变化阅读未完成请重新操作请选择结局0123456789SCE另一实例本次访问只读失联确认过期临时件空孤立同物未知·启动指定";

pub(super) fn attach_local(app: &mut App, path: &Path) -> Result<(), String> {
    let resources = &mut app.world_mut().resources;
    let mailbox = resources
        .get_mut::<StoryMailbox>()
        .ok_or("host 缺少阅读界面")?;
    if mailbox.external || mailbox.local.is_some() || mailbox.profile.is_some() {
        return Err("host 仅内置章可启用本地存档".into());
    }
    let (store, listing) =
        Store::open(path).map_err(|error| format!("slot 无法使用本地存档目录（{error}）"))?;
    mailbox.local = Some(LocalView::new(&listing));
    let host = resources.get_mut::<Host>().ok_or("host 缺少阅读会话")?;
    host.local = Some(Disk {
        store,
        listing,
        slot: Binding::new(),
        seq: 0,
        root: None,
        job: None,
        pending: None,
    });
    Ok(())
}

pub(super) fn close(world: &mut World) {
    if let Some(m) = world.resources.get_mut::<StoryMailbox>()
        && m.local.is_some()
    {
        m.closing = true;
        m.local_request = None;
        if let Some(host) = world.resources.get_mut::<Host>() {
            host.local = None;
        }
    }
}

pub(super) fn capture(world: &mut World, ctx: &Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    if world.resources.expect::<AppExit>().requested
        || ctx.input(|i| i.viewport().close_requested())
    {
        close(world);
    } else if let Some(d) = world
        .resources
        .get_mut::<Host>()
        .and_then(|host| host.local.as_mut())
    {
        d.root.get_or_insert_with(|| Arc::new(ctx.clone()));
    }
}

impl StoryMailbox {
    pub(in crate::dialogue) fn modal(&self) -> bool {
        self.profile_blocking()
            || self
                .local
                .as_ref()
                .is_some_and(|s| s.phase != LocalPhase::Idle)
            || self.local_request.is_some()
    }
    pub(in crate::dialogue) fn local_action(&mut self, action: LocalAction) -> bool {
        use LocalAction::*;
        let Some(view) = &self.local else {
            return false;
        };
        if self.blocked() || self.external {
            return false;
        }
        if let Some(prior) = self.local_request
            && !(prior == Save && action == List)
        {
            return false;
        }
        let valid = match (&view.phase, action) {
            (LocalPhase::Idle, Save) => view.writable && !matches!(self.slot, Slot::Ready { .. }),
            (LocalPhase::Idle | LocalPhase::List, List) => matches!(self.slot, Slot::Idle),
            (LocalPhase::List, Select(g)) => view.generations.contains(&g),
            (LocalPhase::Preview { .. }, Confirm) => true,
            (LocalPhase::Plan { .. }, Publish) => view.writable && matches!(self.slot, Slot::Idle),
            (
                LocalPhase::Busy
                | LocalPhase::List
                | LocalPhase::Preview { .. }
                | LocalPhase::Plan { .. },
                Cancel,
            ) => true,
            _ => false,
        };
        if valid {
            self.local_request = Some(action);
            self.skipping = None;
        }
        valid
    }
}
impl LocalView {
    fn new(listing: &Listing) -> Self {
        let mut message = listing.temporary_summary().unwrap_or_default();
        let issue = if listing.full {
            "容量已满，请更换专用目录"
        } else if !listing.writable {
            "存档目录只读"
        } else {
            ""
        };
        if !message.is_empty() && !issue.is_empty() {
            message.push('\n');
        }
        message.push_str(issue);
        Self {
            phase: LocalPhase::Idle,
            generations: listing.generations.clone(),
            writable: listing.writable,
            message,
            epoch: 0,
        }
    }
    fn show(&mut self, phase: LocalPhase, message: impl Into<String>) {
        self.epoch = self.epoch.wrapping_add(1);
        self.phase = phase;
        self.message = message.into();
    }
}
#[derive(Clone)]
struct Stamp {
    token: Token,
    seq: u64,
    slot: Binding,
    chapter: Arc<Chapter>,
    action: LocalAction,
}
pub(super) struct Disk {
    store: Store,
    listing: Listing,
    slot: Binding,
    seq: u64,
    root: Option<Arc<Context>>,
    job: Option<Job>,
    pending: Option<(Stamp, Box<Snapshot>)>,
}
impl Disk {
    #[cfg(test)]
    pub(in crate::dialogue::story_host) fn join(&mut self) {
        if let Some(job) = self.job.as_mut() {
            job.join();
        }
    }
    fn current(
        &self,
        stamp: &Stamp,
        m: &StoryMailbox,
        chapter: &Arc<Chapter>,
        session: &Session,
    ) -> bool {
        stamp.token.binding == m.binding
            && stamp.token.attempt == m.attempt
            && stamp.token.ticket == m.ticket
            && m.ticket == session.view().ticket()
            && stamp.seq == self.seq
            && stamp.slot == self.slot
            && Arc::ptr_eq(chapter, &stamp.chapter)
    }

    pub(super) fn step(
        &mut self,
        m: &mut StoryMailbox,
        chapter: &Arc<Chapter>,
        session: &mut Session,
        outbox: &mut Vec<Notice>,
    ) {
        let Some(mut view) = m.local.take() else {
            return;
        };
        let was_busy = self.job.is_some();
        if let Some(action) = m.local_request.take() {
            match action {
                LocalAction::Cancel => self.cancel(&mut view),
                LocalAction::Confirm => self.confirm(&mut view, m, chapter, session, outbox),
                _ if self.job.is_some() => view.show(LocalPhase::Idle, "存档任务仍在结束"),
                LocalAction::Save if matches!(&m.slot,Slot::Ready{reply,..} if matches!(reply.as_ref(), Reply::Reject(_))) =>
                {
                    view.show(LocalPhase::Idle, "阅读未完成，请重新操作");
                }
                _ => self.start(action, &mut view, m, chapter, session),
            }
        }
        if was_busy
            && let Some(result) = self.job.as_mut().and_then(Job::poll)
            && let Some(current) = self.job.take()
        {
            if current.cancelled {
                match result {
                    Err(e @ (Error::Cleanup | Error::Disconnected)) => {
                        self.failed(current.stamp.action, e, &mut view)
                    }
                    _ if matches!(
                        current.stamp.action,
                        LocalAction::Save | LocalAction::Publish
                    ) =>
                    {
                        view.show(LocalPhase::Idle, "保存已取消")
                    }
                    _ => view.show(LocalPhase::Idle, "读档已取消"),
                }
            } else if self.current(&current.stamp, m, chapter, session) {
                self.deliver(&current.stamp, result, &mut view, session);
            } else {
                view.show(LocalPhase::Idle, "操作未完成");
            }
        }
        view.writable &= !self.store.disabled();
        m.local = Some(view);
    }
    fn start(
        &mut self,
        action: LocalAction,
        view: &mut LocalView,
        m: &StoryMailbox,
        chapter: &Arc<Chapter>,
        session: &Session,
    ) {
        let work = match action {
            LocalAction::Save => Work::Review(Box::new(session.snapshot()), self.listing.clone()),
            LocalAction::Publish => {
                let Some((stamp, snapshot)) = self.pending.take() else {
                    view.show(LocalPhase::Idle, "确认已过期");
                    return;
                };
                if stamp.action != LocalAction::Save
                    || !self.current(&stamp, m, chapter, session)
                    || !matches!(&view.phase, LocalPhase::Plan { generation, node, .. }
                        if Some(*generation) == self.listing.head().checked_add(1) && node == session.view().point().node())
                {
                    view.show(LocalPhase::Idle, "确认已过期");
                    return;
                }
                Work::Save(snapshot, self.listing.clone())
            }
            LocalAction::List => Work::List,
            LocalAction::Select(g) => Work::Select(g),
            _ => return,
        };
        let (Some(seq), Some(root)) = (self.seq.checked_add(1), &self.root) else {
            view.show(LocalPhase::Idle, "操作未完成");
            return;
        };
        self.seq = seq;
        let stamp = Stamp {
            token: Token {
                binding: m.binding.clone(),
                attempt: m.attempt,
                ticket: m.ticket.clone(),
            },
            slot: self.slot.clone(),
            seq,
            chapter: chapter.clone(),
            action,
        };
        match Job::launch(stamp, self.store.clone(), work, root) {
            Ok(job) => {
                self.job = Some(job);
                view.show(LocalPhase::Busy, "");
            }
            Err(_) => self.failed(action, Error::Unavailable, view),
        }
    }
    fn cancel(&mut self, view: &mut LocalView) {
        self.pending = None;
        if let Some(job) = self.job.as_mut() {
            if !job.permit.cancel() {
                view.show(LocalPhase::Busy, "正在发布，请等待");
                return;
            }
            job.cancelled = true;
            view.show(LocalPhase::Busy, "存档任务仍在结束");
        } else if matches!(view.phase, LocalPhase::Plan { .. }) {
            view.show(LocalPhase::Idle, "保存已取消");
        } else {
            view.show(LocalPhase::Idle, "读档已取消");
        }
    }
    fn deliver(
        &mut self,
        stamp: &Stamp,
        result: Result<Output, Error>,
        view: &mut LocalView,
        session: &Session,
    ) {
        let output = match result {
            Ok(o) => o,
            Err(error) => return self.failed(stamp.action, error, view),
        };
        match output {
            Output::Plan(snapshot) => {
                let Some(generation) = self.listing.head().checked_add(1) else {
                    return self.failed(stamp.action, Error::ReadOnly, view);
                };
                self.pending = Some((stamp.clone(), snapshot));
                view.show(
                    LocalPhase::Plan {
                        generation,
                        node: session.view().point().node().to_owned(),
                        remaining: self.listing.remaining(),
                    },
                    "本次启动指定目录",
                );
            }
            Output::List(listing) => {
                self.listing = listing;
                let updated = LocalView::new(&self.listing);
                view.generations = updated.generations;
                view.writable = updated.writable;
                let message = if view.generations.is_empty() && updated.message.is_empty() {
                    "尚无存档".into()
                } else {
                    updated.message
                };
                view.show(LocalPhase::List, message);
            }
            Output::Preview(snapshot, node, text) => {
                let LocalAction::Select(generation) = stamp.action else {
                    unreachable!()
                };
                self.pending = Some((stamp.clone(), snapshot));
                view.show(
                    LocalPhase::Preview {
                        generation,
                        node,
                        text,
                    },
                    "",
                );
            }
            Output::Saved(saved) => {
                let id = session.view().point().node();
                let mut message = format!("第 {} 代已保存于 {id}", saved.generation);
                if saved.temp_left {
                    message.push_str("，临时文件清理异常，本次访问只读");
                } else if saved.listing.full {
                    message.push_str("。容量已满，请更换专用目录");
                }
                self.listing = saved.listing;
                view.generations.clone_from(&self.listing.generations);
                view.writable = saved.writable;
                view.show(LocalPhase::Idle, message);
            }
        }
    }
    fn failed(&mut self, action: LocalAction, error: Error, view: &mut LocalView) {
        use LocalPhase::{Idle, List};
        match action {
            LocalAction::Select(g) => view.show(List, format!("第 {g} 代损坏或不可用")),
            LocalAction::Save | LocalAction::Publish => {
                view.writable = false;
                match error {
                    Error::Unconfirmed(_) | Error::UnconfirmedCleanup(_) => {
                        self.store.disable();
                        view.show(Idle, error.to_string());
                    }
                    Error::Conflict => view.show(Idle, "未保存，目录已变化，请打开读档刷新"),
                    Error::Busy => view.show(Idle, "未保存，另一实例正在保存，请打开读档刷新"),
                    Error::ReadOnly => view.show(Idle, "未保存，存档目录只读"),
                    Error::Cleanup => view.show(Idle, "未保存，临时文件清理异常，本次访问只读"),
                    Error::Disconnected => {
                        self.store.disable();
                        view.show(Idle, "未保存，存档任务失联，本次访问只读");
                    }
                    _ => view.show(Idle, "未保存，请打开读档刷新"),
                }
            }
            _ => {
                view.writable = false;
                view.show(Idle, "读取失败，请刷新");
            }
        }
    }
    fn confirm(
        &mut self,
        view: &mut LocalView,
        m: &mut StoryMailbox,
        chapter: &Arc<Chapter>,
        session: &mut Session,
        outbox: &mut Vec<Notice>,
    ) {
        let Some((stamp, snapshot)) = self.pending.take() else {
            view.show(LocalPhase::Idle, "操作未完成");
            return;
        };
        if let LocalPhase::Preview { generation, .. } = view.phase
            && stamp.action == LocalAction::Select(generation)
            && self.current(&stamp, m, chapter, session)
            && session.restore(&stamp.token.ticket, &snapshot).is_ok()
        {
            outbox.clear();
            m.binding = Binding::new();
            m.ticket = session.view().ticket();
            m.attempt = 0;
            m.slot = Slot::Ready {
                recipient: None,
                target: m.binding.clone(),
                reply: Box::new(Reply::Sync(story_ui::project(session.view()))),
            };
            view.show(LocalPhase::Idle, format!("已恢复第 {generation} 代"));
        } else {
            view.show(LocalPhase::Idle, "操作未完成");
        }
    }
}

#[cfg(test)]
impl Disk {
    // 只丢弃已确认的回执，保留已发布的真实代和许可，以验证失联语义。
    pub(super) fn lose_receipt(&mut self) {
        self.join();
        let job = self.job.as_mut().unwrap();
        assert!(matches!(job.poll(), Some(Ok(Output::Saved(_)))));
        assert!(job.permit.publishing().is_some());
    }
}
