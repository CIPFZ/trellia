//! 运行：`cargo run -p hello_window --example dialogue -- [--font 路径[#索引]] [--live] [--shared-keys]`
//!
//! 编译 story 后用 `--story` 阅读内置章或用 `--story-file <章节.ron>` 试读本地章（UC-84）。
//! 仅内置章可追加 `--save-dir <已有专用目录的绝对路径>` 启用本地手动槽（UC-85）。
//! 单独使用 `--game-profile <已有专用本地目录的绝对路径>` 自动保存阅读位置和引路灯（UC-86）。
//! 各剧情入口互斥，均不能与截图模式混用。
//! 未指定字体时依次尝试环境变量 `TRELLIA_DIALOGUE_FONT` 与常见系统中文字体位置。
//! `--live` 阅读时不冻结模拟；`--shared-keys` 让按键照常交给游戏，对话只用鼠标推进。
//! `--capture 目录` 按固定脚本注入按键、改变窗口并截图后自动退出（验收用）：
//! 核对不符退出码 2，截图或出帧超时退出码 3。

mod dialogue_capture;
#[cfg(feature = "story")]
#[path = "dialogue/story_host/profile/store/path.rs"]
mod profile_path;
#[cfg(feature = "story")]
mod story_file;
use std::{ffi::OsString, path::PathBuf};
#[cfg(all(feature = "story", test))]
use story_file::bounded_input;
#[cfg(feature = "story")]
use story_file::read_preview;

use hello_window::dialogue::{self, BodyFont, DialogueConfig, FontSource, KeyboardPolicy};

struct Options {
    font: Option<String>,
    freeze: bool,
    keyboard: KeyboardPolicy,
    capture: Option<PathBuf>,
    preview: Option<PathBuf>,
    story: bool,
    save_dir: Option<PathBuf>,
    game_profile: Option<PathBuf>,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut opts = Options {
        font: None,
        freeze: true,
        keyboard: KeyboardPolicy::Exclusive,
        capture: None,
        preview: None,
        story: false,
        save_dir: None,
        game_profile: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.to_str().ok_or("未知参数")?;
        match arg {
            "--story" | "--story-file" | "--save-dir" | "--game-profile"
                if !cfg!(feature = "story") =>
            {
                return Err("请用 --features story 编译后再指定剧情入口".into());
            }
            "--story" if opts.story => return Err("--story 不能重复指定".into()),
            "--story" => opts.story = true,
            "--story-file" if opts.preview.is_some() => {
                return Err("--story-file 不能重复指定".into());
            }
            "--save-dir" if opts.save_dir.is_some() => return Err("--save-dir 不能重复指定".into()),
            "--game-profile" if opts.game_profile.is_some() => {
                return Err("--game-profile 不能重复指定".into());
            }
            "--font" | "--capture" | "--story-file" | "--save-dir" | "--game-profile" => {
                let value = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.as_encoded_bytes().starts_with(b"--"))
                    .ok_or_else(|| format!("{arg} 需要路径"))?;
                match arg {
                    "--font" => {
                        opts.font = Some(value.into_string().map_err(|_| "字体路径必须为 Unicode")?)
                    }
                    "--capture" => opts.capture = Some(value.into()),
                    "--save-dir" => opts.save_dir = Some(value.into()),
                    "--game-profile" => opts.game_profile = Some(value.into()),
                    _ => opts.preview = Some(value.into()),
                }
            }
            "--live" => opts.freeze = false,
            "--shared-keys" => opts.keyboard = KeyboardPolicy::Shared,
            _ => return Err("未知参数或多余路径".into()),
        }
    }
    #[cfg(feature = "story")]
    if let Some(dir) = &opts.game_profile {
        if opts.story || opts.preview.is_some() || opts.save_dir.is_some() || opts.capture.is_some()
        {
            return Err(
                "--game-profile 不能与其他剧情入口、--save-dir 或 --capture 同时使用".into(),
            );
        }
        if !profile_path::valid_path(dir) {
            return Err("--game-profile 需指定已有专用本地目录的绝对路径".into());
        }
    }
    if opts.story && opts.preview.is_some() {
        return Err("--story 与 --story-file 不能同时使用".into());
    }
    if (opts.story || opts.preview.is_some()) && opts.capture.is_some() {
        return Err("剧情入口与 --capture 不能同时使用".into());
    }
    if let Some(dir) = &opts.save_dir
        && (!opts.story || !dir.is_absolute())
    {
        return Err("--save-dir 仅与 --story 一起使用，需指定已有专用目录的绝对路径".into());
    }
    Ok(opts)
}

