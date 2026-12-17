use super::{CheckpointId, Point, Session, Ticket};

/// 一次实际发生的基本转移。快进会展开为逐句记录。对应 UC-81。
#[derive(Debug, Clone, Copy)]
pub struct HistoryEntry<'a> {
    /// 转移前的等待点。对应 UC-81。
    pub from: Point<'a>,
    /// 选中的稳定选项 ID，确认对白时为空。对应 UC-81。
    pub choice: Option<&'a str>,
    /// 转移后的等待点。对应 UC-81。
    pub to: Point<'a>,
}

/// 当前阅读进度的借用视图。对应 UC-81。
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub(super) session: &'a Session,
}

impl<'a> View<'a> {
    /// 当前等待点。对应 UC-81。
    #[must_use]
    pub fn point(&self) -> Point<'a> {
        self.session.progress.point(&self.session.chapter)
    }

    /// 取得本次操作的票据，迟到事件应保留原票据。对应 UC-81。
    #[must_use]
    pub fn ticket(&self) -> Ticket {
        Ticket {
            owner: self.session.owner.clone(),
            current: self.session.progress.current,
            visit: self.visit(),
            sequence: self.sequence(),
        }
    }

    /// 从一开始的访问代次，同一点再次到达时也递增。对应 UC-81。
    #[must_use]
    pub fn visit(&self) -> u64 {
        self.session.progress.visit
    }

    /// 已成功改变进度的操作数，整批快进只计一次。对应 UC-81。
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.session.progress.sequence
    }

    /// 当前对白读完后是否进入选择，含经过自动节点的情形。对应 UC-81。
    #[must_use]
    pub fn leads_to_choice(&self) -> bool {
        self.point()
            .advance()
            .is_some_and(|p| p.options().next().is_some())
    }

    /// 展示历史是否已因预算裁掉前缀。对应 UC-81。
    #[must_use]
    pub fn truncated(&self) -> bool {
        self.session.progress.history.truncated()
    }

    /// 按从旧到新的次序查看保留的实际转移。对应 UC-81。
    pub fn history(&self) -> impl Iterator<Item = HistoryEntry<'a>> + use<'a> {
        let chapter = self.session.chapter.as_ref();
        self.session
            .progress
            .history
            .steps()
            .map(move |(from, choice, to)| {
                let from = Point {
                    chapter,
                    state: &chapter.states[from],
                };
                HistoryEntry {
                    from,
                    choice: choice.and_then(|slot| from.options().nth(slot).map(|(id, _)| id)),
                    to: Point {
                        chapter,
                        state: &chapter.states[to],
                    },
                }
            })
    }

    /// 按访问次序查看保留的检查点，最后一项为当前位置。对应 UC-81。
    pub fn checkpoints(&self) -> impl Iterator<Item = (CheckpointId, Point<'a>)> + use<'a> {
        let session = self.session;
        session.progress.history.marks().map(move |(visit, index)| {
            let id = CheckpointId {
                owner: session.owner.clone(),
                visit,
            };
            (
                id,
                Point {
                    chapter: &session.chapter,
                    state: &session.chapter.states[index],
                },
            )
        })
    }
}
