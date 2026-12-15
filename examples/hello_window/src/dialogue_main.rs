//! 运行：`cargo run -p hello_window --example dialogue -- [--font 路径[#索引]] [--live] [--shared-keys]`
//!
//! 未指定字体时依次尝试环境变量 `TRELLIA_DIALOGUE_FONT` 与常见系统中文字体位置。
//! `--live` 阅读时不冻结模拟；`--shared-keys` 让按键照常交给游戏，对话只用鼠标推进。
//! `--capture 目录` 按固定脚本注入按键、改变窗口并截图后自动退出（验收用）：
//! 核对不符退出码 2，截图或出帧超时退出码 3。

mod dialogue_capture;

use hello_window::dialogue::{self, BodyFont, DialogueConfig, FontSource, KeyboardPolicy};

fn main() {
    let mut font = None;
    let mut freeze = true;
    let mut keyboard = KeyboardPolicy::Exclusive;
    let mut capture = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--font" => font = args.next(),
            "--live" => freeze = false,
            "--shared-keys" => keyboard = KeyboardPolicy::Shared,
            "--capture" => capture = args.next().map(std::path::PathBuf::from),
            other => {
                eprintln!("dialogue: 未知参数 {other}");
                std::process::exit(2);
            }
        }
    }
    let Some(source) = FontSource::discover(font.as_deref()) else {
        eprintln!(
            "dialogue: 需要中文字体。用 --font 路径[#索引] 或环境变量 {} 指定 TTF/OTF/TTC 文件",
            dialogue::FONT_ENV
        );
        std::process::exit(1);
    };
    let font = match BodyFont::load(source, &dialogue::required_text()) {
        Ok(font) => font,
        Err(e) => {
            eprintln!("dialogue: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "dialogue: 正文字体 {}#{}",
        font.source().path.display(),
        font.source().index
    );
    let cfg = trellia::RunConfig {
        title: "雾里的回信".into(),
        logical_size: dialogue::LOGICAL,
        ..trellia::RunConfig::default()
    };
    let mut app = dialogue::build_app(DialogueConfig {
        font: Some(font),
        freeze,
        keyboard,
    });
    // 截图模式的看门狗在 main 返回前一直有效。
    let mut _watchdog = None;
    if let Some(dir) = capture {
        _watchdog = Some(dialogue_capture::watchdog(dialogue_capture::WATCHDOG));
        if let Err(e) = dialogue_capture::prepare(&dir) {
            eprintln!("dialogue: 截图目录不可写 {}: {e}", dir.display());
            std::process::exit(1);
        }
        app.insert_resource(dialogue_capture::Capture::new(dir));
        trellia::scene::add_ui_hook(&mut app, dialogue_capture::hook);
    }
    if let Err(e) = trellia::run_egui(app, cfg) {
        eprintln!("dialogue: {e:#}");
        std::process::exit(1);
    }
}
