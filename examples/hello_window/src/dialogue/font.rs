//! 正文字体：来源、隔离解析与安装（K2“字体从哪里来”，ADR-031 第 11 条）。
//!
//! 仓库不带字体。显式路径优先，其次环境变量，最后探测常见系统位置。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use trellia::egui;

/// 正文字体族名。中文字体在前，egui 默认字体在后作为回退。
pub(crate) const BODY_FAMILY: &str = "trellia-dialogue";
/// 追加字体在 `FontDefinitions` 中的名字。
const FONT_NAME: &str = "trellia-dialogue-cjk";
/// 指定字体的环境变量，格式同 `--font`。
pub const FONT_ENV: &str = "TRELLIA_DIALOGUE_FONT";

/// 常见系统中文字体位置（只读探测，不复制、不提交）。
const SYSTEM_FONTS: &[&str] = &[
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "/System/Library/Fonts/PingFang.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\simsun.ttc",
];

/// 字体文件与字面索引。对应 UC-25。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSource {
    /// 文件路径。
    pub path: PathBuf,
    /// TTC 中的字面索引。
    pub index: u32,
}

impl FontSource {
    /// 解析 `路径[#索引]`。对应 UC-25。
    #[must_use]
    pub fn parse(spec: &str) -> Self {
        match spec.rsplit_once('#') {
            Some((path, index)) if index.parse::<u32>().is_ok() => Self {
                path: PathBuf::from(path),
                index: index.parse().unwrap_or(0),
            },
            _ => Self {
                path: PathBuf::from(spec),
                index: 0,
            },
        }
    }

    /// 按“显式 → 环境变量 → 系统位置”选择字体。全部缺失时返回 `None`。对应 UC-25。
    #[must_use]
    pub fn discover(explicit: Option<&str>) -> Option<Self> {
        if let Some(spec) = explicit {
            return Some(Self::parse(spec));
        }
        if let Ok(spec) = std::env::var(FONT_ENV)
            && !spec.is_empty()
        {
            return Some(Self::parse(&spec));
        }
        SYSTEM_FONTS
            .iter()
            .map(Path::new)
            .find(|p| p.is_file())
            .map(|p| Self {
                path: p.to_path_buf(),
                index: 0,
            })
    }
}

/// 字体问题。对应 UC-25、UC-32。
#[derive(Debug)]
pub enum FontError {
    /// 文件不可读。
    Read {
        /// 文件路径。
        path: PathBuf,
        /// 原始错误。
        error: std::io::Error,
    },
    /// 文件可读，但渲染所用解析器无法解析或排版时失败。
    Parse {
        /// 文件路径。
        path: PathBuf,
        /// 字面索引。
        index: u32,
        /// 解析器报告。
        detail: String,
    },
    /// 必需文案中有字体缺少的字符，按字符聚合。
    Missing {
        /// 文件路径。
        path: PathBuf,
        /// 缺字（去重、按码位排序）。
        chars: Vec<char>,
    },
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, error } => write!(f, "读取字体失败 {}: {error}", path.display()),
            Self::Parse {
                path,
                index,
                detail,
            } => write!(f, "字体无法解析 {}#{index}: {detail}", path.display()),
            Self::Missing { path, chars } => {
                let list: String = chars.iter().collect();
                write!(
                    f,
                    "字体缺少 {} 个必需字符 {}: {list}",
                    chars.len(),
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for FontError {}

/// 已通过验证的字体数据。对应 UC-25。
#[derive(Clone, Debug)]
pub struct BodyFont {
    pub(crate) data: Arc<egui::FontData>,
    pub(crate) source: FontSource,
}

impl BodyFont {
    /// 读取并验证：在独立线程中用 epaint 解析该字面，并实际排版 `required` 的每个字符。
    /// 解析器 panic 视为解析失败（K2 失败路径）。
    ///
    /// # Errors
    ///
    /// 文件不可读、解析失败或缺少 `required` 中的字符。
    pub fn load(source: FontSource, required: &str) -> Result<Self, FontError> {
        let bytes = std::fs::read(&source.path).map_err(|error| FontError::Read {
            path: source.path.clone(),
            error,
        })?;
        Self::from_bytes(bytes, source, required)
    }

    /// 同 [`Self::load`]，数据来自内存。对应 UC-25。
    ///
    /// # Errors
    ///
    /// 解析失败或缺字。
    pub fn from_bytes(
        bytes: Vec<u8>,
        source: FontSource,
        required: &str,
    ) -> Result<Self, FontError> {
        let mut data = egui::FontData::from_owned(bytes);
        data.index = source.index;
        let data = Arc::new(data);
        let probe = data.clone();
        let text = required.to_owned();
        let result = std::thread::Builder::new()
            .name("font-probe".into())
            .spawn(move || probe_font(&probe, &text))
            .map_err(|e| e.to_string())
            .and_then(|h| h.join().map_err(|p| panic_text(p.as_ref())))
            .and_then(|r| r);
        let parse = |detail| FontError::Parse {
            path: source.path.clone(),
            index: source.index,
            detail,
        };
        match result {
            Ok(missing) if missing.is_empty() => Ok(Self { data, source }),
            Ok(chars) => Err(FontError::Missing {
                path: source.path.clone(),
                chars,
            }),
            Err(detail) => Err(parse(detail)),
        }
    }

    /// 来源。对应 UC-25。
    #[must_use]
    pub fn source(&self) -> &FontSource {
        &self.source
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "解析器异常终止".into())
}

// 在探测线程中运行：只用该字面构建字体集，按其字符映射核对必需字符，并整串排版一次以触发
// 字形读取。epaint 的 `has_glyph` 在单字面族中把“由替代字面提供”与“缺字”混为一谈
// （替代字面就是该字面本身），因此直接读字符映射。没有任何映射视为解析失败。
fn probe_font(data: &Arc<egui::FontData>, required: &str) -> Result<Vec<char>, String> {
    use egui::epaint::text::{FontDefinitions, FontFamily, FontId, Fonts, TextOptions};
    let mut defs = FontDefinitions::empty();
    defs.font_data.insert(FONT_NAME.into(), data.clone());
    defs.families
        .insert(FontFamily::Proportional, vec![FONT_NAME.into()]);
    defs.families
        .insert(FontFamily::Monospace, vec![FONT_NAME.into()]);
    let mut fonts = Fonts::new(TextOptions::default(), defs);
    let mut view = fonts.with_pixels_per_point(1.0);
    let mut missing: Vec<char> = {
        let mut family = view.fonts.font(&FontFamily::Proportional);
        let covered = family.characters();
        if covered.is_empty() {
            return Err("字体没有可用的字符映射".into());
        }
        required
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control() && !is_format(*c))
            .filter(|c| !covered.contains_key(c))
            .collect()
    };
    missing.sort_unstable();
    missing.dedup();
    let _ = view.layout_no_wrap(
        required.to_owned(),
        FontId::proportional(16.0),
        egui::Color32::WHITE,
    );
    Ok(missing)
}

// 组合附加符号、ZWJ、变体选择符等不单独要求字形。
fn is_format(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF)
}

