//! Trellia Animator 单窗口桌面入口（ADR-037，UC-20、25、40）。
#![forbid(unsafe_code)]
#[cfg(test)]
mod desktop_tests;
mod workbench;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use workbench::Workbench;

fn font(path: &Path, index: u32) -> Result<egui::FontDefinitions, String> {
    let mut data = egui::FontData::from_owned(std::fs::read(path).map_err(|e| e.to_string())?);
    data.index = index;
    let data = Arc::new(data);
    // 静态界面的中文覆盖。动态文件名仍取决于本机字体。
    const REQUIRED: &str = concat!(
        "目录浏览检查器只读未选择作品文件夹搜索文件名还没有打开当前启动位置列出",
        "上级返回父目录输入路径或也可以将它拖入工作台无法取消请选择普通文件",
        "画布视图缩放点击数值百分比平移透明棋盘背景切换复位回到原点并恢复",
        "显示折叠左右栏信息在中一项查看详情进入大小字节操作动双指滑捏合滚轮",
        "匹配筛选素材空仅没有超过较的子目录，。"
    );
    let missing = trellia_egui::inspect_font(&data, |view| {
        let missing = {
            let mut family = view.fonts.font(&egui::FontFamily::Proportional);
            let chars = family.characters();
            REQUIRED.chars().find(|c| !chars.contains_key(c))
        };
        let _ = view.layout_no_wrap(
            REQUIRED.to_owned(),
            egui::FontId::proportional(14.),
            egui::Color32::WHITE,
        );
        missing
    })?;
    if let Some(ch) = missing {
        return Err(format!("缺少字形 {ch}"));
    }
    let name = trellia_egui::CJK_FONT_NAME;
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(name.into(), data);
    // ADR-031：比例字体的汉字与数字使用同一主字面，避免回退时基线错位。
    defs.families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, name.into());
    defs.families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push(name.into());
    Ok(defs)
}

fn font_face(path: PathBuf) -> (PathBuf, u32) {
    if let Some((file, suffix)) = path.to_str().and_then(|p| p.rsplit_once('#'))
        && let Ok(index) = suffix.parse()
    {
        return (PathBuf::from(file), index);
    }
    (path, 0)
}

fn fonts(custom: Option<PathBuf>) -> Result<egui::FontDefinitions, String> {
    if let Some(path) = custom {
        let (path, index) = font_face(path);
        return font(&path, index).map_err(|e| format!("{}#{index}: {e}", path.display()));
    }
    #[cfg(target_os = "macos")]
    let candidates = [
        ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
        ("/System/Library/Fonts/STHeiti Light.ttc", 0),
    ];
    #[cfg(windows)]
    let candidates = [
        (r"C:\Windows\Fonts\msyh.ttc", 0),
        (r"C:\Windows\Fonts\simsun.ttc", 0),
    ];
    #[cfg(not(any(windows, target_os = "macos")))]
    let candidates = [
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        (
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            2,
        ),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
    ];
    let mut errors = Vec::new();
    for (path, index) in candidates {
        match font(Path::new(path), index) {
            Ok(defs) => return Ok(defs),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    Err(format!(
        "未找到可用中文字体，请用 --font 指定字体文件\n{}",
        errors.join("\n")
    ))
}

impl eframe::App for Workbench {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.filter_input(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut custom = None;
    let mut directory = None;
    while let Some(arg) = args.next() {
        if arg == "--font" {
            custom = Some(PathBuf::from(args.next().ok_or("--font 需要字体路径")?));
        } else if arg == "--help" {
            println!("trellia-animator [--font 字体文件[#字面索引]] [目录或文件]");
            return Ok(());
        } else if directory.is_none() && !arg.to_string_lossy().starts_with('-') {
            directory = Some(PathBuf::from(arg));
        } else {
            return Err("参数错误，请用 --help 查看用法".into());
        }
    }
    let defs = fonts(custom)?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280., 800.])
            .with_min_inner_size([720., 480.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Trellia Animator",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(defs);
            let mut app = Workbench::new(&cc.egui_ctx);
            if let Some(path) = directory {
                app.navigate(path);
            }
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