fn build(opts: &Options) -> Result<trellia::prelude::App, String> {
    #[cfg(feature = "story")]
    if let Some(path) = &opts.preview {
        let chapter = read_preview(path)?;
        let source = FontSource::discover(opts.font.as_deref())
            .ok_or("font unavailable，请用 --font 指定中文字体")?;
        return dialogue::build_story_app_with(
            source,
            opts.freeze,
            opts.keyboard,
            dialogue::Launch::Preview(chapter.into()),
        );
    }
    let source = FontSource::discover(opts.font.as_deref()).ok_or_else(|| {
        format!(
            "需要中文字体。用 --font 路径[#索引] 或环境变量 {} 指定 TTF/OTF/TTC 文件",
            dialogue::FONT_ENV
        )
    })?;
    #[cfg(feature = "story")]
    if let Some(dir) = &opts.game_profile {
        return dialogue::build_game_profile_app(source, opts.freeze, opts.keyboard, dir.clone());
    }
    #[cfg(feature = "story")]
    if let Some(path) = &opts.save_dir {
        return dialogue::build_story_app_with(
            source,
            opts.freeze,
            opts.keyboard,
            dialogue::Launch::Local(path.clone()),
        );
    }
    eprintln!(
        "dialogue: 正文字体 {}#{}",
        source.path.display(),
        source.index
    );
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
    let opts = parse_args(std::env::args_os().skip(1)).unwrap_or_else(|err| {
        eprintln!("dialogue: args {err}");
        std::process::exit(2);
    });
    let mut app = build(&opts).unwrap_or_else(|err| {
        eprintln!("dialogue: {err}");
        std::process::exit(1);
    });
    let cfg = trellia::RunConfig {
        title: if opts.preview.is_some() {
            "剧情试读 · 进度仅本次有效"
        } else {
            "雾里的回信"
        }
        .into(),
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
                parse_args(args.split_whitespace().map(OsString::from)).is_err(),
                "{args}"
            );
        }
    }

    #[test]
    fn f1_story_file_requires_one_path_and_exclusive_mode() {
        let args = ["--live", "--story-file", "样例 1.RoN", "--shared-keys"];
        let parsed = parse_args(args.map(Into::into));
        assert_eq!(parsed.is_ok(), cfg!(feature = "story"));
        if let Ok(opts) = parsed {
            assert_eq!(opts.preview.unwrap(), std::path::PathBuf::from(args[2]));
            assert!(!opts.freeze && !opts.story);
            assert_eq!(opts.keyboard, KeyboardPolicy::Shared);
        }
        for args in [
            "--story-file",
            "--story-file --font",
            "--story-file a.ron --story-file b.ron",
            "--story --story-file a.ron",
            "--story-file a.ron --story",
            "--capture dir --story-file a.ron",
            "--story-file a.ron --capture dir",
            "--story-file a.ron --save-dir dir",
            "--save-dir dir --story-file a.ron",
        ] {
            assert!(
                parse_args(args.split_whitespace().map(Into::into)).is_err(),
                "{args}"
            );
        }
        assert!(parse_args(["--story-file".into(), "".into()]).is_err());
        let bad = format!("\x1b\n{}", "s".repeat(4096));
        let message = parse_args([bad.into()]).err().unwrap();
        assert!(!message.chars().any(char::is_control) && message.len() <= 256);
    }
}

#[cfg(test)]
mod story_file_cli_tests;

