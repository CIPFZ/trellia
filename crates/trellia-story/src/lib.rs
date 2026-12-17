//! UC-80 短篇章节接纳与只读遍历，UC-81 独立阅读会话，UC-82 快照与迁移。
//!
//! 从 UTF-8 RON 字节校验声明，预先构建有界可达状态和转移。
//! 会话按票据执行推进、选择、已读快进和回溯。快照只处理字节。
//! UC-83、UC-84 按稳定顺序提供预检语料和字段归属。宿主负责文件、已读资料、画面和声音。
#![forbid(unsafe_code)]

mod depth;
mod diagnostic;
mod graph;
mod history;
mod rules;
mod session;
mod snapshot;
mod source;
#[cfg(test)]
mod tests;
pub use diagnostic::Diagnostic;
use graph::State;
pub use session::{
    Action, CheckpointId, Commit, Event, Fault, HistoryEntry, ReadKey, Reading, Session, Stop,
    Ticket, View,
};
pub use snapshot::Snapshot;
use source::{Node, Source};

/// 当前等待点的变量值。枚举成员借用章节的声明。对应 UC-80。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    /// 布尔值。对应 UC-80。
    Bool(bool),
    /// 声明范围内的整数。对应 UC-80。
    Int(i32),
    /// 枚举成员的稳定标识。对应 UC-80。
    Tag(&'a str),
}

/// 包含原始文案、逻辑规则和全部可达等待点的不可变章节。对应 UC-80、UC-82。
#[derive(Debug)]
pub struct Chapter {
    source: Source,
    states: Vec<State>,
    edges: usize,
    rules: String,
    snapshot_base: usize,
}

/// 章节声明中需要展示的字段类别。对应 UC-84。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// 非空的对白署名。对应 UC-84。
    Speaker,
    /// 对白正文。对应 UC-84。
    Body,
    /// 选项标签。对应 UC-84。
    Label,
}

/// 借用章节中已解码的文案及其归属，供宿主按字段预检。对应 UC-84。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayField<'a> {
    /// 声明字段的节点 ID。对应 UC-84。
    pub node: &'a str,
    /// 字段类别。对应 UC-84。
    pub kind: FieldKind,
    /// 仅标签携带所属选项的 ID。对应 UC-84。
    pub option: Option<&'a str>,
    /// 原始文案，不包含界面固定用语。对应 UC-84。
    pub text: &'a str,
}

impl Chapter {
    /// 按节点 ID 升序借出所有声明的展示字段，含隐藏选项和不可达节点。
    /// 非空署名先于正文，标签保留作者顺序，重复文案不合并。对应 UC-84。
    pub fn display_fields(&self) -> impl Iterator<Item = DisplayField<'_>> + '_ {
        self.source.nodes.iter().flat_map(|(node, n)| {
            let head = match n {
                Node::Line { speaker, text, .. } => [
                    (!speaker.is_empty()).then_some(DisplayField {
                        node,
                        kind: FieldKind::Speaker,
                        option: None,
                        text: speaker,
                    }),
                    Some(DisplayField {
                        node,
                        kind: FieldKind::Body,
                        option: None,
                        text,
                    }),
                ],
                _ => [None, None],
            };
            let items = match n {
                Node::Choice { options, .. } => options.as_slice(),
                _ => &[],
            };
            head.into_iter()
                .flatten()
                .chain(items.iter().map(move |o| DisplayField {
                    node,
                    kind: FieldKind::Label,
                    option: Some(&o.id),
                    text: &o.label,
                }))
        })
    }

    /// 按节点 ID 升序枚举所有声明的非空说话人、正文和有序选项标签。对应 UC-83。
    pub fn display_texts(&self) -> impl Iterator<Item = &str> + '_ {
        self.display_fields().map(|f| f.text)
    }
    /// 解析并校验一个完整章节，保留通过验证的声明和转移。对应 UC-80、UC-82。
    ///
    /// # Errors
    /// 输入超限、声明非法、可达操作没有合法后继或必要快照超限时返回诊断。
    pub fn from_ron(bytes: &[u8]) -> Result<Self, Diagnostic> {
        let source = source::parse(bytes)?;
        let mut graph = graph::Builder::new(&source);
        graph.expand()?;
        let states = graph.states;
        let edges = graph.edges;
        let mut chapter = Self {
            rules: rules::canonical(&source)?,
            snapshot_base: 0,
            source,
            states,
            edges,
        };
        chapter.snapshot_base = snapshot::preflight(&chapter, snapshot::LIMIT)?;
        Ok(chapter)
    }

    /// 入口自动步骤结束后的第一个等待点。对应 UC-80。
    #[must_use]
    pub fn entry(&self) -> Point<'_> {
        Point {
            chapter: self,
            state: &self.states[0],
        }
    }
    /// 不同可达等待状态的数量，包含结局。对应 UC-80。
    #[must_use]
    pub fn state_count(&self) -> usize {
        self.states.len()
    }
    /// 可执行的对白推进和选择转移总数，计入同向的不同选项。对应 UC-80。
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.edges
    }
}

