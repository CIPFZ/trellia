//! UC-82。快照只带稳定标识和有限操作后缀。每次使用均与实际章节重新绑定。
use crate::{Chapter, Diagnostic, Fault, Point, history, rules};
use history::{STEP_BYTES, STEPS};
use wire::{Data, Key};

#[cfg(test)]
mod tests;
mod wire;

pub(super) const LIMIT: usize = 1024 * 1024;
type Step = (usize, Option<usize>, usize);

/// 已验证的单章进度。含逻辑规则和展示历史后缀，不含票据、检查点或玩家资料。对应 UC-82。
#[derive(Debug, Clone)]
pub struct Snapshot(Data);

/// 仅在本次绑定中使用图下标，不将其写入档案。对应 UC-82。
#[derive(Debug)]
pub(crate) struct Bound {
    pub(crate) current: usize,
    pub(crate) steps: Vec<Step>,
    pub(crate) truncated: bool,
}

fn error(c: &Chapter, code: &'static str, field: &str) -> Diagnostic {
    Diagnostic::new(code, "快照校验失败").at(&c.source.chapter, None, field)
}

fn point(c: &Chapter, index: usize) -> Point<'_> {
    Point {
        chapter: c,
        state: &c.states[index],
    }
}

// 用真正的序列化器计入版本与规范规则的转义。固定长度含空动作列表与较长的 false。
pub(super) fn preflight(c: &Chapter, limit: usize) -> Result<usize, Diagnostic> {
    let max = (0..c.states.len())
        .map(|i| history::key_bytes(c, i))
        .max()
        .unwrap_or_default();
    let empty = Data::new(c, 0);
    let bytes = ron::to_string(&empty)
        .map_err(|_| error(c, "snapshot_format", "rules"))?
        .len();
    let base = bytes - 2 * history::key_bytes(c, 0);
    if base + 2 * max > limit {
        return Err(error(c, "snapshot_limit", "rules"));
    }
    Ok(base)
}

impl Snapshot {
    /// 编码为最多 1 MiB 的格式 1 UTF-8 RON 字节。对应 UC-82。
    ///
    /// # Errors
    /// 无法序列化或超过字节上限时返回 [Fault::InvalidSnapshot]。
    pub fn encode(&self) -> Result<Vec<u8>, Fault> {
        let data = ron::to_string(&self.0).map_err(|_| Fault::InvalidSnapshot)?;
        if data.len() > LIMIT {
            return Err(Fault::InvalidSnapshot);
        }
        Ok(data.into_bytes())
    }

    /// 按实际章节验证格式、身份、完整规则、可达状态和每一步历史。对应 UC-82。
    ///
    /// # Errors
    /// 字节或结构超限、语法错误、章节不符或无法重演到目标时返回诊断。
    pub fn decode(chapter: &Chapter, bytes: &[u8]) -> Result<Self, Diagnostic> {
        let saved = Self(wire::parse(chapter, bytes)?);
        saved.bind(chapter)?;
        Ok(saved)
    }

    /// 显式映射同一作品同一章的两个版本，生成独立的新快照。对应 UC-82。
    ///
    /// # Errors
    /// 原档不符、映射不完整、改名后规则不等价或新章无法重演时返回诊断。
    pub fn migrate(
        &self,
        old: &Chapter,
        new: &Chapter,
        mapping: &[u8],
    ) -> Result<Self, Diagnostic> {
        self.bind(old)?;
        let ids = rules::mapping(old, new, mapping)?;
        let mut data = self.0.clone();
        data.version.clone_from(&new.source.version);
        data.rules.clone_from(&new.rules);
        for id in data
            .anchor
            .ids_mut()
            .chain(data.current.ids_mut())
            .chain(&mut data.actions)
        {
            if !id.is_empty() {
                id.clone_from(
                    ids.get(id)
                        .ok_or_else(|| error(old, "mapping_missing", "ids"))?,
                );
            }
        }
        // 改名可增大步骤成本。先完整重演，再按新章从最老的完整边开始裁剪。
        let path = data.replay(new)?;
        data.trim(new, &path);
        Ok(Self(data))
    }

