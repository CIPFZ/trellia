//! UC-86。候选会话在后台写入期间不可查询。只有核实成功才能合并输出。
use super::*;
pub(super) const MESSAGES: &str = "操作未完成操作已取消没有可跳过的已读对白请确认结束结局请选择书签已保存尚无书签保存中正在核对保存结果尚未核实。未保存，临时回溯点会重置。已恢复上次进度";
pub(super) fn resume(chapter: &Arc<Chapter>, bytes: &[u8]) -> Result<Session, Error> {
    let snap = Snapshot::decode(chapter, bytes).map_err(|_| Error::Invalid)?;
    Session::resume(chapter.clone(), &snap).map_err(|_| Error::Invalid)
}
pub(super) fn skip_seen(seen: &BTreeSet<ReadKey>) -> BTreeSet<ReadKey> {
    let mut filtered = seen.clone();
    filtered.remove(&s5());
    filtered
}
fn bytes(h: &Host) -> Result<Vec<u8>, Error> {
    h.session.snapshot().encode().map_err(|_| Error::Invalid)
}
impl Game {
    pub(super) fn project(&mut self, m: &mut StoryMailbox, view: View<'_>) {
        m.bridge.access = Some(self.access());
        m.ticket = view.ticket();
        self.stable = m.ticket.clone();
        self.choosing = view.point().options().next().is_some();
        m.profile = Some(ProfileView {
            node: view.point().node().into(),
            lit: self.current.n > 0,
            bookmark: self.current.bookmark.is_some(),
            version: self.current.v,
            phase: ProfilePhase::Idle,
            message: String::new(),
            epoch: m.profile.as_ref().map_or(1, |v| v.epoch.saturating_add(1)),
        });
    }
    fn enqueue(
        &mut self,
        m: &mut StoryMailbox,
        worker: &mut Worker,
        check: bool,
    ) -> Result<(), Error> {
        let plan = self.plan.as_ref().ok_or(Error::Conflict)?;
        let store = self.store.take().ok_or(Error::Conflict)?;
        let tx = Box::new(Transfer {
            store,
            tag: plan.tag.clone(),
            old: self.current.clone(),
            new: plan.new.clone(),
        });
        if check {
            worker.send(Job::Check(tx), None)?;
        } else {
            worker.send(Job::Publish(tx), Some(Permit::new(&self.lease)))?;
        }
        m.show(
            ProfilePhase::Busy,
            if check { "正在核对" } else { "保存中" },
        );
        Ok(())
    }
    fn recover(
        &mut self,
        h: &mut Host,
        m: &mut StoryMailbox,
        w: &mut Worker,
        r: Request,
    ) -> Result<(), Error> {
        let plan = self.plan.as_mut().ok_or(Error::Conflict)?;
        if plan.post != h.session.view().ticket()
            || bytes(h)? != plan.new.current
            || plan.tag.token.attempt >= r.tag.token.attempt
            || plan.tag.token.binding != r.tag.token.binding
            || plan.tag.token.ticket != r.tag.token.ticket
            || plan.tag.access != r.tag.access
        {
            return Err(Error::Conflict);
        }
        match r.cmd {
            ProfileCmd::Reset => {
                h.session = resume(&h.chapter, &self.current.current)?;
                h.outbox.clear();
                self.plan = None;
                m.binding = Binding::new();
                self.project(m, h.session.view());
                m.show(ProfilePhase::Idle, "已恢复上次进度");
                m.slot = Slot::Ready {
                    recipient: None,
                    target: m.binding.clone(),
                    reply: Box::new(Reply::Sync(story_ui::project(h.session.view()))),
                };
                Ok(())
            }
            ProfileCmd::Check => {
                plan.tag = r.tag;
                plan.quiet = true;
                plan.checked = true;
                self.enqueue(m, w, true)
            }
            _ => Err(Error::Conflict),
        }
    }
    pub(super) fn accept(
        &mut self,
        h: &mut Host,
        m: &mut StoryMailbox,
        w: &mut Worker,
        r: Request,
    ) -> Result<(), Error> {
        use ProfileCmd::*;
        if !self.valid(h, m, &r.tag) {
            m.reject(&r, "操作已取消");
            return Ok(());
        }
        if self.plan.is_some() {
            return self.recover(h, m, w, r);
        }
        if h.session.view().ticket() != r.tag.token.ticket || bytes(h)? != self.current.current {
            return Err(Error::Conflict);
        }
        let (kind, commit) = match &r.cmd {
            Cancel => {
                self.preview = None;
                m.show(ProfilePhase::Idle, "");
                return Ok(());
            }
            Preview => {
                let Some(saved) = self.current.bookmark.clone() else {
                    m.reject(&r, "尚无书签");
                    return Ok(());
                };
                let session = resume(&h.chapter, &saved)?;
                let p = session.view().point();
                let text = if p.is_end() {
                    "结局"
                } else if p.options().next().is_some() {
                    "请选择"
                } else {
                    p.text().ok_or(Error::Invalid)?
                };
                self.preview = Some((r.tag, saved));
                m.show(
                    ProfilePhase::Preview {
                        node: p.node().into(),
                        text: text.into(),
                        source: self.current.bookmark_v,
                    },
                    "",
                );
                return Ok(());
            }
            Save if self.current.bookmark.is_some() => {
                m.show(ProfilePhase::Overwrite, "");
                return Ok(());
            }
            Save | Overwrite => (Kind::Save, None),
            Load => {
                let (prior, saved) = self.preview.take().ok_or(Error::Conflict)?;
                if prior.access != r.tag.access
                    || prior.token.ticket != r.tag.token.ticket
                    || prior.token.binding != r.tag.token.binding
                    || self.current.bookmark.as_ref() != Some(&saved)
                {
                    return Err(Error::Conflict);
                }
                let snap = Snapshot::decode(&h.chapter, &saved).map_err(|_| Error::Invalid)?;
                let c = h
                    .session
                    .restore(&prior.token.ticket, &snap)
                    .map_err(|_| Error::Invalid)?;
                (Kind::Load, Some(c))
            }
            Restart => {
                let (new, c) = Session::start(h.chapter.clone()).map_err(|_| Error::Invalid)?;
                h.session = new;
                (Kind::Restart, Some(c))
            }
            Apply(_) | Confirm { .. } => {
                let old = h.session.view();
                let at_s5 = old.point().node() == "S5";
                let (action, kind) = match &r.cmd {
                    Confirm { .. }
                        if at_s5
                            && old
                                .point()
                                .advance()
                                .is_some_and(|p| p.is_end() && p.node() == "E1") =>
                    {
                        (Action::Advance, Kind::Confirm)
                    }
                    Apply(Action::Back(id)) => (Action::Back(id.clone()), Kind::Back),
                    Apply(action) if !at_s5 => (action.clone(), Kind::Step),
                    _ => {
                        m.reject(&r, "请确认结束");
                        return Ok(());
                    }
                };
                let filtered = skip_seen(&h.seen);
                let reading = Reading {
                    language: "zh",
                    variant: "",
                    seen: &filtered,
                };
                let ticket = &r.tag.token.ticket;
                let Ok(c) = h.session.apply(ticket, action, &reading) else {
                    m.reject(&r, "操作未完成");
                    return Ok(());
                };
                if c.stop == Stop::NoChange {
                    m.reject(&r, "没有可跳过的已读对白");
                    return Ok(());
                }
                let post = h.session.view();
                if kind == Kind::Confirm {
                    if post.ticket() == *ticket
                        || !post.point().is_end()
                        || post.point().node() != "E1"
                        || c.stop != Stop::End
                        || c.events != [Notice::Ending("E1".into())]
                        || c.read != Some(s5())
                    {
                        return Err(Error::Invalid);
                    }
                } else if kind == Kind::Step && post.point().node() == "E1" {
                    return Err(Error::Invalid);
                }
                (kind, Some(c))
            }
            Check | Reset => return Err(Error::Conflict),
        };
        let new = self.current.next(kind, bytes(h)?)?;
        self.plan = Some(Plan {
            tag: r.tag,
            post: h.session.view().ticket(),
            new,
            commit,
            quiet: false,
            checked: false,
        });
        self.enqueue(m, w, false)
    }
    pub(super) fn receive(
        &mut self,
        h: &mut Host,
        m: &mut StoryMailbox,
        delivery: Delivery,
    ) -> Result<(), Error> {
        let Delivery::Ack(tx, result) = delivery else {
            return Err(Error::Conflict);
        };
        let plan = self.plan.as_ref().ok_or(Error::Conflict)?;
        if !self.valid(h, m, &tx.tag)
            || plan.tag != tx.tag
            || self.current != tx.old
            || plan.new != tx.new
            || !Arc::ptr_eq(&self.lease, &tx.store.lease())
            || plan.post != h.session.view().ticket()
            || bytes(h)? != plan.new.current
        {
            return Err(Error::Conflict);
        }
        self.store = Some(tx.store);
        if let Err(error) = result
            && error != Error::Cleanup
        {
            m.skipping = None;
            if plan.commit.is_some() && !plan.checked {
                m.ready(plan.tag.token.clone(), Reply::Reject("操作未完成".into()));
            }
            match error {
                Error::Unknown => m.show(ProfilePhase::Unknown, "保存结果尚未核实"),
                Error::Failed if plan.commit.is_some() => {
                    m.show(ProfilePhase::Reset, "未保存，临时回溯点会重置。")
                }
                Error::Failed => {
                    self.plan = None;
                    m.show(ProfilePhase::Idle, "未保存")
                }
                _ => return Err(error),
            }
            return Ok(());
        }
        let plan = self.plan.take().ok_or(Error::Conflict)?;
        let lamp = !plan.quiet && plan.new.kind == Kind::Confirm && self.current.first == 0;
        self.current = plan.new;
        self.project(m, h.session.view());
        if let Some(c) = plan.commit {
            let rebound = matches!(self.current.kind, Kind::Back | Kind::Load | Kind::Restart);
            if rebound {
                m.binding = Binding::new();
                h.outbox.clear();
            }
            if c.stop != Stop::Budget {
                m.skipping = None;
            }
            h.seen.extend(c.read);
            if !plan.quiet {
                h.outbox.extend(c.events)
            }
            m.slot = Slot::Ready {
                recipient: (!plan.checked).then_some(plan.tag.token),
                target: m.binding.clone(),
                reply: Box::new(Reply::Commit {
                    display: story_ui::project(h.session.view()),
                    stop: c.stop,
                    rebound,
                }),
            };
        } else {
            m.show(ProfilePhase::Idle, "书签已保存")
        }
        if lamp {
            m.bridge.lamp = Some(m.tag().map_err(|_| Error::Conflict)?);
        }
        if result.is_err() {
            m.show(ProfilePhase::Stopped, startup::diagnostic(Error::Cleanup))
        }
        Ok(())
    }
}
