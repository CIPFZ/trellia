//! 独立角色播放器入口（ADR-036）：`check`、`replay`、`play`。
#![forbid(unsafe_code)]
use std::path::Path;
use std::process::ExitCode;

use character_player::{Budget, Script, open, replay};

const USAGE: &str = "用法：
  character_player check  <目录或清单> [--budget 项=值,...]
  character_player replay <目录或清单> --until 时刻 [--step N | --steps a,b,.. | --hz H]
                          [--op 时刻:控制]... [--sample all|t1,t2,..] [--budget ..]
  character_player play   <目录或清单> [--font 字体文件] [--capture 输出目录]
                          [--log 完整记录文件] [--budget ..]
控制：click、trigger=N、cancel、replace[=N]、restart、pause、resume、reset
预算项：manifest、images、side、file、decoded";

/// 取出 `--budget`，其余参数原样返回。
fn budget(args: &mut Vec<String>) -> Result<Budget, String> {
    let mut b = Budget::default();
    while let Some(i) = args.iter().position(|a| a == "--budget") {
        let value = args.get(i + 1).cloned().ok_or("--budget 缺少参数")?;
        args.drain(i..=i + 1);
        for item in value.split(',') {
            let (k, v) = item.split_once('=').ok_or(format!("{item} 应为 项=值"))?;
            let n: u64 = v.parse().map_err(|e| format!("{item}：{e}"))?;
            let small = || u32::try_from(n).map_err(|e| format!("{item}：{e}"));
            match k {
                "manifest" => b.manifest = n,
                "images" => b.images = small()? as usize,
                "side" => b.side = small()?,
                "file" => b.file = n,
                "decoded" => b.decoded = n,
                _ => return Err(format!("未知预算项 {k}")),
            }
        }
    }
    Ok(b)
}

fn run(mut args: Vec<String>) -> Result<(), (u8, String)> {
    let usage = |m: String| (2, format!("{m}\n{USAGE}"));
    let budget = budget(&mut args).map_err(usage)?;
    let (mode, dir) = match args.as_slice() {
        [m, d, ..] => (m.clone(), d.clone()),
        _ => return Err(usage("缺少模式或目录".into())),
    };
    let rest = &args[2..];
    let load = || open(Path::new(&dir), &budget).map_err(|e| (1, format!("检查失败 {e}")));
    match mode.as_str() {
        "check" => {
            if !rest.is_empty() {
                return Err(usage(format!("check 不接受参数 {}", rest.join(" "))));
            }
            let pkg = load()?;
            print!("{}", pkg.report(&budget));
            println!("检查通过");
        }
        "replay" => {
            let script = Script::parse(rest).map_err(usage)?;
            let pkg = load()?;
            for line in replay(&pkg, &script).map_err(|e| (1, format!("回放失败：{e}")))? {
                println!("{line}");
            }
        }
        "play" => play(load, rest).map_err(|e| (1, e))?,
        _ => return Err(usage(format!("未知模式 {mode}"))),
    }
    Ok(())
}

#[cfg(feature = "window")]
fn play(
    load: impl FnOnce() -> Result<character_player::Package, (u8, String)>,
    rest: &[String],
) -> Result<(), String> {
    let options = character_player::window::Options::parse(rest)?;
    let pkg = load().map_err(|e| e.1)?;
    character_player::window::play(pkg, options)
}

#[cfg(not(feature = "window"))]
fn play(
    _: impl FnOnce() -> Result<character_player::Package, (u8, String)>,
    _: &[String],
) -> Result<(), String> {
    Err("此构建未启用 window 功能，只支持 check 与 replay".into())
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}
