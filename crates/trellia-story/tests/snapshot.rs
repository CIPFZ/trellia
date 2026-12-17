//! UC-82 只经公开接口验证格式、规则绑定、迁移和静默恢复。
#![forbid(unsafe_code)]

use std::sync::Arc;
use trellia_story::{
    Action, Chapter, Commit, Event, Fault, Reading, Session, Snapshot, Stop, Value,
};

const FOG: &str = include_str!("../examples/fog.ron");
const FERRY: &str = include_str!("fixtures/loop.ron");
const RENAME: &str = r#"(format:1,work:"fog",chapter:"river",from:"r1",to:"r2",ids:[
    ("S1","S1"),("S2","S2"),("S3","S3"),("S4","Pier"),("S5","S5"),("S6","S6"),
    ("C1","C1"),("C2","Reply"),("E1","E1"),("E2","E2"),("light","light"),
    ("leave","leave"),("signal","raise"),("bottle","bottle")])"#;

fn renamed(src: &str) -> String {
    src.replace(r#"version:"r1""#, r#"version:"r2""#)
        .replace("S4", "Pier")
        .replace("C2", "Reply")
        .replace("signal", "raise")
}

fn chapter(src: &str) -> Arc<Chapter> {
    Arc::new(Chapter::from_ron(src.as_bytes()).unwrap())
}

fn start(book: &Arc<Chapter>) -> Session {
    Session::start(book.clone()).unwrap().0
}

fn step(s: &mut Session, choice: &str) -> Commit {
    let action = if choice.is_empty() {
        Action::Advance
    } else {
        Action::Choose(choice.into())
    };
    let reading = Reading {
        language: "zh",
        variant: "base",
        seen: &Default::default(),
    };
    s.apply(&s.view().ticket(), action, &reading).unwrap()
}

fn walk(book: &Arc<Chapter>, path: &[&str]) -> Session {
    let mut s = start(book);
    for id in path {
        step(&mut s, id);
    }
    s
}

fn bytes(s: &Session) -> Vec<u8> {
    s.snapshot().encode().unwrap()
}

fn resume(book: &Arc<Chapter>, data: &[u8]) -> Session {
    let snap = Snapshot::decode(book, data).unwrap();
    let s = Session::resume(book.clone(), &snap).unwrap();
    assert_eq!((s.view().visit(), s.view().sequence()), (1, 0));
    assert_eq!(s.view().checkpoints().count(), 1);
    s
}

fn restored() -> Commit {
    Commit {
        stop: Stop::Restored,
        read: None,
        events: vec![],
    }
}

#[test]
fn r1_restore_choice_is_silent_and_invalidates_previous_inputs() {
    let book = chapter(FOG);
    let mut s = walk(&book, &["", "light", "", ""]);
    let snapshot = s.snapshot();
    let ticket = s.view().ticket();
    let old: Vec<_> = s.view().checkpoints().map(|(id, _)| id).collect();
    step(&mut s, "bottle");
    let prior = bytes(&s);
    assert_eq!(s.restore(&ticket, &snapshot), Err(Fault::StaleTicket));
    assert_eq!(bytes(&s), prior);
    let current = s.view().ticket();
    assert_eq!(s.restore(&current, &snapshot), Ok(restored()));
    let view = s.view();
    assert_eq!((view.visit(), view.sequence()), (7, 6));
    assert_eq!(view.checkpoints().count(), 1);
    assert_eq!(view.point().line_id(), Some("S4"));
    assert_eq!(view.point().text(), Some("河对岸，有人轻轻摇了一下铃。"));
    assert_eq!(view.point().value("lit"), Some(Value::Bool(true)));
    assert_eq!(
        view.point().options().map(|(id, _)| id).collect::<Vec<_>>(),
        ["signal", "bottle"]
    );
    assert_eq!(s.restore(&current, &snapshot), Err(Fault::StaleTicket));
    let input = Reading {
        language: "zh",
        variant: "base",
        seen: &Default::default(),
    };
    for mark in old {
        assert_eq!(
            s.apply(&s.view().ticket(), Action::Back(mark), &input),
            Err(Fault::ExpiredCheckpoint)
        );
    }
    assert_eq!(bytes(&s), snapshot.encode().unwrap());
    step(&mut s, "signal");
    assert_eq!(step(&mut s, "").events, [Event::Ending("E1".into())]);
}

#[test]
fn r2_rebinds_a_decoded_snapshot_to_the_actual_chapter() {
    let book = chapter(FOG);
    let src = FOG.replace(r#"next:"S5""#, r#"next:"S6""#);
    let other = chapter(&src);
    let data = bytes(&start(&book));
    let snap = Snapshot::decode(&book, &data).unwrap();
    assert!(Snapshot::decode(&other, &data).is_err());
    assert!(matches!(
        Session::resume(other.clone(), &snap),
        Err(Fault::InvalidSnapshot)
    ));
    let mut live = walk(&other, &["", "leave"]);
    let before = bytes(&live);
    let ticket = live.view().ticket();
    assert_eq!(live.restore(&ticket, &snap), Err(Fault::InvalidSnapshot));
    assert_eq!(live.view().ticket(), ticket);
    assert_eq!(bytes(&live), before);
    assert!(
        snap.migrate(&other, &chapter(&renamed(&src)), RENAME.as_bytes())
            .is_err()
    );
    assert!(
        snap.migrate(&book, &chapter(&renamed(&src)), RENAME.as_bytes())
            .is_err()
    );
    assert_eq!(snap.encode().unwrap(), data);
}

#[test]
fn r3_rename_rewrites_retained_line_options_and_history() {
    let old = chapter(FOG);
    let new = chapter(&renamed(FOG));
    let saved = walk(&old, &["", "light", "", "", "signal"]).snapshot();
    let mapped = saved.migrate(&old, &new, RENAME.as_bytes()).unwrap();
    let s = resume(&new, &mapped.encode().unwrap());
    let edge = s.view().history().last().unwrap();
    assert_eq!(edge.from.node(), "Reply");
    assert_eq!(edge.from.line_id(), Some("Pier"));
    assert_eq!(edge.choice, Some("raise"));
    assert_eq!(edge.to.node(), "S5");
    assert_eq!(
        saved.encode().unwrap(),
        bytes(&walk(&old, &["", "light", "", "", "signal"]))
    );
}

#[test]
fn r4_history_before_and_after_eviction_preserves_the_exit() {
    let book = chapter(FERRY);
    let mut s = start(&book);
    for n in 0..=10_000 {
        if matches!(n, 0 | 127 | 128 | 129 | 254 | 255 | 256 | 10_000) {
            let mut loaded = resume(&book, &bytes(&s));
            assert_eq!(loaded.view().truncated(), n > 128);
            assert_eq!(loaded.view().history().count(), n.min(128));
            assert_eq!(loaded.view().point().text(), None);
            assert_eq!(
                step(&mut loaded, "leave").events,
                [Event::Ending("harbor".into())]
            );
        }
        if n < 10_000 {
            step(&mut s, "again");
        }
    }
}

#[path = "snapshot/cross_process.rs"]
mod cross_process;

#[path = "snapshot/format.rs"]
mod format;

#[path = "snapshot/compatibility.rs"]
mod compatibility;

#[test]
fn r4_saves_after_skip_and_rewind_need_no_external_profile() {
    let book = chapter(FOG);
    let mut s = start(&book);
    let mut seen = std::collections::BTreeSet::new();
    seen.extend(step(&mut s, "").read);
    let choice = s.view().checkpoints().last().unwrap().0;
    step(&mut s, "light");
    let start_line = s.view().checkpoints().last().unwrap().0;
    for _ in 0..2 {
        seen.extend(step(&mut s, "").read);
    }
    let reading = Reading {
        language: "zh",
        variant: "base",
        seen: &seen,
    };
    s.apply(&s.view().ticket(), Action::Back(start_line), &reading)
        .unwrap();
    let skip = s
        .apply(&s.view().ticket(), Action::SkipRead, &reading)
        .unwrap();
    assert_eq!(skip.stop, Stop::Choice);
    assert!(skip.events.is_empty());
    let mut loaded = resume(&book, &bytes(&s));
    assert_eq!(loaded.view().history().count(), 4);
    assert_eq!(loaded.view().point().node(), "C2");
    assert_eq!(step(&mut loaded, "signal").stop, Stop::Advanced);
    s.apply(&s.view().ticket(), Action::Back(choice), &reading)
        .unwrap();
    let mut branch = resume(&book, &bytes(&s));
    assert_eq!(branch.view().history().count(), 1);
    assert_eq!(branch.view().point().node(), "C1");
    step(&mut branch, "leave");
    assert_eq!(step(&mut branch, "").events, [Event::Cue("bell".into())]);
}

#[test]
fn r1_a_voiced_entry_is_restored_without_playing_the_opening() {
    let book = chapter(
        r#"(format:1,work:"chime",chapter:"bell",version:"1",start:"x",vars:[],
        nodes:[("x",Line(text:"Hello",cue:"ring",next:"done")),("done",End)])"#,
    );
    let (mut s, first) = Session::start(book.clone()).unwrap();
    assert_eq!(first.events, [Event::Cue("ring".into())]);
    let saved = s.snapshot();
    let t = s.view().ticket();
    let mut loaded = resume(&book, &saved.encode().unwrap());
    assert_ne!(t, loaded.view().ticket());
    assert_eq!(loaded.view().point().text(), Some("Hello"));
    assert_eq!(step(&mut loaded, "").events, [Event::Ending("done".into())]);
    let end = loaded.snapshot();
    assert_eq!(s.restore(&t, &end), Ok(restored()));
    assert_eq!(s.restore(&s.view().ticket(), &saved), Ok(restored()));
    assert_eq!(s.view().point().text(), Some("Hello"));
}