/// 借用已接纳章节的等待点。沿边遍历不会改动原点。对应 UC-80。
#[derive(Clone, Copy, Debug)]
pub struct Point<'a> {
    chapter: &'a Chapter,
    state: &'a State,
}
impl<'a> Point<'a> {
    fn current(&self) -> &'a Node {
        &self.chapter.source.nodes[self.state.key.node].1
    }
    fn line(&self) -> Option<&'a Node> {
        self.state.key.line.map(|i| &self.chapter.source.nodes[i].1)
    }
    fn target(&self, index: usize) -> Option<Self> {
        self.state.next.get(index).map(|&i| Self {
            chapter: self.chapter,
            state: &self.chapter.states[i],
        })
    }
    /// 当前等待节点或结局的 ID。对应 UC-80。
    #[must_use]
    pub fn node(&self) -> &'a str {
        &self.chapter.source.nodes[self.state.key.node].0
    }
    /// 当前或上次保留的对白 ID。无前文时为空。对应 UC-80。
    #[must_use]
    pub fn line_id(&self) -> Option<&'a str> {
        self.state
            .key
            .line
            .map(|i| self.chapter.source.nodes[i].0.as_str())
    }
    /// 当前或保留的完整原文。对应 UC-80。
    #[must_use]
    pub fn text(&self) -> Option<&'a str> {
        match self.line()? {
            Node::Line { text, .. } => Some(text),
            _ => None,
        }
    }
    /// 正文说话人。旁白和无正文时为空。对应 UC-80。
    #[must_use]
    pub fn speaker(&self) -> Option<&'a str> {
        match self.line()? {
            Node::Line { speaker, .. } if !speaker.is_empty() => Some(speaker),
            _ => None,
        }
    }
    /// 仅当前对白节点有进入提示，保留正文不重复提示。对应 UC-80。
    #[must_use]
    pub fn cue(&self) -> Option<&'a str> {
        match self.current() {
            Node::Line { cue, .. } => cue.as_deref(),
            _ => None,
        }
    }
    /// 正文修订，缺省取章节版本。无正文时为空。对应 UC-80。
    #[must_use]
    pub fn revision(&self) -> Option<&'a str> {
        match self.line()? {
            Node::Line { revision, .. } => {
                Some(revision.as_deref().unwrap_or(&self.chapter.source.version))
            }
            _ => None,
        }
    }
    /// 已处于结局时返回真。对应 UC-80。
    #[must_use]
    pub fn is_end(&self) -> bool {
        matches!(self.current(), Node::End)
    }
    /// 按作者顺序遍历可选项的稳定 ID 与显示标签。对应 UC-80。
    pub fn options(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let definitions = match self.current() {
            Node::Choice { options, .. } => options.as_slice(),
            _ => &[],
        };
        self.state.choices.iter().map(move |&i| {
            let o = &definitions[i];
            (o.id.as_str(), o.label.as_str())
        })
    }
    /// 只在对白点返回读完该句后的等待点。对应 UC-80。
    #[must_use]
    pub fn advance(&self) -> Option<Self> {
        if matches!(self.current(), Node::Line { .. }) {
            self.target(0)
        } else {
            None
        }
    }
    /// 按 ID 选择，选项不可用或不在选择点时返回空。对应 UC-80。
    #[must_use]
    pub fn choose(&self, id: &str) -> Option<Self> {
        self.target(self.options().position(|(key, _)| key == id)?)
    }
    /// 按声明 ID 查询变量，未知 ID 返回空。对应 UC-80。
    #[must_use]
    pub fn value(&self, id: &str) -> Option<Value<'a>> {
        let source = &self.chapter.source;
        let index = source.variable(id).ok()?;
        Some(source.vars[index].1.decode(self.state.key.vars[index]))
    }
}
