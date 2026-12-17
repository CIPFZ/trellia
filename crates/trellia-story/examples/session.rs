//! UC-81 在《雾里的回信》中回到首次选择，改选后跳过已读对白。
#![forbid(unsafe_code)]

use std::{collections::BTreeSet, error::Error, sync::Arc};
use trellia_story::{
    Action::{self, Advance, Back, Choose, SkipRead},
    Chapter, Commit, Event, ReadKey, Reading, Session, Stop,
};

fn show(session: &Session, commit: Commit, seen: &mut BTreeSet<ReadKey>) {
    seen.extend(commit.read);
    if commit.stop == Stop::Back {
        println!("回到先前的选择");
    }
    for event in commit.events {
        match event {
            Event::Cue(id) => println!("提示 [{id}]"),
            Event::Ending(id) => println!("结局 {id}"),
        }
    }
    let point = session.view().point();
    if (point.advance().is_some() || commit.stop == Stop::Back)
        && let Some(text) = point.text()
    {
        println!("{text}");
    }
    for (id, label) in point.options() {
        println!("  [{id}] {label}");
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let chapter = Chapter::from_ron(include_bytes!("fog.ron"))?;
    let (mut session, opening) = Session::start(Arc::new(chapter))?;
    let mut seen = BTreeSet::new();
    show(&session, opening, &mut seen);
    let mut submit = |session: &mut Session, action: Action| -> Result<(), trellia_story::Fault> {
        let reading = Reading {
            language: "zh",
            variant: "base",
            seen: &seen,
        };
        let ticket = session.view().ticket();
        match &action {
            Choose(id) => println!("选择 [{id}]"),
            SkipRead => println!("跳过已读对白"),
            _ => {}
        }
        let commit = session.apply(&ticket, action, &reading)?;
        show(session, commit, &mut seen);
        Ok(())
    };

    submit(&mut session, Advance)?;
    let (crossroads, _) = session
        .view()
        .checkpoints()
        .last()
        .ok_or("缺少选择检查点")?;
    for action in [
        Choose("light".into()),
        Advance,
        Advance,
        Back(crossroads),
        Choose("leave".into()),
        Advance,
        SkipRead,
        Choose("bottle".into()),
        Advance,
    ] {
        submit(&mut session, action)?;
    }
    Ok(())
}
