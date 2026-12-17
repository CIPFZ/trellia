//! UC-84。只限制试读界面可接纳的文案，不改变纯章节的校验规则。
use super::{BodyFont, FontSource};
use crate::dialogue::FontError;
use std::collections::BTreeSet;
use trellia::story::{
    Chapter, DisplayField,
    FieldKind::{Body, Label, Speaker},
};
use unicode_segmentation::UnicodeSegmentation;

fn location(f: &DisplayField<'_>) -> String {
    format!("{} {:?} {}", f.node, f.kind, f.option.unwrap_or("-"))
}

fn visible(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c as u32,
            0xad | 0x034f | 0x061c | 0x115f..=0x1160 | 0x17b4..=0x17b5
            | 0x180b..=0x180f | 0x200b..=0x200f | 0x202a..=0x202e
            | 0x2060..=0x206f | 0x2800 | 0x3164 | 0xfe00..=0xfe0f
            | 0xfeff | 0xffa0 | 0xe0000..=0xe0fff
        )
}

pub(super) fn admit(c: &Chapter) -> Result<(), String> {
    let mut total = 0;
    let mut scalars = BTreeSet::new();
    let mut group = ("", 0, 0);
    for f in c.display_fields() {
        let error = |reason: &str, msg: &str| format!("display {reason} {} {msg}", location(&f));
        let t = f.text;
        let (bmax, nmax) = match f.kind {
            Speaker => (32, 8),
            Body => (512, 128),
            Label => (96, 24),
        };
        if t.len() > bmax {
            return Err(error("bytes", "字段字节数超限"));
        }
        if t.chars().any(|x| {
            ((x.is_control() && x != '\n') || matches!(x as u32, 0x2028..=0x202e | 0x2066..=0x2069))
                || (x == '\n' && f.kind != Body)
        }) {
            return Err(error("control", "不支持此控制符或换行"));
        }
        if !t.chars().any(visible) {
            return Err(error("invisible", "缺少可见字符"));
        }
        if t.graphemes(true).any(|g| g.len() > 32) {
            return Err(error("cluster", "单个字素超过 32 字节"));
        }
        let n: usize = t
            .split('\n')
            .map(|p| p.graphemes(true).count().max(1))
            .sum();
        if n > nmax {
            return Err(error("units", "字段字素或排版单位超限"));
        }
        if t.matches('\n').count() > 8 {
            return Err(error("lf", "正文超过 8 个换行符"));
        }
        if f.kind == Label {
            if f.node != group.0 {
                group = (f.node, 0, 0)
            }
            group.1 += t.len();
            group.2 += n;
            if group.1 > 512 || group.2 > 128 {
                return Err(error("group", "同组选项超过 512 字节或 128 字素"));
            }
        }
        total += t.len();
        if total > 65536 {
            return Err(error("total", "全章显示文案超过 64 KiB"));
        }
        scalars.extend(t.chars());
        if scalars.len() > 2048 {
            return Err(error("scalars", "全章不同字符超过 2048 个"));
        }
    }
    Ok(())
}

pub(super) fn font(
    chapter: &Chapter,
    source: FontSource,
    mut required: String,
) -> Result<BodyFont, String> {
    // 字面覆盖按字符集合检查，避免将全部声明拼成超长的单行交给字体探针。
    required.extend(
        chapter
            .display_texts()
            .flat_map(str::chars)
            .collect::<BTreeSet<_>>(),
    );
    let font = BodyFont::load(source, &required).map_err(|e| match e {
        FontError::Missing { chars, .. } => {
            let missing: BTreeSet<_> = chars.into_iter().collect();
            match chapter
                .display_fields()
                .find(|f| f.text.chars().any(|x| missing.contains(&x)))
            {
                Some(f) => format!("font missing {} 字体缺少该字段所需的字符", location(&f)),
                None => "font controls 字体不能完整显示固定用语".to_owned(),
            }
        }
        _ => "font unavailable 无法加载指定字体或字面".to_owned(),
    })?;
    check_ink(chapter, &font)?;
    Ok(font)
}

fn check_ink(c: &Chapter, font: &BodyFont) -> Result<(), String> {
    use trellia::egui::{Color32, FontFamily, FontId};
    trellia::egui_backend::inspect_font(&font.data, |view| {
        let supported = view
            .fonts
            .font(&FontFamily::Proportional)
            .characters()
            .keys()
            .copied()
            .collect::<BTreeSet<_>>();
        let mut checked = BTreeSet::new();
        for f in c.display_fields() {
            let size: f32 = match f.kind {
                Body => 40.,
                Label => 19.8,
                Speaker => 18.,
            };
            let err = |why: &str| format!("ink {} {why}", location(&f));
            for g in f.text.graphemes(true) {
                if g.chars().all(char::is_whitespace) {
                    continue;
                }
                if !checked.insert((size.to_bits(), g)) {
                    continue;
                }
                let mut ink = |t: &str| {
                    let m =
                        view.layout_no_wrap(t.into(), FontId::proportional(size), Color32::WHITE);
                    (
                        m.size().x > 0.
                            && m.mesh_bounds.is_finite()
                            && m.mesh_bounds.is_positive()
                            && m.rows
                                .iter()
                                .any(|r| !r.row.visuals.mesh.vertices.is_empty()),
                        m.size().x,
                    )
                };
                if !g.chars().any(|x| {
                    visible(x)
                        && !matches!(x as u32, 0x0300..=0x036f | 0x1f3fb..=0x1f3ff)
                        && supported.contains(&x)
                        && ink(&x.to_string()).0
                }) {
                    return Err(err("base 字素缺少可见基字符"));
                }
                let (drawn, w) = ink(g);
                if !drawn || w > 200. {
                    return Err(err("unit 字素不可见或过宽"));
                }
            }
            if f.kind == Speaker {
                let m =
                    view.layout_no_wrap(f.text.into(), FontId::proportional(size), Color32::WHITE);
                if m.size().x > 200. {
                    return Err(err("name 署名过宽"));
                }
            }
        }
        Ok(())
    })
    .map_err(|_| "ink probe 字体排版检查失败")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f2_checks_actual_ink_even_for_unreachable_fields() {
        let defs = trellia::egui::FontDefinitions::default();
        let bytes = defs.font_data["Ubuntu-Light"].font.to_vec();
        let font = BodyFont::from_bytes(bytes, FontSource::parse("memory"), "A").unwrap();
        let check = |label: &str| {
            let src = format!(
                r#"(format:1,work:"w",chapter:"c",version:"v",start:"E",vars:[],nodes:[
                ("E",End),("Z",Choice(options:[(id:"o",label:{label:?},next:"E")]))])"#
            );
            let chapter = Chapter::from_ron(src.as_bytes()).unwrap();
            admit(&chapter).unwrap();
            check_ink(&chapter, &font)
        };
        check("A\u{301}").unwrap();
        for label in ["\u{301}", "\u{10ffff}"] {
            let err = check(label).unwrap_err();
            assert!(err.starts_with("ink Z Label o base "), "{err}");
        }
    }
}
