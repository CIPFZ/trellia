//! 接纳时按稳定队列枚举可达等待点。阅读阶段只需要查询已验证的边。
use crate::{
    Diagnostic,
    source::{Cond, Decl, Node, Source, Update},
};
use std::collections::{BTreeMap, VecDeque};

const STATES: usize = 4096;
const EDGES: usize = 16_384;
const AUTOMATIC: usize = 8;
const WORK: usize = 1_000_000;
type Result<T> = std::result::Result<T, Diagnostic>;

// 节点决定等待类型，变量按声明 ID 排序。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub(super) node: usize,
    pub(super) line: Option<usize>,
    pub(super) vars: Box<[i32]>,
}

#[derive(Debug)]
pub(super) struct State {
    pub(super) key: Key,
    // 保存声明中的选项下标。对白无选项，只有一条出边。
    pub(super) choices: Vec<usize>,
    pub(super) next: Vec<usize>,
}

pub(super) struct Builder<'a> {
    source: &'a Source,
    pub(super) states: Vec<State>,
    index: BTreeMap<Key, usize>,
    pub(super) edges: usize,
    work: usize,
}

impl<'a> Builder<'a> {
    pub(super) fn new(source: &'a Source) -> Self {
        Self {
            source,
            states: Vec::new(),
            index: BTreeMap::new(),
            edges: 0,
            work: 0,
        }
    }

    pub(super) fn expand(&mut self) -> Result<()> {
        let src = self.source;
        let vars = src.vars.iter().map(|(_, d)| d.initial()).collect();
        self.settle(&src.start, None, vars)
            .map_err(|e| e.at(&src.chapter, Some(&src.start), "start"))?;
        let mut index = 0;
        while index < self.states.len() {
            let state = &self.states[index];
            let (id, node) = &src.nodes[state.key.node];
            let mut actions: Vec<(&str, &str, &[Update])> = Vec::new();
            match node {
                Node::Line { next, .. } => actions.push(("advance", next, &[])),
                Node::Choice { options, .. } => {
                    for &slot in &state.choices {
                        let o = &options[slot];
                        actions.push((&o.id, &o.next, &o.updates));
                    }
                }
                Node::End => (),
                _ => {
                    return Err(Diagnostic::new("internal", "unstable node").at(
                        &src.chapter,
                        Some(id),
                        "node",
                    ));
                }
            }
            for (action, next, updates) in actions {
                if self.edges == EDGES {
                    return Err(Diagnostic::new("edge_limit", "attempted=16385").at(
                        &src.chapter,
                        Some(id),
                        action,
                    ));
                }
                let key = &self.states[index].key;
                let mut vars = key.vars.clone();
                let line = key.line;
                let dest = self
                    .apply(&mut vars, updates)
                    .and_then(|()| self.settle(next, line, vars))
                    .map_err(|e| e.at(&src.chapter, Some(id), action))?;
                self.states[index].next.push(dest);
                self.edges += 1;
            }
            index += 1;
        }
        closed_components(src)
    }

    fn charge(&mut self) -> Result<()> {
        if self.work == WORK {
            return Err(Diagnostic::new("work_limit", "attempted=1000001"));
        }
        self.work += 1;
        Ok(())
    }

