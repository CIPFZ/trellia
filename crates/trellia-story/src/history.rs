//! UC-81、UC-82 的有界阅读历史。状态和文案由不可变章节持有。
use crate::{Chapter, Point, Value, snapshot::Bound};
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

/// 会话与快照共享的历史条数上限。对应 UC-81、UC-82。
pub(crate) const STEPS: usize = 128;
/// 会话与快照共享的历史字节上限。对应 UC-81、UC-82。
pub(crate) const STEP_BYTES: usize = 64 * 1024;
const MARKS: usize = 8;
const MARK_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    from: usize,
    choice: Option<usize>,
    to: usize,
    bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    visit: u64,
    state: usize,
    bytes: usize,
}

/// 已提交路径的完整边后缀及可回溯的连续访问后缀。对应 UC-81、UC-82。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct History {
    steps: VecDeque<Step>,
    marks: VecDeque<Mark>,
    bytes: usize,
    truncated: bool,
}

impl History {
    /// 在章节入口记录首次访问。对应 UC-81。
    pub(crate) fn new(chapter: &Chapter, visit: u64) -> Self {
        let mut h = Self::default();
        h.mark(visit, 0, key_bytes(chapter, 0));
        h
    }

    /// 重建已核验的展示历史，只给当前位置签发检查点。对应 UC-82。
    pub(crate) fn restore(chapter: &Chapter, bound: Bound, visit: u64) -> Self {
        let mut h = Self {
            truncated: bound.truncated,
            ..Self::default()
        };
        for (from, choice, to) in bound.steps {
            let bytes = step_bytes(chapter, from, choice, to);
            h.append(from, choice, to, bytes);
        }
        h.mark(visit, bound.current, key_bytes(chapter, bound.current));
        h
    }

    fn mark(&mut self, visit: u64, state: usize, key: usize) {
        let bytes = key + 8;
        let mut total = bytes + self.marks.iter().map(|m| m.bytes).sum::<usize>();
        while self.marks.len() >= MARKS || total > MARK_BYTES {
            total -= self.marks.pop_front().unwrap().bytes;
        }
        self.marks.push_back(Mark {
            visit,
            state,
            bytes,
        });
    }

    /// 记录一条已验证的边，选择下标按可见顺序计算。对应 UC-81。
    pub(crate) fn step(
        &mut self,
        chapter: &Chapter,
        from: usize,
        choice: Option<usize>,
        to: usize,
        visit: u64,
    ) {
        let (key, bytes) = key_and_step_bytes(chapter, from, choice, to);
        while self.steps.len() >= STEPS || self.bytes + bytes > STEP_BYTES {
            // 只有后缀起点还保有检查点时，移除首边才会使它失效。
            if self.marks.len() > self.steps.len() {
                self.marks.pop_front();
            }
            self.bytes -= self.steps.pop_front().unwrap().bytes;
            self.truncated = true;
        }
        self.append(from, choice, to, bytes);
        self.mark(visit, to, key);
    }

    fn append(&mut self, from: usize, choice: Option<usize>, to: usize, bytes: usize) {
        self.steps.push_back(Step {
            from,
            choice,
            to,
            bytes,
        });
        self.bytes += bytes;
    }

    /// 按访问号撤销后续步骤，目标原地换发新访问号。对应 UC-81。
    pub(crate) fn back(&mut self, _chapter: &Chapter, target: u64, visit: u64) -> Option<usize> {
        let i = self.marks.iter().position(|m| m.visit == target)?;
        // 每次到达均记录检查点，目标之后每个检查点恰好对应一条要撤销的边。
        while self.marks.len() > i + 1 {
            self.marks.pop_back();
            self.bytes -= self.steps.pop_back().unwrap().bytes;
        }
        self.marks[i].visit = visit;
        Some(self.marks[i].state)
    }

    /// 从旧到新读取实际经过的边。对应 UC-81。
    pub(crate) fn steps(&self) -> impl Iterator<Item = (usize, Option<usize>, usize)> {
        self.steps.iter().map(|e| (e.from, e.choice, e.to))
    }

    /// 从最早可回溯的访问到当前访问。对应 UC-81。
    pub(crate) fn marks(&self) -> impl Iterator<Item = (u64, usize)> {
        self.marks.iter().map(|m| (m.visit, m.state))
    }

    /// 仅淘汰展示历史的前缀时置位。对应 UC-81。
    pub(crate) fn truncated(&self) -> bool {
        self.truncated
    }
}

/// 一条完整历史边的计费长度，选项按可见顺序定位。对应 UC-81、UC-82。
pub(crate) fn step_bytes(
    chapter: &Chapter,
    from: usize,
    choice: Option<usize>,
    to: usize,
) -> usize {
    key_and_step_bytes(chapter, from, choice, to).1
}

// 正常推进还要为检查点计费，到达状态只需计算一次。
fn key_and_step_bytes(
    chapter: &Chapter,
    from: usize,
    choice: Option<usize>,
    to: usize,
) -> (usize, usize) {
    let action = choice.map_or(0, |i| {
        let point = Point {
            chapter,
            state: &chapter.states[from],
        };
        point.options().nth(i).unwrap().0.len()
    });
    let key = key_bytes(chapter, to);
    (key, key + r#"("",)"#.len() + action)
}

/// 按紧凑 RON 的稳定字段计费。ID 均为无需转义的 ASCII，不生成字符串。
/// 最长 ID 为 48 字节，变量、可见选项各至多 32 项，单个 K 不到 6 KiB。对应 UC-81、UC-82。
pub(crate) fn key_bytes(chapter: &Chapter, index: usize) -> usize {
    let state = &chapter.states[index];
    let point = Point { chapter, state };
    let wait = if point.is_end() {
        "end"
    } else if state.choices.is_empty() {
        "dialogue"
    } else {
        "choice"
    };
    let mut bytes = r#"(node:"",wait:"",line:"",vars:[],options:[])"#.len()
        + point.node().len()
        + wait.len()
        + point.line_id().unwrap_or_default().len();
    for ((id, decl), &cell) in chapter.source.vars.iter().zip(&state.key.vars) {
        bytes += r#"("",)"#.len()
            + id.len()
            + match decl.decode(cell) {
                Value::Bool(true) => "Bool(true)".len(),
                Value::Bool(false) => "Bool(false)".len(),
                Value::Int(n) => {
                    "Int()".len()
                        + usize::from(n < 0)
                        + n.unsigned_abs().checked_ilog10().unwrap_or(0) as usize
                        + 1
                }
                Value::Tag(id) => r#"Tag("")"#.len() + id.len(),
            };
    }
    bytes += state.key.vars.len().saturating_sub(1);
    bytes += point.options().map(|(id, _)| id.len() + 2).sum::<usize>();
    bytes + state.choices.len().saturating_sub(1)
}
