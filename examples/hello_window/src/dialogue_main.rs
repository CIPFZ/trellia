//! 运行：`cargo run -p hello_window --example dialogue -- [--font 路径[#索引]] [--live] [--shared-keys]`
//!
//! 编译 story 功能后可传入 `--story` 阅读内置章，不能与截图模式混用。
//! 未指定字体时依次尝试环境变量 `TRELLIA_DIALOGUE_FONT` 与常见系统中文字体位置。
//! `--live` 阅读时不冻结模拟；`--shared-keys` 让按键照常交给游戏，对话只用鼠标推进。
//! `--capture 目录` 按固定脚本注入按键、改变窗口并截图后自动退出（验收用）：
//! 核对不符退出码 2，截图或出帧超时退出码 3。

mod dialogue_capture;

use hello_window::dialogue::{self, BodyFont, DialogueConfig, FontSource, KeyboardPolicy};

struct Options {
    font: Option<String>,
    freeze: bool,
    keyboard: KeyboardPolicy,
    capture: Option<std::path::PathBuf>,
    story: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut opts = Options {
        font: None,
        freeze: true,
        keyboard: KeyboardPolicy::Exclusive,
        capture: None,
        story: false,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--font" | "--capture" => {
                let value = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.starts_with("--"))
                    .ok_or_else(|| format!("{arg} 需要路径"))?;
                if arg == "--font" {
                    opts.font = Some(value)
                } else {
                    opts.capture = Some(value.into())
                }
            }
            "--live" => opts.freeze = false,
            "--shared-keys" => opts.keyboard = KeyboardPolicy::Shared,
            "--story" if !cfg!(feature = "story") => {
                return Err("请用 --features story 编译后再指定 --story".into());
            }
            "--story" if opts.story => return Err("--story 不能重复指定".into()),
            "--story" => opts.story = true,
            other => return Err(format!("未知参数 {other}")),
        }
    }
    if opts.story && opts.capture.is_some() {
        return Err("--story 与 --capture 不能同时使用".into());
    }
    Ok(opts)
}

fn build(source: FontSource, opts: &Options) -> Result<trellia::prelude::App, String> {
    #[cfg(feature = "story")]
    if opts.story {
        return dialogue::build_story_app(source, opts.freeze, opts.keyboard);
    }
    let font = BodyFont::load(source, &dialogue::required_text()).map_err(|e| e.to_string())?;
    Ok(dialogue::build_app(DialogueConfig {
        font: Some(font),
        freeze: opts.freeze,
        keyboard: opts.keyboard,
    }))
}

fn main() {
    let opts = parse_args(std::env::args().skip(1)).unwrap_or_else(|err| {
        eprintln!("dialogue: {err}");
        std::process::exit(2);
    });
    let Some(source) = FontSource::discover(opts.font.as_deref()) else {
        eprintln!(
            "dialogue: 需要中文字体。用 --font 路径[#索引] 或环境变量 {} 指定 TTF/OTF/TTC 文件",
            dialogue::FONT_ENV
        );
        std::process::exit(1);
    };
    eprintln!(
        "dialogue: 正文字体 {}#{}",
        source.path.display(),
        source.index
    );
    let mut app = build(source, &opts).unwrap_or_else(|err| {
        eprintln!("dialogue: {err}");
        std::process::exit(1);
    });
    let cfg = trellia::RunConfig {
        title: "雾里的回信".into(),
        logical_size: dialogue::LOGICAL,
        ..trellia::RunConfig::default()
    };
    // 截图模式的看门狗在 main 返回前一直有效。
    let mut _watchdog = None;
    if let Some(dir) = opts.capture {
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

#[cfg(test)]
mod cli_tests {
    use super::*;
    #[test]
    fn story_option_is_explicit_and_embedded() {
        assert!(!parse_args(std::iter::empty()).unwrap().story);
        assert_eq!(
            parse_args(["--story".into()]).is_ok(),
            cfg!(feature = "story")
        );
        for args in [
            "--story a.ron",
            "--story --story",
            "--story --capture path",
            "--capture path --story",
            "--font --story",
            "--capture --story",
        ] {
            assert!(
                parse_args(args.split_whitespace().map(str::to_owned)).is_err(),
                "{args}"
            );
        }
    }
}