    /// 从已提交的有界进度取得独立快照。对应 UC-82。
    pub(crate) fn capture(c: &Chapter, current: usize, history: &history::History) -> Self {
        let path = Bound {
            current,
            steps: history.steps().collect(),
            truncated: history.truncated(),
        };
        let mut data = Data::new(c, current);
        data.truncated = path.truncated;
        if let Some(&(first, _, _)) = path.steps.first() {
            data.anchor = Key::at(c, first);
        }
        data.actions = path
            .steps
            .iter()
            .map(|&(from, choice, _)| {
                choice
                    .and_then(|i| point(c, from).options().nth(i))
                    .map(|(id, _)| id.to_owned())
                    .unwrap_or_default()
            })
            .collect();
        data.trim(c, &path);
        Self(data)
    }

    /// 核对实际章节并重建通过全部预算检查的历史。对应 UC-82。
    pub(crate) fn bind(&self, c: &Chapter) -> Result<Bound, Diagnostic> {
        let path = self.0.replay(c)?;
        if self.0.cut(c, &path, LIMIT) != 0 {
            return Err(error(c, "snapshot_limit", "actions"));
        }
        Ok(path)
    }
}

impl Data {
    fn replay(&self, c: &Chapter) -> Result<Bound, Diagnostic> {
        if self.format != 1 {
            return Err(error(c, "snapshot_format", "format"));
        }
        for (field, saved, expected) in [
            ("work", &self.work, &c.source.work),
            ("chapter", &self.chapter, &c.source.chapter),
            ("version", &self.version, &c.source.version),
        ] {
            if saved != expected {
                return Err(error(c, "snapshot_identity", field));
            }
        }
        if self.rules != c.rules {
            return Err(error(c, "snapshot_rules", "rules"));
        }
        if self.actions.len() > STEPS {
            return Err(error(c, "snapshot_limit", "actions"));
        }
        let mut current = self.anchor.locate(c, "anchor")?;
        if !self.truncated && current != 0 {
            return Err(error(c, "snapshot_history", "anchor"));
        }
        let mut steps = Vec::with_capacity(self.actions.len());
        for (i, action) in self.actions.iter().enumerate() {
            let p = point(c, current);
            let invalid = || {
                Diagnostic::new("snapshot_history", "非法历史操作").at(
                    &c.source.chapter,
                    Some(p.node()),
                    &format!("actions[{i}]"),
                )
            };
            let choice = if action.is_empty() {
                p.advance().ok_or_else(invalid)?;
                None
            } else {
                Some(
                    p.options()
                        .position(|(id, _)| id == action)
                        .ok_or_else(invalid)?,
                )
            };
            let to = c.states[current].next[choice.unwrap_or(0)];
            steps.push((current, choice, to));
            current = to;
        }
        if self.current.locate(c, "current")? != current {
            return Err(error(c, "snapshot_history", "current"));
        }
        Ok(Bound {
            current,
            steps,
            truncated: self.truncated,
        })
    }

    // 后缀越短，锚点却可能越长。逐一检查可选起点，记录能容纳的最长完整后缀。
    fn cut(&self, c: &Chapter, path: &Bound, limit: usize) -> usize {
        let mut first = path.steps.len();
        let fixed = c.snapshot_base + history::key_bytes(c, path.current);
        let mut actions = 0;
        let mut debt = 0;
        for (i, &(from, choice, to)) in path.steps.iter().enumerate().rev() {
            debt += history::step_bytes(c, from, choice, to);
            if debt > STEP_BYTES {
                break;
            }
            actions += self.actions[i].len() + 2 + usize::from(i + 1 < path.steps.len());
            let bytes = fixed + history::key_bytes(c, from) + actions
                - usize::from(i > 0 || path.truncated);
            if bytes <= limit {
                first = i;
            }
        }
        first
    }

    fn trim(&mut self, c: &Chapter, path: &Bound) {
        let cut = self.cut(c, path, LIMIT);
        if cut > 0 {
            self.anchor = Key::at(c, path.steps[cut - 1].2);
            self.actions.drain(..cut);
            self.truncated = true;
        }
    }
}
