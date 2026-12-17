use super::{Chapter, Diagnostic, LIMIT, Point, STEPS, error, point};
use crate::{Value, source::bounded};
use serde::{Deserialize, Serialize};

// 仅内部字节表示可由 serde 构造。公共 Snapshot 必须先经过章节校验。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Data {
    pub(super) format: u32,
    pub(super) work: String,
    pub(super) chapter: String,
    pub(super) version: String,
    pub(super) rules: String,
    pub(super) anchor: Key,
    #[serde(deserialize_with = "bounded::<_, _, STEPS>")]
    pub(super) actions: Vec<String>,
    pub(super) current: Key,
    pub(super) truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Key {
    node: String,
    wait: String,
    line: String,
    #[serde(deserialize_with = "bounded::<_, _, 32>")]
    vars: Vec<(String, Atom)>,
    #[serde(deserialize_with = "bounded::<_, _, 32>")]
    options: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Atom {
    Bool(bool),
    Int(i32),
    Tag(String),
}

impl Atom {
    fn value(&self) -> Value<'_> {
        match self {
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => Value::Int(*i),
            Self::Tag(t) => Value::Tag(t),
        }
    }
}

impl Data {
    pub(super) fn new(c: &Chapter, current: usize) -> Self {
        let current = Key::at(c, current);
        Self {
            format: 1,
            work: c.source.work.clone(),
            chapter: c.source.chapter.clone(),
            version: c.source.version.clone(),
            rules: c.rules.clone(),
            anchor: current.clone(),
            actions: Vec::new(),
            current,
            truncated: false,
        }
    }
}

fn wait(p: Point<'_>) -> &'static str {
    if p.is_end() {
        "end"
    } else if p.advance().is_some() {
        "dialogue"
    } else {
        "choice"
    }
}

fn vars(p: Point<'_>) -> impl Iterator<Item = (&str, Value<'_>)> {
    p.chapter
        .source
        .vars
        .iter()
        .zip(&p.state.key.vars)
        .map(|((id, d), &v)| (id.as_str(), d.decode(v)))
}

impl Key {
    pub(super) fn at(c: &Chapter, index: usize) -> Self {
        let p = point(c, index);
        Self {
            node: p.node().into(),
            wait: wait(p).into(),
            line: p.line_id().unwrap_or_default().into(),
            vars: vars(p)
                .map(|(id, v)| {
                    (
                        id.into(),
                        match v {
                            Value::Bool(b) => Atom::Bool(b),
                            Value::Int(i) => Atom::Int(i),
                            Value::Tag(t) => Atom::Tag(t.into()),
                        },
                    )
                })
                .collect(),
            options: p.options().map(|(id, _)| id.into()).collect(),
        }
    }

    pub(super) fn ids_mut(&mut self) -> impl Iterator<Item = &mut String> {
        [&mut self.node, &mut self.line]
            .into_iter()
            .chain(&mut self.options)
    }

    pub(super) fn locate(&self, c: &Chapter, field: &str) -> Result<usize, Diagnostic> {
        // 按声明顺序逐项等长匹配。重复变量、错序、类型变化都不能被映射覆盖。
        c.states
            .iter()
            .position(|state| {
                let p = Point { chapter: c, state };
                p.node() == self.node
                    && p.line_id().unwrap_or_default() == self.line
                    && wait(p) == self.wait
                    && vars(p).eq(self.vars.iter().map(|(id, v)| (id.as_str(), v.value())))
                    && p.options()
                        .map(|(id, _)| id)
                        .eq(self.options.iter().map(String::as_str))
            })
            .ok_or_else(|| error(c, "snapshot_state", field))
    }
}

pub(super) fn parse(c: &Chapter, bytes: &[u8]) -> Result<Data, Diagnostic> {
    if bytes.len() > LIMIT {
        return Err(error(c, "snapshot_limit", "bytes"));
    }
    let at = |e: Diagnostic| e.at(&c.source.chapter, None, "snapshot");
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let prefix = std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default();
        at(Diagnostic::input("snapshot_parse", prefix))
    })?;
    crate::depth::check(text).map_err(|e| {
        let (line, col) = e.position().unwrap_or((1, 1));
        error(c, "snapshot_limit", "depth").located(line, col)
    })?;
    ron::Options::default()
        .with_recursion_limit(48)
        .from_str(text)
        .map_err(|e| {
            use ron::error::Error;
            let code = match &e.code {
                Error::Message(m) if m.starts_with("list_limit ") => "snapshot_limit",
                _ => "snapshot_parse",
            };
            let pos = if matches!(e.code, Error::TrailingCharacters) {
                e.span.end
            } else {
                e.span.start
            };
            at(Diagnostic::new(code, e.code.to_string()).located(pos.line, pos.col))
        })
}
