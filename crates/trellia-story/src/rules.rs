//! UC-82 单章规则投影与显式等价改名。只处理已校验的声明和受限映射。
use crate::{
    Chapter, Diagnostic,
    source::{Cond, Decl, Node, Source, Update},
};
use ron::error::Error;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

#[derive(Serialize)]
struct Rules<'a> {
    start: &'a str,
    vars: &'a [(String, Decl)],
    nodes: Vec<(&'a str, Rule<'a>)>,
}

#[derive(Serialize, PartialEq)]
enum Rule<'a> {
    Line(&'a str),
    Choice(Vec<OptionRule<'a>>, Option<&'a str>),
    Branch(Vec<(&'a Cond, &'a str)>, &'a str),
    Assign(&'a [Update], &'a str),
    Jump(&'a str),
    End,
}

#[derive(Serialize, PartialEq)]
struct OptionRule<'a> {
    id: &'a str,
    when: &'a Cond,
    updates: &'a [Update],
    next: &'a str,
}

// 仅节点与选项共用改名表。变量及枚举成员即使同名也原样保留。
fn project<'a>(source: &'a Source, rename: impl Fn(&'a str) -> &'a str) -> Rules<'a> {
    let mut nodes = Vec::with_capacity(source.nodes.len());
    for (id, node) in &source.nodes {
        let rule = match node {
            Node::Line { next, .. } => Rule::Line(rename(next)),
            Node::Choice { options, fallback } => Rule::Choice(
                options
                    .iter()
                    .map(|o| OptionRule {
                        id: rename(&o.id),
                        when: &o.when,
                        updates: &o.updates,
                        next: rename(&o.next),
                    })
                    .collect(),
                fallback.as_deref().map(&rename),
            ),
            Node::Branch { cases, otherwise } => Rule::Branch(
                cases
                    .iter()
                    .map(|(test, next)| (test, rename(next)))
                    .collect(),
                rename(otherwise),
            ),
            Node::Assign { updates, next } => Rule::Assign(updates, rename(next)),
            Node::Jump(next) => Rule::Jump(rename(next)),
            Node::End => Rule::End,
        };
        nodes.push((rename(id), rule));
    }
    // 变量及枚举成员在章节接纳时已排序，改名后仅节点顺序可能改变。
    nodes.sort_unstable_by_key(|(id, _)| *id);
    Rules {
        start: rename(&source.start),
        vars: &source.vars,
        nodes,
    }
}

/// 紧凑的格式 1 规则串，作品、章、版本与展示字段不参与。对应 UC-82。
pub(crate) fn canonical(source: &Source) -> Result<String, Diagnostic> {
    ron::Options::default()
        .with_recursion_limit(160)
        .to_string(&project(source, |s| s))
        .map_err(|e| {
            Diagnostic::new("snapshot_rules", e.to_string()).at(&source.chapter, None, "rules")
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    format: u32,
    work: String,
    chapter: String,
    from: String,
    to: String,
    // 每章至多 256 个节点，每个节点至多 32 个选项。
    #[serde(deserialize_with = "crate::source::bounded::<_, _, 8448>")]
    ids: Vec<(String, String)>,
}

fn parse(bytes: &[u8]) -> Result<Mapping, Diagnostic> {
    if bytes.len() > 1024 * 1024 {
        return Err(Diagnostic::new("mapping_limit", "max=1048576"));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let valid = std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default();
        Diagnostic::input("mapping_parse", valid)
    })?;
    crate::depth::check(text).map_err(|e| {
        let (line, column) = e.position().unwrap_or((1, 1));
        Diagnostic::new("mapping_limit", "nesting max=48").located(line, column)
    })?;
    ron::Options::default()
        .with_recursion_limit(48)
        .from_str(text)
        .map_err(|e| {
            let (code, pos) = match &e.code {
                Error::Message(m) if m.starts_with("list_limit ") => {
                    ("mapping_limit", e.span.start)
                }
                Error::TrailingCharacters => ("mapping_parse", e.span.end),
                _ => ("mapping_parse", e.span.start),
            };
            Diagnostic::new(code, e.code.to_string()).located(pos.line, pos.col)
        })
}

fn names(source: &Source) -> BTreeSet<&str> {
    let mut ids = BTreeSet::new();
    for (id, node) in &source.nodes {
        ids.insert(id.as_str());
        if let Node::Choice { options, .. } = node {
            ids.extend(options.iter().map(|o| o.id.as_str()));
        }
    }
    ids
}

/// 校验单步版本对、显式双射与全部规则，成功后才返回已核实的改名表。对应 UC-82。
pub(crate) fn mapping(
    old: &Chapter,
    new: &Chapter,
    bytes: &[u8],
) -> Result<BTreeMap<String, String>, Diagnostic> {
    let (old, new) = (&old.source, &new.source);
    let err =
        |code, field| Diagnostic::new(code, "incompatible mapping").at(&old.chapter, None, field);
    let m = parse(bytes).map_err(|e| e.at(&old.chapter, None, "mapping"))?;
    if m.format != 1 {
        return Err(err("mapping_format", "format"));
    }
    for (field, valid) in [
        ("work", m.work == old.work && old.work == new.work),
        (
            "chapter",
            m.chapter == old.chapter && old.chapter == new.chapter,
        ),
        ("from", m.from == old.version),
        ("to", m.to == new.version && old.version != new.version),
    ] {
        if !valid {
            return Err(err("mapping_identity", field));
        }
    }
    let mut before = names(old);
    let mut after = names(new);
    let mut ids = BTreeMap::new();
    for (i, (from, to)) in m.ids.into_iter().enumerate() {
        if !before.remove(from.as_str()) || !after.remove(to.as_str()) {
            return Err(Diagnostic::new(
                "mapping_ids",
                format!("unknown or repeated pair at ids[{i}]"),
            )
            .at(&old.chapter, None, "ids"));
        }
        ids.insert(from, to);
    }
    if !before.is_empty() || !after.is_empty() {
        return Err(err("mapping_ids", "ids"));
    }
    // 引用已由章节校验，双射覆盖所有声明。按改名后的节点逐项核对种类和选项归属。
    let a = project(old, |id| &ids[id]);
    let b = project(new, |id| id);
    if a.start != b.start {
        return Err(err("mapping_rules", "start"));
    }
    if a.vars != b.vars {
        return Err(err("mapping_rules", "vars"));
    }
    if a.nodes.len() != b.nodes.len() {
        return Err(err("mapping_rules", "nodes"));
    }
    for (expected, actual) in a.nodes.iter().zip(&b.nodes) {
        if expected != actual {
            return Err(Diagnostic::new("mapping_rules", "different node rule").at(
                &new.chapter,
                Some(actual.0),
                "nodes",
            ));
        }
    }
    Ok(ids)
}
