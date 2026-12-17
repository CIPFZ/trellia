use crate::{Diagnostic, Value};
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

// 显式空串也必须经过标识校验。仅字段缺省时取 None。
fn explicit<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

/// 限制章节、快照和迁移映射的列表长度。对应 UC-80、UC-82。
pub(crate) fn bounded<'de, D: Deserializer<'de>, T: Deserialize<'de>, const MAX: usize>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    struct Items<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Items<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "at most {N} entries")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
            let mut v = Vec::new();
            while v.len() < N {
                let Some(x) = list.next_element()? else {
                    return Ok(v);
                };
                v.push(x);
            }
            if list.next_element::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::custom(format!("list_limit max={N}")));
            }
            Ok(v)
        }
    }
    d.deserialize_seq(Items::<T, MAX>(std::marker::PhantomData))
}
fn cap32<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    bounded::<_, _, 32>(d)
}
fn cap256<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    bounded::<_, _, 256>(d)
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    format: u32,
    pub(crate) work: String,
    pub(crate) chapter: String,
    pub(crate) version: String,
    pub(crate) start: String,
    #[serde(deserialize_with = "cap32")]
    pub(crate) vars: Vec<(String, Decl)>,
    #[serde(deserialize_with = "cap256")]
    pub(crate) nodes: Vec<(String, Node)>,
}
#[derive(Deserialize, Serialize, PartialEq, Debug)]
pub(crate) enum Decl {
    Bool(bool),
    Int(i32, i32, i32),
    Enum(Vec<String>, String),
}
#[derive(Deserialize, Serialize, PartialEq, Debug)]
pub(crate) enum Literal {
    Bool(bool),
    Int(i32),
    Tag(String),
}
#[derive(Deserialize, Serialize, PartialEq, Default, Debug)]
pub(crate) enum Cond {
    #[default]
    Always,
    Eq(String, Literal),
    Lt(String, Literal),
    Not(Box<Cond>),
    All(Vec<Cond>),
    Any(Vec<Cond>),
}
#[derive(Deserialize, Serialize, PartialEq, Debug)]
pub(crate) enum Update {
    Set(String, Literal),
    Add(String, i32),
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct OptionDef {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) next: String,
    #[serde(default)]
    pub(crate) when: Cond,
    #[serde(default)]
    #[serde(deserialize_with = "cap32")]
    pub(crate) updates: Vec<Update>,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) enum Node {
    Line {
        text: String,
        next: String,
        #[serde(default)]
        speaker: String,
        #[serde(default)]
        revision: Option<String>,
        #[serde(default, deserialize_with = "explicit")]
        cue: Option<String>,
    },
    Choice {
        #[serde(deserialize_with = "cap32")]
        options: Vec<OptionDef>,
        #[serde(default, deserialize_with = "explicit")]
        fallback: Option<String>,
    },
    Branch {
        cases: Vec<(Cond, String)>,
        otherwise: String,
    },
    Assign {
        #[serde(deserialize_with = "cap32")]
        updates: Vec<Update>,
        next: String,
    },
    Jump(String),
    End,
}

type Result<T, E = Diagnostic> = std::result::Result<T, E>;
const BYTE_LIMIT: usize = 256 * 1024;

pub(crate) fn parse(bytes: &[u8]) -> Result<Source> {
    if bytes.len() > BYTE_LIMIT {
        return Err(Diagnostic::new("byte_limit", "max=262144"));
    }
    let input = std::str::from_utf8(bytes).map_err(|e| {
        let valid = std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default();
        Diagnostic::input("utf8", valid)
    })?;
    crate::depth::check(input)?;
    // serde 同时计算分发调用层数，结构深度已独立限制为 48。
    let mut src: Source = ron::Options::default()
        .with_recursion_limit(160)
        .from_str(input)
        .map_err(|e| {
            use ron::error::Error;
            let code = match &e.code {
                Error::Message(m) if m.starts_with("list_limit ") => "list_limit",
                _ => "parse",
            };
            // 拖尾错误发生在跳过空白和注释之后，范围末端才是首个多余字符。
            let position = match e.code {
                Error::TrailingCharacters => e.span.end,
                _ => e.span.start,
            };
            Diagnostic::new(code, e.code.to_string()).located(position.line, position.col)
        })?;
    src.validate()?;
    Ok(src)
}

