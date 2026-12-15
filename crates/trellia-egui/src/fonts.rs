//! 追加字体（游戏 spec E-1，ADR-010）：把一个 TTF / OTF 作为回退字体加入 egui 的比例与等宽字体族。
//!
//! `DrawList` 文字与 egui 控件共用同一个 egui 上下文，因此两者都能显示该字体中的字形（如中文）。
//! 打开窗口前先在独立线程中解析一次（ADR-034），解析通过的数据原样放入字体定义，不再复制。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontFamily, Fonts, FontsView, TextOptions};

/// 追加字体在 `FontDefinitions` 中的名字。
pub const CJK_FONT_NAME: &str = "trellia-extra";

/// 预检时该字面在只含它自己的字体集中的名字。
const PROBE_NAME: &str = "trellia-font-probe";

/// 字体预检失败：文件不可读，或 epaint 无法解析（ADR-034）。对应 UC-25。
#[derive(Debug)]
pub enum FontIssue {
    /// 文件不可读。
    Read {
        /// 字体路径。
        path: PathBuf,
        /// 底层 I/O 错误。
        source: std::io::Error,
    },
    /// epaint 解析时 panic，或字体没有任何字符映射。
    Parse {
        /// 字体路径。
        path: PathBuf,
        /// 字体集合中的字面索引。
        index: u32,
        /// 解析器给出的原因。
        detail: String,
    },
}

impl std::fmt::Display for FontIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "读取字体失败 {}: {source}", path.display()),
            Self::Parse {
                path,
                index,
                detail,
            } => write!(f, "字体无法解析 {}#{index}: {detail}", path.display()),
        }
    }
}

impl std::error::Error for FontIssue {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { .. } => None,
        }
    }
}

/// 在独立线程中用 epaint 解析 `data`，再把只含该字面的字体视图交给 `inspect`（ADR-034）。
/// 比例与等宽字体族都只绑定该字面，`view.fonts.font(&FontFamily::Proportional)` 即可读取其字符映射。
/// 对应 UC-25。
///
/// 解析与 `inspect` 在同一线程、同一次解析中完成，数据以 `Arc` 共享，不复制字体字节。
///
/// 隔离范围：只拦截该线程中的 panic（epaint 遇到无法解析的字体会 panic，要求 `panic = "unwind"`）。
/// 不防护进程中止、栈溢出、死循环或内存耗尽，不承诺能处理任意异常或恶意字体文件。
/// skrifa 延迟读取字体表，损坏文件未必在解析时 panic，因此字符映射为空也视为失败。
///
/// # Errors
///
/// 返回失败原因：解析器 panic 的消息、字符映射为空，或无法启动检查线程。
pub fn inspect_font<R: Send>(
    data: &Arc<FontData>,
    inspect: impl FnOnce(&mut FontsView<'_>) -> R + Send,
) -> Result<R, String> {
    std::thread::scope(|scope| {
        let probe = std::thread::Builder::new()
            .name("font-probe".into())
            .spawn_scoped(scope, || {
                let mut defs = FontDefinitions::empty();
                defs.font_data
                    .insert(PROBE_NAME.to_owned(), Arc::clone(data));
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    defs.families.insert(family, vec![PROBE_NAME.to_owned()]);
                }
                let mut fonts = Fonts::new(TextOptions::default(), defs);
                let mut view = fonts.with_pixels_per_point(1.0);
                if view
                    .fonts
                    .font(&FontFamily::Proportional)
                    .characters()
                    .is_empty()
                {
                    return Err("字体没有可用的字符映射".to_owned());
                }
                Ok(inspect(&mut view))
            })
            .map_err(|e| format!("无法启动字体检查线程: {e}"))?;
        probe.join().map_err(|p| panic_text(p.as_ref()))?
    })
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "解析器异常终止".into())
}

/// 读取并预检 `RunConfig.font_path`。只在配置了额外字体时调用。
pub(crate) fn load_extra(path: &Path) -> Result<Arc<FontData>, FontIssue> {
    let bytes = std::fs::read(path).map_err(|source| FontIssue::Read {
        path: path.to_owned(),
        source,
    })?;
    let data = Arc::new(FontData::from_owned(bytes));
    inspect_font(&data, |_| ()).map_err(|detail| FontIssue::Parse {
        path: path.to_owned(),
        index: data.index,
        detail,
    })?;
    Ok(data)
}

