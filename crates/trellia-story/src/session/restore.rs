use super::{Commit, Fault, History, Owner, Progress, Session, Stop, Ticket, increment};
use crate::{Chapter, Snapshot};
use std::sync::Arc;

#[cfg(test)]
mod tests;

impl Session {
    /// 只读捕获当前等待点和有界展示历史，不保存票据、检查点或已读资料。对应 UC-82。
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot::capture(&self.chapter, self.progress.current, &self.progress.history)
    }

    /// 从快照静默新建会话，访问代次从 1 开始，提交序号为 0。对应 UC-82。
    ///
    /// # Errors
    /// 快照未通过所给章节的校验时返回 [Fault::InvalidSnapshot]。
    pub fn resume(chapter: Arc<Chapter>, saved: &Snapshot) -> Result<Self, Fault> {
        let progress = Progress::from_snapshot(&chapter, saved, 1, 0)?;
        Ok(Self {
            chapter,
            owner: Owner(Arc::new(())),
            progress,
        })
    }

    /// 核对票据后静默恢复，保留会话身份，仅在恢复位置建立新检查点。对应 UC-82。
    ///
    /// 成功时 [Commit::stop] 为 [Stop::Restored]，不产生已读键或事件。宿主应撤销旧回调和待播提示。
    ///
    /// # Errors
    /// 票据过期、快照与当前章节不符或计数溢出时返回 [Fault]，进度不变。
    pub fn restore(&mut self, ticket: &Ticket, saved: &Snapshot) -> Result<Commit, Fault> {
        if ticket != &self.view().ticket() {
            return Err(Fault::StaleTicket);
        }
        let visit = increment(self.progress.visit)?;
        let sequence = increment(self.progress.sequence)?;
        self.progress = Progress::from_snapshot(&self.chapter, saved, visit, sequence)?;
        Ok(Commit::silent(Stop::Restored))
    }
}

impl Progress {
    fn from_snapshot(
        chapter: &Chapter,
        saved: &Snapshot,
        visit: u64,
        sequence: u64,
    ) -> Result<Self, Fault> {
        let bound = saved.bind(chapter).map_err(|_| Fault::InvalidSnapshot)?;
        Ok(Self {
            current: bound.current,
            visit,
            sequence,
            history: History::restore(chapter, bound, visit),
        })
    }
}