    fn test(&mut self, cond: &Cond, vars: &[i32]) -> Result<bool> {
        self.charge()?;
        Ok(match cond {
            Cond::Always => true,
            Cond::Eq(k, v) | Cond::Lt(k, v) => {
                let i = self.source.variable(k)?;
                let right = self.source.vars[i].1.encode(k, v)?;
                if matches!(cond, Cond::Lt(..)) {
                    vars[i] < right
                } else {
                    vars[i] == right
                }
            }
            Cond::Not(c) => !self.test(c, vars)?,
            Cond::All(items) => {
                for c in items {
                    if !self.test(c, vars)? {
                        return Ok(false);
                    }
                }
                true
            }
            Cond::Any(items) => {
                for c in items {
                    if self.test(c, vars)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    fn apply(&mut self, vars: &mut [i32], items: &[Update]) -> Result<()> {
        for item in items {
            self.charge()?;
            match item {
                Update::Set(k, v) => {
                    let i = self.source.variable(k)?;
                    vars[i] = self.source.vars[i].1.encode(k, v)?;
                }
                Update::Add(k, n) => {
                    let i = self.source.variable(k)?;
                    let value = vars[i]
                        .checked_add(*n)
                        .ok_or_else(|| Diagnostic::new("overflow", k.as_str()))?;
                    if !matches!(self.source.vars[i].1,Decl::Int(lo,hi,_) if (lo..=hi).contains(&value))
                    {
                        return Err(Diagnostic::new("type_or_bounds", k.as_str()));
                    }
                    vars[i] = value;
                }
            }
        }
        Ok(())
    }

    fn settle(&mut self, first: &str, line: Option<usize>, mut vars: Box<[i32]>) -> Result<usize> {
        let src = self.source;
        let mut node = src.target(first)?;
        let mut path: Vec<(usize, Box<[i32]>)> = Vec::new();
        loop {
            self.charge()?;
            let kind = &src.nodes[node].1;
            let mut choices = Vec::new();
            if let Node::Choice { options, .. } = kind {
                for (i, opt) in options.iter().enumerate() {
                    self.charge()?;
                    if self.test(&opt.when, &vars)? {
                        choices.push(i);
                    }
                }
            }
            if !choices.is_empty() || matches!(kind, Node::Line { .. } | Node::End) {
                let line = if matches!(kind, Node::Line { .. }) {
                    Some(node)
                } else {
                    line
                };
                let key = Key { node, line, vars };
                if let Some(&i) = self.index.get(&key) {
                    if self.states[i].choices != choices {
                        return Err(Diagnostic::new("internal", "inconsistent options"));
                    }
                    return Ok(i);
                }
                if self.states.len() == STATES {
                    return Err(Diagnostic::new("key_limit", "attempted=4097"));
                }
                let i = self.states.len();
                self.index.insert(key.clone(), i);
                self.states.push(State {
                    key,
                    choices,
                    next: Vec::new(),
                });
                return Ok(i);
            }
            let repeated = path.iter().any(|(i, cells)| *i == node && cells == &vars);
            if repeated || path.len() == AUTOMATIC {
                let ids = path
                    .iter()
                    .map(|(i, _)| src.nodes[*i].0.as_str())
                    .chain([src.nodes[node].0.as_str()])
                    .collect::<Vec<_>>();
                return Err(Diagnostic::new(
                    if repeated {
                        "automatic_cycle"
                    } else {
                        "auto_limit"
                    },
                    ids.join(" -> "),
                ));
            }
            path.push((node, vars.clone()));
            let target = match kind {
                Node::Jump(next) => next,
                Node::Assign { updates, next } => {
                    self.apply(&mut vars, updates)?;
                    next
                }
                Node::Choice {
                    fallback: Some(fallback),
                    ..
                } => fallback,
                Node::Branch { cases, otherwise } => {
                    let mut target = otherwise;
                    for (c, k) in cases {
                        if self.test(c, &vars)? {
                            target = k;
                            break;
                        }
                    }
                    target
                }
                _ => return Err(Diagnostic::new("internal", "unexpected wait")),
            };
            node = src.target(target)?;
        }
    }
}

// 从等待点反向找出无法到达任何等待点的分量，包括入口不可达的声明。
// 可能有出口的条件环由可达性展开时按变量实值检查。
fn closed_components(src: &Source) -> Result<()> {
    let mut reverse = vec![Vec::new(); src.nodes.len()];
    let mut queue = VecDeque::new();
    for (i, (_, n)) in src.nodes.iter().enumerate() {
        match n {
            Node::Line { .. } | Node::End => queue.push_back(i),
            Node::Choice { options, fallback } => {
                if !options.is_empty() {
                    queue.push_back(i);
                }
                if let Some(fallback) = fallback {
                    reverse[src.target(fallback)?].push(i);
                }
            }
            Node::Assign { next, .. } | Node::Jump(next) => reverse[src.target(next)?].push(i),
            Node::Branch { cases, otherwise } => {
                for (c, k) in cases {
                    reverse[src.target(k)?].push(i);
                    if matches!(c, Cond::Always) {
                        break;
                    }
                }
                if !cases.iter().any(|(c, _)| matches!(c, Cond::Always)) {
                    reverse[src.target(otherwise)?].push(i);
                }
            }
        }
    }
    let mut good = vec![false; src.nodes.len()];
    while let Some(i) = queue.pop_front() {
        if !good[i] {
            good[i] = true;
            queue.extend(reverse[i].iter().copied());
        }
    }
    if let Some(i) = good.iter().position(|v| !*v) {
        return Err(Diagnostic::new("automatic_cycle", "no path to a wait").at(
            &src.chapter,
            Some(&src.nodes[i].0),
            "next",
        ));
    }
    Ok(())
}
