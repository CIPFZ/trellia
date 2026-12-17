//! UC-82 在渡口保存进度，读回后换一条路线。不读写文件。
#![forbid(unsafe_code)]
use std::{error::Error, sync::Arc};
use trellia_story::{
    Action::{Advance, Choose},
    Chapter, Reading, Session, Snapshot,
};

fn main() -> Result<(), Box<dyn Error>> {
    let book = Arc::new(Chapter::from_ron(include_bytes!("fog.ron"))?);
    let (mut live, _) = Session::start(book.clone())?;
    let reading = Reading {
        language: "zh",
        variant: "base",
        seen: &Default::default(),
    };
    for action in [Advance, Choose("light".into()), Advance, Advance] {
        live.apply(&live.view().ticket(), action, &reading)?;
    }
    let data = live.snapshot().encode()?;
    println!(
        "保存于 {}，共 {} 字节",
        live.view().point().node(),
        data.len()
    );
    live.apply(&live.view().ticket(), Choose("bottle".into()), &reading)?;
    live.apply(&live.view().ticket(), Advance, &reading)?;
    println!("首次结局 {}", live.view().point().node());

    // 实际宿主从发起读取开始保留这张票据，直到读取完成。
    let request = live.view().ticket();
    let saved = Snapshot::decode(&book, &data)?;
    live.restore(&request, &saved)?;
    let point = live.view().point();
    if let Some(line) = point.text() {
        println!("{line}");
    }
    for (id, label) in point.options() {
        println!("  [{id}] {label}");
    }
    live.apply(&live.view().ticket(), Choose("signal".into()), &reading)?;
    live.apply(&live.view().ticket(), Advance, &reading)?;
    println!("改选后结局 {}", live.view().point().node());
    Ok(())
}
