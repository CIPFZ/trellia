//! UC-80 用纯文字预览《雾里的回信》。默认沿首个选项走完，也可传入 leave bottle 等选择 ID。
#![forbid(unsafe_code)]

use std::error::Error;
use trellia_story::Chapter;

fn main() -> Result<(), Box<dyn Error>> {
    let chapter = Chapter::from_ron(include_bytes!("fog.ron"))?;
    let mut choices = std::env::args().skip(1).peekable();
    let preview = choices.peek().is_none();
    let mut point = chapter.entry();
    loop {
        if point.is_end() {
            if choices.next().is_some() {
                return Err("结局后还有多余选择".into());
            }
            println!("结局 {}", point.node());
            break;
        }
        if let Some(next) = point.advance() {
            if let Some(text) = point.text() {
                println!("{text}");
            }
            point = next;
            continue;
        }
        for (id, label) in point.options() {
            println!("  [{id}] {label}");
        }
        let argument = choices.next();
        let id = if preview {
            point.options().next().ok_or("没有可用选项")?.0
        } else {
            argument.as_deref().ok_or("请依次传入每次选择的 ID")?
        };
        println!("选择 [{id}]");
        point = point
            .choose(id)
            .ok_or_else(|| format!("{} 无法选择 {id}", point.node()))?;
    }
    Ok(())
}
