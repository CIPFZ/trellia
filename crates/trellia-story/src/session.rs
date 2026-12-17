//! UC-81、UC-82。按访问代次定位，整条操作成功后才替换进度。
use crate::{Chapter, Point, history::History};
use std::{collections::BTreeSet, fmt, sync::Arc};

mod restore;
mod view;
pub use view::{HistoryEntry, View};
#[cfg(test)]
mod tests;

const SKIP_LIMIT: usize = 8;

// 票据也持有这份分配。即使旧会话已销毁，只要票据还在，身份就不会被复用。
#[derive(Debug, Clone)]
struct Owner(Arc<()>);

impl PartialEq for Owner {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Owner {}

/// 绑定会话、等待点、访问代次和提交序号的操作票据。对应 UC-81。
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket {
    owner: Owner,
    current: usize,
    visit: u64,
    sequence: u64,
}

impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ticket")
            .field("visit", &self.visit)
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}

/// 一次具体访问的回溯标识。只在原会话仍保留该检查点时有效。对应 UC-81。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointId {
    owner: Owner,
    visit: u64,
}

/// 由宿主保存的已读标识。六个字段共同决定是否可跳过。对应 UC-81。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadKey {
    /// 作品标识。对应 UC-81。
    pub work: String,
    /// 章节标识。对应 UC-81。
    pub chapter: String,
    /// 对白标识。对应 UC-81。
    pub line: String,
    /// 实际阅读语言。对应 UC-81。
    pub language: String,
    /// 本句文本修订。对应 UC-81。
    pub revision: String,
    /// 由宿主区分的内容变体。对应 UC-81。
    pub variant: String,
}

/// 一次操作使用的只读资料。宿主应在下次操作前合并成功返回的已读键。对应 UC-81。
#[derive(Debug, Clone, Copy)]
pub struct Reading<'a> {
    /// 当前语言。对应 UC-81。
    pub language: &'a str,
    /// 当前内容变体。对应 UC-81。
    pub variant: &'a str,
    /// 已确认读完的对白集合。对应 UC-81。
    pub seen: &'a BTreeSet<ReadKey>,
}

/// 对当前票据发起的一次阅读操作。对应 UC-81。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// 确认读完当前整句。对应 UC-81。
    Advance,
    /// 按当前可用选项的稳定标识选择。对应 UC-81。
    Choose(String),
    /// 最多跨过八句已读对白，到选择处立即停下。对应 UC-81。
    SkipRead,
    /// 静默回到保留的检查点并截去未来分支。对应 UC-81。
    Back(CheckpointId),
}

/// 本次提交新产生的通知。是否播放提示由宿主决定。对应 UC-81。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 正常进入对白时的提示 ID。对应 UC-81。
    Cue(String),
    /// 新到达的结局 ID。对应 UC-81。
    Ending(String),
}

/// 阅读操作的停止原因。对应 UC-81、UC-82。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// 正常到达对白，含开篇。对应 UC-81。
    Advanced,
    /// 等待显式选择。对应 UC-81。
    Choice,
    /// 到达结局。对应 UC-81。
    End,
    /// 已回溯并更新访问代次。对应 UC-81。
    Back,
    /// 已静默恢复快照，原票据与检查点均失效。对应 UC-82。
    Restored,
    /// 快进后停在未读对白。对应 UC-81。
    Unread,
    /// 已越过八句，当前仍是已读对白。续批需要新请求。对应 UC-81。
    Budget,
    /// 快进起点不可跳过或已结束后重复确认，票据仍有效。对应 UC-81。
    NoChange,
}

/// 一次操作的返回值。持久内容通过新的视图查询。对应 UC-81、UC-82。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// 仅成功确认整句时返回该句的已读键。对应 UC-81。
    pub read: Option<ReadKey>,
    /// 只交付一次的有序通知。对应 UC-81。
    pub events: Vec<Event>,
    /// 本次停止原因。对应 UC-81。
    pub stop: Stop,
}

/// 阅读操作被拒绝的原因。拒绝时进度和票据均保持原值。对应 UC-81、UC-82。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// 不属于本会话或对应的访问、序号已改变。对应 UC-81。
    StaleTicket,
    /// 在错误的等待点推进或选择了不可用项。对应 UC-81。
    InvalidAction,
    /// 检查点不属于本会话或已失效。对应 UC-81。
    ExpiredCheckpoint,
    /// 访问代次或提交序号无法递增。对应 UC-81。
    Overflow,
    /// 快照无效或与当前章节不匹配。对应 UC-82。
    InvalidSnapshot,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::StaleTicket => "阅读票据已失效",
            Self::InvalidAction => "当前等待点不接受此操作",
            Self::ExpiredCheckpoint => "回溯点已失效",
            Self::InvalidSnapshot => "快照无效或与章节不匹配",
            Self::Overflow => "阅读计数已达上限",
        })
    }
}
impl std::error::Error for Fault {}

/// 一个章节的独立阅读实例。可以与其他实例共享章节。对应 UC-81、UC-82。
pub struct Session {
    chapter: Arc<Chapter>,
    owner: Owner,
    progress: Progress,
}

// 仅复制有界进度，章节和宿主资料在整个操作期间只读。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Progress {
    current: usize,
    visit: u64,
    sequence: u64,
    history: History,
}