fn id(s: &str) -> Result<()> {
    if !s.is_empty()
        && s.len() <= 48
        && (s.starts_with('_') || s.as_bytes()[0].is_ascii_alphabetic())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        Ok(())
    } else {
        Err(Diagnostic::new("invalid_id", s))
    }
}
fn version(s: &str) -> Result<()> {
    if s.trim().is_empty() || s.len() > 48 || s.contains('/') {
        Err(Diagnostic::new("bad_version", s))
    } else {
        Ok(())
    }
}
fn unique<'a>(ids: &mut BTreeSet<&'a str>, s: &'a str) -> Result<()> {
    id(s)?;
    if !ids.insert(s) {
        return Err(Diagnostic::new("duplicate_id", s));
    }
    Ok(())
}

// 变量槽存放布尔位、整数或排序后的枚举下标。256 KiB 的输入上限保证下标可用 i32 表示。
impl Decl {
    fn validate(&mut self, name: &str) -> Result<()> {
        match self {
            Self::Bool(_) => return Ok(()),
            Self::Int(lo, hi, v) if *lo <= *v && *v <= *hi => return Ok(()),
            Self::Enum(tags, v) => {
                tags.sort_unstable();
                for (i, tag) in tags.iter().enumerate() {
                    id(tag)?;
                    if i > 0 && tags[i - 1] == *tag {
                        return Err(Diagnostic::new("duplicate_id", tag.as_str()));
                    }
                }
                if tags.binary_search(v).is_ok() {
                    return Ok(());
                }
            }
            _ => (),
        }
        Err(Diagnostic::new("bad_initial", name))
    }
    pub(crate) fn initial(&self) -> i32 {
        match self {
            Self::Bool(b) => i32::from(*b),
            Self::Int(_, _, i) => *i,
            Self::Enum(tags, t) => tags.partition_point(|v| v < t) as i32,
        }
    }
    pub(crate) fn decode(&self, cell: i32) -> Value<'_> {
        match self {
            Self::Bool(_) => Value::Bool(cell != 0),
            Self::Int(..) => Value::Int(cell),
            Self::Enum(tags, _) => Value::Tag(&tags[cell as usize]),
        }
    }
    pub(crate) fn encode(&self, name: &str, v: &Literal) -> Result<i32> {
        match (self, v) {
            (Self::Bool(_), Literal::Bool(b)) => Ok(i32::from(*b)),
            (Self::Int(lo, hi, _), Literal::Int(i)) if (lo..=hi).contains(&i) => Ok(*i),
            (Self::Enum(tags, _), Literal::Tag(t)) => tags
                .binary_search(t)
                .map(|i| i as i32)
                .map_err(|_| Diagnostic::new("type_or_bounds", name)),
            _ => Err(Diagnostic::new("type_or_bounds", name)),
        }
    }
}
impl Source {
    pub(crate) fn target(&self, id: &str) -> Result<usize> {
        self.nodes
            .binary_search_by(|(k, _)| k.as_str().cmp(id))
            .map_err(|_| Diagnostic::new("unknown_target", id))
    }
    pub(crate) fn variable(&self, id: &str) -> Result<usize> {
        self.vars
            .binary_search_by(|(k, _)| k.as_str().cmp(id))
            .map_err(|_| Diagnostic::new("undeclared", id))
    }
    fn integer(&self, k: &str) -> Result<()> {
        if matches!(self.vars[self.variable(k)?].1, Decl::Int(..)) {
            Ok(())
        } else {
            Err(Diagnostic::new("type_or_bounds", k))
        }
    }
    fn condition(&self, c: &Cond) -> Result<()> {
        match c {
            Cond::Always => (),
            Cond::Eq(k, v) | Cond::Lt(k, v) => {
                if matches!(c, Cond::Lt(..)) {
                    self.integer(k)?;
                }
                self.vars[self.variable(k)?].1.encode(k, v)?;
            }
            Cond::Not(inner) => self.condition(inner)?,
            Cond::All(items) | Cond::Any(items) => {
                if items.is_empty() {
                    return Err(Diagnostic::new("empty_condition", "All/Any"));
                }
                for item in items {
                    self.condition(item)?;
                }
            }
        }
        Ok(())
    }
    fn updates(&self, items: &[Update]) -> Result<()> {
        for item in items {
            match item {
                Update::Set(k, v) => {
                    self.vars[self.variable(k)?].1.encode(k, v)?;
                }
                Update::Add(k, _) => self.integer(k)?,
            }
        }
        Ok(())
    }
    fn validate(&mut self) -> Result<()> {
        let root = |e: Diagnostic, field: &str| e.at(&self.chapter, None, field);
        if self.format != 1 {
            return Err(root(
                Diagnostic::new("chapter_format", "expected 1"),
                "format",
            ));
        }
        id(&self.work).map_err(|e| root(e, "work"))?;
        id(&self.chapter).map_err(|e| root(e, "chapter"))?;
        version(&self.version).map_err(|e| root(e, "version"))?;
        let mut names = BTreeSet::new();
        for (k, v) in &mut self.vars {
            unique(&mut names, k)
                .and_then(|()| v.validate(k))
                .map_err(|e| root(e, "vars"))?;
        }
        self.vars.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut ids = BTreeSet::new();
        for (k, n) in &self.nodes {
            unique(&mut ids, k).map_err(|e| e.at(&self.chapter, Some(k), "id"))?;
            if let Node::Choice { options, .. } = n {
                for o in options {
                    unique(&mut ids, &o.id).map_err(|e| e.at(&self.chapter, Some(k), "options"))?;
                }
            }
        }
        self.nodes.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        id(&self.start)
            .and_then(|()| self.target(&self.start))
            .map_err(|e| root(e, "start"))?;
        for (k, n) in &self.nodes {
            let at = |e: Diagnostic, f: &str| e.at(&self.chapter, Some(k), f);
            match n {
                Node::Line {
                    text,
                    next,
                    cue,
                    revision,
                    ..
                } => {
                    if text.trim().is_empty() {
                        return Err(at(Diagnostic::new("empty_text", "line"), "text"));
                    }
                    if let Some(cue) = cue {
                        id(cue).map_err(|e| at(e, "cue"))?;
                    }
                    if let Some(rev) = revision {
                        version(rev).map_err(|e| at(e, "revision"))?;
                    }
                    self.target(next).map_err(|e| at(e, "next"))?;
                }
                Node::Choice { options, fallback } => {
                    if let Some(fallback) = fallback {
                        id(fallback)
                            .and_then(|()| self.target(fallback))
                            .map_err(|e| at(e, "fallback"))?;
                    } else if !options.iter().any(|o| matches!(o.when, Cond::Always)) {
                        return Err(at(
                            Diagnostic::new("missing_fallback", "no unconditional option"),
                            "fallback",
                        ));
                    }
                    for o in options {
                        if o.label.trim().is_empty() {
                            return Err(at(Diagnostic::new("empty_label", "label"), &o.id));
                        }
                        self.target(&o.next).map_err(|e| at(e, &o.id))?;
                        self.condition(&o.when).map_err(|e| at(e, &o.id))?;
                        self.updates(&o.updates).map_err(|e| at(e, &o.id))?;
                    }
                }
                Node::Assign { next, updates } => {
                    self.updates(updates).map_err(|e| at(e, "updates"))?;
                    self.target(next).map_err(|e| at(e, "next"))?;
                }
                Node::Jump(next) => {
                    self.target(next).map_err(|e| at(e, "next"))?;
                }
                Node::Branch { cases, otherwise } => {
                    for (c, t) in cases {
                        self.condition(c).map_err(|e| at(e, "cases"))?;
                        self.target(t).map_err(|e| at(e, "cases"))?;
                    }
                    self.target(otherwise).map_err(|e| at(e, "otherwise"))?;
                }
                Node::End => (),
            }
        }
        Ok(())
    }
}