/// 构建字体定义：保留默认比例与等宽族，末尾追加中文字体；另建正文字体族，中文字体在前。
pub(crate) fn definitions(font: Option<&BodyFont>) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let defaults = defs
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut body = Vec::new();
    if let Some(font) = font {
        defs.font_data.insert(FONT_NAME.into(), font.data.clone());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            defs.families
                .entry(family)
                .or_default()
                .push(FONT_NAME.into());
        }
        body.push(FONT_NAME.to_owned());
    }
    body.extend(defaults);
    defs.families
        .insert(egui::FontFamily::Name(BODY_FAMILY.into()), body);
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_font_bytes() -> Vec<u8> {
        let defs = egui::FontDefinitions::default();
        defs.font_data["Ubuntu-Light"].font.to_vec()
    }

    fn src(name: &str) -> FontSource {
        FontSource {
            path: PathBuf::from(name),
            index: 0,
        }
    }

    #[test]
    fn parse_spec_and_discovery_order() {
        assert_eq!(FontSource::parse("a.ttc#2").index, 2);
        assert_eq!(FontSource::parse("a#b.ttf").path, PathBuf::from("a#b.ttf"));
        assert_eq!(
            FontSource::discover(Some("x.ttf")).map(|s| s.path),
            Some(PathBuf::from("x.ttf"))
        );
    }

    #[test]
    fn unreadable_font_is_read_error() {
        let err = BodyFont::load(src("/nonexistent/trellia/none.ttf"), "字").unwrap_err();
        assert!(matches!(err, FontError::Read { .. }), "{err}");
        assert!(err.to_string().contains("none.ttf"));
    }

    #[test]
    fn corrupt_font_is_isolated_parse_error() {
        // 文件可读、文件头像 TrueType，但表目录损坏。
        let mut bytes = vec![0, 1, 0, 0, 0, 9, 0, 0];
        bytes.extend(std::iter::repeat_n(0xAB, 64));
        let err = BodyFont::from_bytes(bytes, src("bad.ttf"), "字").unwrap_err();
        assert!(matches!(err, FontError::Parse { .. }), "{err}");
        let truncated = default_font_bytes()[..512].to_vec();
        let err = BodyFont::from_bytes(truncated, src("cut.ttf"), "a").unwrap_err();
        assert!(matches!(err, FontError::Parse { .. }), "{err}");
        let err = BodyFont::from_bytes(Vec::new(), src("empty.ttf"), "a").unwrap_err();
        assert!(matches!(err, FontError::Parse { .. }), "{err}");
    }

    #[test]
    fn valid_font_reports_missing_chars_aggregated() {
        let ok = BodyFont::from_bytes(default_font_bytes(), src("ubuntu.ttf"), "Hello é").unwrap();
        assert_eq!(ok.source().path, PathBuf::from("ubuntu.ttf"));
        let err = BodyFont::from_bytes(default_font_bytes(), src("ubuntu.ttf"), "a小狐小 狐")
            .unwrap_err();
        match err {
            FontError::Missing { chars, .. } => assert_eq!(chars, ['小', '狐']),
            e => panic!("{e}"),
        }
    }

    #[test]
    fn definitions_keep_default_order_and_add_body_family() {
        let defaults = egui::FontDefinitions::default();
        let font = BodyFont::from_bytes(default_font_bytes(), src("u.ttf"), "a").unwrap();
        let defs = definitions(Some(&font));
        let prop = &defs.families[&egui::FontFamily::Proportional];
        assert_eq!(
            prop[..prop.len() - 1],
            defaults.families[&egui::FontFamily::Proportional]
        );
        let body = &defs.families[&egui::FontFamily::Name(BODY_FAMILY.into())];
        assert_eq!(body[0], FONT_NAME);
        let plain = definitions(None);
        assert_eq!(
            plain.families[&egui::FontFamily::Name(BODY_FAMILY.into())],
            defaults.families[&egui::FontFamily::Proportional]
        );
    }
}