impl Session {
    /// 建立新身份和首个检查点，交付入口提示或结局。对应 UC-81。
    ///
    /// # Errors
    /// 本版本的章节接纳已保证入口有效，启动时不会返回错误。
    pub fn start(chapter: Arc<Chapter>) -> Result<(Self, Commit), Fault> {
        let initial = Commit::arrival(chapter.entry(), false);
        let progress = Progress {
            current: 0,
            visit: 1,
            sequence: 0,
            history: History::new(&chapter, 1),
        };
        Ok((
            Self {
                chapter,
                owner: Owner(Arc::new(())),
                progress,
            },
            initial,
        ))
    }

    /// 借用当前提交的内容，不消费票据或重新交付通知。对应 UC-81。
    #[must_use]
    pub fn view(&self) -> View<'_> {
        View { session: self }
    }

    /// 按输入产生时取得的票据执行整次操作。对应 UC-81。
    ///
    /// # Errors
    /// 票据失效、操作非法、检查点失效或计数溢出时返回 [Fault]，整批不提交。
    pub fn apply(
        &mut self,
        ticket: &Ticket,
        action: Action,
        reading: &Reading<'_>,
    ) -> Result<Commit, Fault> {
        if ticket != &self.view().ticket() {
            return Err(Fault::StaleTicket);
        }
        let mut next = self.progress.clone();
        let chapter = &self.chapter;
        let result = match action {
            Action::Advance => {
                let point = self.view().point();
                if point.is_end() {
                    return Ok(Commit::silent(Stop::NoChange));
                }
                let key = reading.key(point).ok_or(Fault::InvalidAction)?;
                next.step(chapter, None)?;
                let mut commit = Commit::arrival(next.point(chapter), false);
                commit.read = Some(key);
                commit
            }
            Action::Choose(id) => {
                let slot = self
                    .view()
                    .point()
                    .options()
                    .position(|(k, _)| k == id)
                    .ok_or(Fault::InvalidAction)?;
                next.step(chapter, Some(slot))?;
                Commit::arrival(next.point(chapter), false)
            }
            Action::SkipRead => next.skip(chapter, reading)?,
            Action::Back(id) => {
                if id.owner != self.owner {
                    return Err(Fault::ExpiredCheckpoint);
                }
                let visit = increment(next.visit)?;
                next.current = next
                    .history
                    .back(chapter, id.visit, visit)
                    .ok_or(Fault::ExpiredCheckpoint)?;
                next.visit = visit;
                Commit::silent(Stop::Back)
            }
        };
        if result.stop != Stop::NoChange {
            next.sequence = increment(next.sequence)?;
            self.progress = next;
        }
        Ok(result)
    }
}

fn increment(n: u64) -> Result<u64, Fault> {
    n.checked_add(1).ok_or(Fault::Overflow)
}

impl Progress {
    fn point<'a>(&self, chapter: &'a Chapter) -> Point<'a> {
        Point {
            chapter,
            state: &chapter.states[self.current],
        }
    }

    fn step(&mut self, chapter: &Chapter, choice: Option<usize>) -> Result<(), Fault> {
        let to = *chapter.states[self.current]
            .next
            .get(choice.unwrap_or(0))
            .ok_or(Fault::InvalidAction)?;
        let visit = increment(self.visit)?;
        self.history.step(chapter, self.current, choice, to, visit);
        self.current = to;
        self.visit = visit;
        Ok(())
    }

    fn skip(&mut self, chapter: &Chapter, reading: &Reading<'_>) -> Result<Commit, Fault> {
        if !reading.can_skip(self.point(chapter)) {
            return Ok(Commit::silent(Stop::NoChange));
        }
        for _ in 0..SKIP_LIMIT {
            self.step(chapter, None)?;
            let point = self.point(chapter);
            // 即便恰好用尽本批额度，未读正文、选择或结局也优先交付。
            if !reading.can_skip(point) {
                return Ok(Commit::arrival(point, true));
            }
        }
        Ok(Commit::silent(Stop::Budget))
    }
}

impl Reading<'_> {
    fn key(&self, point: Point<'_>) -> Option<ReadKey> {
        // 选择与结局也可能保留上句正文，只有真正的对白点才可确认或快进。
        point.advance()?;
        let source = &point.chapter.source;
        Some(ReadKey {
            work: source.work.clone(),
            chapter: source.chapter.clone(),
            line: point.node().into(),
            language: self.language.into(),
            revision: point.revision()?.into(),
            variant: self.variant.into(),
        })
    }

    fn can_skip(&self, point: Point<'_>) -> bool {
        self.key(point).is_some_and(|key| self.seen.contains(&key))
    }
}

impl Commit {
    fn silent(stop: Stop) -> Self {
        Self {
            read: None,
            events: Vec::new(),
            stop,
        }
    }

    fn arrival(point: Point<'_>, skipped: bool) -> Self {
        if point.is_end() {
            return Self {
                read: None,
                events: vec![Event::Ending(point.node().into())],
                stop: Stop::End,
            };
        }
        if point.advance().is_none() {
            return Self::silent(Stop::Choice);
        }
        Self {
            read: None,
            events: point
                .cue()
                .map(|id| Event::Cue(id.to_owned()))
                .into_iter()
                .collect(),
            stop: if skipped {
                Stop::Unread
            } else {
                Stop::Advanced
            },
        }
    }
}