/// 在 egui 默认字体之后追加 `bytes` 作为回退字体（默认字体缺字时使用）。不解析字体。
#[must_use]
pub fn font_definitions(bytes: Vec<u8>) -> egui::FontDefinitions {
    definitions(Arc::new(FontData::from_owned(bytes)))
}

fn definitions(data: Arc<FontData>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(CJK_FONT_NAME.to_owned(), data);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push(CJK_FONT_NAME.to_owned());
    }
    fonts
}

/// 后端在创建窗口时调用：安装已通过预检的追加字体。
pub(crate) fn setup_fonts(ctx: &egui::Context, data: Arc<FontData>) {
    ctx.set_fonts(definitions(data));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ubuntu() -> Vec<u8> {
        egui::FontDefinitions::default().font_data["Ubuntu-Light"]
            .font
            .to_vec()
    }

    fn target_dir() -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/font-preflight");
        std::fs::create_dir_all(&dir).expect("创建测试目录");
        dir
    }

    fn written(name: &str, bytes: &[u8]) -> PathBuf {
        let path = target_dir().join(name);
        std::fs::write(&path, bytes).expect("写入测试字体");
        path
    }

    #[test]
    fn extra_font_is_fallback_in_both_families() {
        let defaults = egui::FontDefinitions::default();
        let fonts = font_definitions(vec![1, 2, 3]);
        assert!(fonts.font_data.contains_key(CJK_FONT_NAME));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let list = &fonts.families[&family];
            assert_eq!(
                list.last().map(String::as_str),
                Some(CJK_FONT_NAME),
                "追加在末尾作为回退"
            );
            assert_eq!(
                list[..list.len() - 1],
                defaults.families[&family][..],
                "默认字体及顺序保持不变"
            );
        }
    }

    #[test]
    fn valid_font_passes_and_is_installed_without_copy() {
        let path = written("valid.ttf", &ubuntu());
        let data = load_extra(&path).expect("正常字体");
        let defs = definitions(Arc::clone(&data));
        assert!(
            Arc::ptr_eq(&defs.font_data[CJK_FONT_NAME], &data),
            "同一份数据"
        );
        // inspect 看到的是该字面自己的字符映射。
        let count = inspect_font(&data, |view| {
            view.fonts
                .font(&FontFamily::Proportional)
                .characters()
                .len()
        })
        .unwrap();
        assert!(count > 100);
    }

    #[test]
    fn unreadable_empty_truncated_and_corrupt_fonts_fail_with_path() {
        let missing = target_dir().join("missing.ttf");
        let _ = std::fs::remove_file(&missing);
        let err = load_extra(&missing).unwrap_err();
        assert!(matches!(err, FontIssue::Read { .. }), "{err}");
        assert!(err.to_string().contains("missing.ttf"));
        assert!(std::error::Error::source(&err).is_some());

        let dir = target_dir();
        let err = load_extra(&dir).unwrap_err();
        assert!(
            matches!(err, FontIssue::Read { .. }),
            "目录不可作字体读取：{err}"
        );

        let mut corrupt = vec![0, 1, 0, 0, 0, 9, 0, 0];
        corrupt.extend(std::iter::repeat_n(0xAB, 64));
        for (name, bytes) in [
            ("empty.ttf", Vec::new()),
            ("truncated.ttf", ubuntu()[..512].to_vec()),
            ("corrupt.ttf", corrupt),
        ] {
            let err = load_extra(&written(name, &bytes)).unwrap_err();
            match &err {
                FontIssue::Parse { path, index, .. } => {
                    assert!(path.ends_with(name));
                    assert_eq!(*index, 0);
                }
                FontIssue::Read { .. } => panic!("{name}: {err}"),
            }
            assert!(err.to_string().contains(name), "{err}");
        }
    }

    #[test]
    fn inspect_runs_once_on_the_parsed_face() {
        let data = Arc::new(FontData::from_owned(ubuntu()));
        let calls = std::sync::atomic::AtomicU32::new(0);
        let has_a = inspect_font(&data, |view| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            view.fonts
                .font(&FontFamily::Proportional)
                .characters()
                .contains_key(&'a')
        })
        .unwrap();
        assert!(has_a);
        assert_eq!(calls.into_inner(), 1);
        assert_eq!(Arc::strong_count(&data), 1, "检查线程结束后不再持有数据");
    }
}