#[cfg(test)]
mod local_cli {
    use super::*;

    #[test]
    fn p1_only_explicit_embedded_slot_takes_an_absolute_directory() {
        let path = std::env::temp_dir().join("存档 空格");
        for (before, after) in [
            (vec!["--story", "--save-dir"], vec![]),
            (
                vec!["--save-dir"],
                vec!["--story", "--live", "--shared-keys"],
            ),
        ] {
            let args = before
                .into_iter()
                .map(Into::into)
                .chain([path.clone().into_os_string()])
                .chain(after.into_iter().map(Into::into));
            let parsed = parse_args(args);
            assert_eq!(parsed.is_ok(), cfg!(feature = "story"));
            if let Ok(opts) = parsed {
                assert_eq!(opts.save_dir, Some(path.clone()));
            }
        }
        for args in [
            "--story --save-dir",
            "--story --save-dir .",
            "--story --save-dir --font x",
            "--save-dir PATH",
            "--story-file fog.ron --save-dir PATH",
            "--save-dir PATH --story-file fog.ron",
            "--story --save-dir PATH --save-dir PATH",
            "--story --save-dir PATH --capture x",
        ] {
            assert!(
                parse_args(args.split_whitespace().map(|s| if s == "PATH" {
                    path.clone().into_os_string()
                } else {
                    s.into()
                }))
                .is_err(),
                "{args}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uc86_profile_requires_story() {
        let err = parse_args(["--game-profile".into(), "relative".into()])
            .err()
            .unwrap();
        assert_eq!(err.contains("--features story"), !cfg!(feature = "story"));
    }

    #[cfg(feature = "story")]
    #[test]
    fn uc86_profile_entry() {
        let dir = std::env::temp_dir().join("未建资料 甲");
        let opts = parse_args([
            "--live".into(),
            "--game-profile".into(),
            dir.clone().into_os_string(),
            "--shared-keys".into(),
            "--font".into(),
            "font.ttc#1".into(),
        ])
        .unwrap();
        assert_eq!(opts.game_profile, Some(dir.clone()));
        assert!(!opts.freeze && !opts.story);
        assert!(opts.capture.is_none() && opts.preview.is_none() && opts.save_dir.is_none());
        assert_eq!(opts.font.as_deref(), Some("font.ttc#1"));
        assert_eq!(opts.keyboard, KeyboardPolicy::Shared);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw = dir.join(OsString::from_vec(vec![0xff]));
            let parsed =
                parse_args(["--game-profile".into(), raw.clone().into_os_string()]).unwrap();
            assert_eq!(parsed.game_profile, Some(raw));
        }

        for args in [
            "--game-profile",
            "--game-profile --font x",
            "--game-profile relative",
            "--game-profile PATH --game-profile PATH",
            "--game-profile PATH --story",
            "--story --game-profile PATH",
            "--game-profile PATH --story-file x",
            "--story-file x --game-profile PATH",
            "--game-profile PATH --capture x",
            "--capture x --game-profile PATH",
            "--game-profile PATH --save-dir PATH",
            "--save-dir PATH --game-profile PATH",
            "--story --save-dir PATH --game-profile PATH",
        ] {
            assert!(
                parse_args(args.split_whitespace().map(|s| if s == "PATH" {
                    dir.clone().into_os_string()
                } else {
                    s.into()
                }))
                .is_err(),
                "{args}"
            );
        }
        for invalid in [
            PathBuf::new(),
            dir.join(".."),
            dir.ancestors().last().unwrap().to_owned(),
        ] {
            assert!(
                parse_args(["--game-profile".into(), invalid.clone().into_os_string()]).is_err()
            );
            // 直接装配也要先拒绝目录语法，不能先报字体读取失败。
            let error = dialogue::build_game_profile_app(
                FontSource::parse(""),
                opts.freeze,
                opts.keyboard,
                invalid,
            )
            .err()
            .unwrap();
            assert!(!error.contains("字体"));
        }
    }
}
