//! 运行：`cargo run -p hello_window --example dialogue -- [--font 路径[#索引]] [--live]`
//!
//! 未指定字体时依次尝试环境变量 `TRELLIA_DIALOGUE_FONT` 与常见系统中文字体位置。

use hello_window::dialogue::{self, BodyFont, DialogueConfig, FontSource};

fn main() {
    let mut font = None;
    let mut freeze = true;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--font" => font = args.next(),
            "--live" => freeze = false,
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
    let app = dialogue::build_app(DialogueConfig {
        font: Some(font),
        freeze,
    });
    if let Err(e) = trellia::run_egui(app, cfg) {
        eprintln!("dialogue: {e:#}");
        std::process::exit(1);
    }
}
