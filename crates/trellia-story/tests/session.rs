//! UC-81 从应用一侧验证会话隔离、回溯、快进和回放。
#![forbid(unsafe_code)]

use std::{collections::BTreeSet, sync::Arc};
use trellia_story::{
    Action::{self, Advance, Back, Choose, SkipRead},
    Chapter, CheckpointId, Commit, Event, Fault, ReadKey, Reading, Session, Stop, Value,
};

const FOG: &[u8] = include_bytes!("../examples/fog.ron");
const FERRY: &[u8] = include_bytes!("fixtures/loop.ron");

fn chapter(bytes: &[u8]) -> Arc<Chapter> {
    Arc::new(Chapter::from_ron(bytes).unwrap())
}

fn reading(seen: &BTreeSet<ReadKey>) -> Reading<'_> {
    Reading {
        language: "zh",
        variant: "base",
        seen,
    }
}

fn step(s: &mut Session, action: Action, seen: &mut BTreeSet<ReadKey>) -> Commit {
    let commit = s.apply(&s.view().ticket(), action, &reading(seen)).unwrap();
    seen.extend(commit.read.clone());
    commit
}

fn checkpoint(s: &Session) -> CheckpointId {
    s.view().checkpoints().last().unwrap().0
}

fn counts(s: &Session) -> (u64, u64) {
    (s.view().visit(), s.view().sequence())
}

fn silent(stop: Stop) -> Commit {
    Commit {
        read: None,
        events: vec![],
        stop,
    }
}

#[test]
fn s1_ticket_is_bound_to_instance_and_visit() {
    let book = chapter(FERRY);
    let (mut s, first) = Session::start(book.clone()).unwrap();
    assert_eq!(first, silent(Stop::Choice));
    assert_eq!(s.view().point().text(), None);
    assert_eq!(counts(&s), (1, 0));
    let seen = BTreeSet::new();
    let input = reading(&seen);
    let t = s.view().ticket();
    for other in [book.clone(), chapter(FOG)] {
        let (mut fresh, _) = Session::start(other).unwrap();
        assert_eq!(counts(&fresh), counts(&s));
        let own = fresh.view().ticket();
        assert_ne!(t, own);
        assert_ne!(checkpoint(&fresh), checkpoint(&s));
        assert_eq!(
            fresh.apply(&t, Choose("leave".into()), &input),
            Err(Fault::StaleTicket)
        );
        assert_eq!(fresh.view().ticket(), own);
        assert_eq!(
            s.apply(&t, Back(checkpoint(&fresh)), &input),
            Err(Fault::ExpiredCheckpoint)
        );
    }
    for action in [Advance, Choose("unknown".into())] {
        assert_eq!(s.apply(&t, action, &input), Err(Fault::InvalidAction));
    }
    assert_eq!(s.view().ticket(), t);
    assert_eq!(s.view().history().count(), 0);
    s.apply(&t, Choose("again".into()), &input).unwrap();
    assert_eq!(
        s.apply(&t, Choose("again".into()), &input),
        Err(Fault::StaleTicket)
    );
    assert_eq!(counts(&s), (2, 1));
    assert_eq!(s.view().history().count(), 1);
    drop(s);
    let (mut reopened, _) = Session::start(book).unwrap();
    assert_eq!(
        reopened.apply(&t, Choose("leave".into()), &input),
        Err(Fault::StaleTicket)
    );
}

#[test]
fn s2_reselect_drops_future_but_keeps_read_lines() {
    let (mut s, _) = Session::start(chapter(FOG)).unwrap();
    let mut seen = BTreeSet::new();
    assert!(s.view().leads_to_choice());
    assert_eq!(step(&mut s, Advance, &mut seen).stop, Stop::Choice);
    let c1 = checkpoint(&s);
    assert!(!s.view().leads_to_choice());
    assert_eq!(
        step(&mut s, Choose("light".into()), &mut seen),
        silent(Stop::Advanced)
    );
    let old = checkpoint(&s);
    assert_eq!(
        step(&mut s, Advance, &mut seen).events,
        [Event::Cue("bell".into())]
    );
    step(&mut s, Advance, &mut seen);
    assert_eq!(s.view().point().node(), "C2");
    let late = s.view().ticket();
    assert_eq!(
        step(&mut s, Back(c1.clone()), &mut seen),
        silent(Stop::Back)
    );
    assert_eq!(s.view().point().node(), "C1");
    assert_eq!(s.view().point().line_id(), Some("S1"));
    assert_eq!(s.view().point().value("lit"), Some(Value::Bool(false)));
    assert_eq!(s.view().history().count(), 1);
    assert_ne!(checkpoint(&s), c1);
    assert_eq!(
        s.apply(&late, Choose("signal".into()), &reading(&seen)),
        Err(Fault::StaleTicket)
    );
    let t = s.view().ticket();
    for expired in [old, c1] {
        assert_eq!(
            s.apply(&t, Back(expired), &reading(&seen)),
            Err(Fault::ExpiredCheckpoint)
        );
    }
    step(&mut s, Choose("leave".into()), &mut seen);
    assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::NoChange));
    assert!(seen.iter().any(|k| k.line == "S2"));
    assert_eq!(s.view().point().node(), "S3");
    step(&mut s, Advance, &mut seen);
    assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::Choice));
    let p = s.view().point();
    assert_eq!(p.line_id(), Some("S4"));
    assert_eq!(p.options().collect::<Vec<_>>(), [("bottle", "放出漂流瓶")]);
    let path = s
        .view()
        .history()
        .map(|e| (e.from.node(), e.choice, e.to.node()))
        .collect::<Vec<_>>();
    assert_eq!(
        path,
        [
            ("S1", None, "C1"),
            ("C1", Some("leave"), "S3"),
            ("S3", None, "S4"),
            ("S4", None, "C2")
        ]
    );
}

#[test]
fn s3_budget_stops_a_voiced_self_loop_until_the_next_request() {
    let book = chapter(
        br#"(format:1,work:"w",chapter:"c",version:"r1",start:"x",vars:[],
        nodes:[("x",Line(text:"X",next:"x",cue:"bell"))])"#,
    );
    let (mut s, initial) = Session::start(book).unwrap();
    assert_eq!(initial.events, [Event::Cue("bell".into())]);
    let mut seen = BTreeSet::new();
    let t = s.view().ticket();
    assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::NoChange));
    assert_eq!(t, s.view().ticket());
    assert_eq!(step(&mut s, Advance, &mut seen).events, initial.events);
    for n in 1..=2 {
        assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::Budget));
        assert_eq!(counts(&s), (2 + n * 8, 1 + n));
        assert_eq!(s.view().history().count() as u64, 1 + n * 8);
    }
    let mark = checkpoint(&s);
    let ticket = s.view().ticket();
    for _ in 0..20 {
        assert_eq!(s.view().point().text(), Some("X"));
        assert_eq!(s.view().history().count(), 17);
    }
    assert_eq!(s.view().ticket(), ticket);
    assert_eq!(step(&mut s, Back(mark), &mut seen), silent(Stop::Back));
}

#[test]
fn s4_parallel_replay_of_shared_chapter_has_independent_progress() {
    fn replay(
        book: Arc<Chapter>,
        queries: usize,
        consume: bool,
    ) -> Vec<(String, u64, u64, Commit)> {
        let (mut s, _) = Session::start(book).unwrap();
        let mut seen = BTreeSet::new();
        let mut trace = Vec::new();
        let mut delivered = Vec::new();
        for action in [
            Advance,
            Choose("light".into()),
            Advance,
            Advance,
            Choose("signal".into()),
            Advance,
            Advance,
        ] {
            for _ in 0..queries {
                let _ = (
                    s.view().point().text(),
                    s.view().history().count(),
                    s.view().checkpoints().count(),
                );
            }
            let c = step(&mut s, action, &mut seen);
            if consume {
                delivered.extend(c.events.clone());
            }
            let view = s.view();
            trace.push((view.point().node().into(), view.visit(), view.sequence(), c));
        }
        if consume {
            assert_eq!(
                delivered,
                [Event::Cue("bell".into()), Event::Ending("E1".into())]
            );
        }
        assert_eq!(counts(&s), (7, 6));
        assert_eq!(trace.last().unwrap().3, silent(Stop::NoChange));
        trace
    }
    let book = chapter(FOG);
    let other = book.clone();
    let thread = std::thread::spawn(move || replay(other, 0, false));
    let local = replay(book, 4, true);
    assert_eq!(thread.join().unwrap(), local);
}

#[test]
fn s2_ten_thousand_visits_rewind_to_the_requested_occurrence() {
    let (mut s, _) = Session::start(chapter(FERRY)).unwrap();
    let mut seen = BTreeSet::new();
    let opening = checkpoint(&s);
    for n in 1..=10_000 {
        step(&mut s, Choose("again".into()), &mut seen);
        if matches!(n, 7 | 8 | 127 | 128 | 129 | 254 | 255 | 256 | 10_000) {
            let view = s.view();
            assert_eq!(view.history().count(), n.min(128));
            assert_eq!(view.checkpoints().count(), (n + 1).min(8));
            assert_eq!(view.truncated(), n > 128);
        }
    }
    let marks: Vec<_> = s
        .view()
        .checkpoints()
        .map(|(id, p)| {
            assert_eq!(p.node(), "desk");
            id
        })
        .collect();
    let t = s.view().ticket();
    assert_eq!(
        s.apply(&t, Back(opening), &reading(&seen)),
        Err(Fault::ExpiredCheckpoint)
    );
    assert_eq!(
        step(&mut s, Back(marks[5].clone()), &mut seen),
        silent(Stop::Back)
    );
    assert_eq!(s.view().history().count(), 126);
    assert_eq!(s.view().checkpoints().count(), 6);
    assert_eq!(
        s.apply(&s.view().ticket(), Back(marks[6].clone()), &reading(&seen)),
        Err(Fault::ExpiredCheckpoint)
    );
    step(&mut s, Back(marks[0].clone()), &mut seen);
    assert_eq!(s.view().history().count(), 121);
    assert!(s.view().truncated());
    assert_eq!(s.view().checkpoints().count(), 1);
    let exit = step(&mut s, Choose("leave".into()), &mut seen);
    assert_eq!(exit.events, [Event::Ending("harbor".into())]);
    assert_eq!(counts(&s), (10_004, 10_003));
    assert!(seen.is_empty());
}

#[test]
fn s2_merged_state_keeps_the_actual_option_and_label() {
    let source = br#"(format:1,work:"w",chapter:"c",version:"v",start:"a",vars:[],nodes:[
      ("a",Choice(options:[(id:"x",label:"X",next:"e"),(id:"y",label:"Y",next:"e")])),("e",End)])"#;
    let (mut s, _) = Session::start(chapter(source)).unwrap();
    let mut seen = BTreeSet::new();
    for (id, label) in [("x", "X"), ("y", "Y")] {
        let before = checkpoint(&s);
        let done = step(&mut s, Choose(id.into()), &mut seen);
        assert_eq!(done.events, [Event::Ending("e".into())]);
        {
            let mut entries = s.view().history();
            let entry = entries.next().unwrap();
            assert_eq!(entry.choice, Some(id));
            assert_eq!(
                entry.from.options().find(|(k, _)| *k == id),
                Some((id, label))
            );
            assert_eq!(entry.to.node(), "e");
            assert!(entries.next().is_none());
        }
        step(&mut s, Back(before), &mut seen);
        assert_eq!(s.view().history().count(), 0);
    }
}

fn key(line: &str) -> ReadKey {
    ReadKey {
        work: "w".into(),
        chapter: "c".into(),
        line: line.into(),
        language: "zh".into(),
        revision: "v1".into(),
        variant: "base".into(),
    }
}

#[test]
fn s3_natural_stop_beats_budget_including_the_eighth_step() {
    for n in [7, 8, 9] {
        let mut seen = BTreeSet::new();
        let mut lines = Vec::new();
        for i in 0..n {
            let id = format!("L{i}");
            seen.insert(key(&id));
            lines.push(format!(
                r#"("{id}",Line(text:"{id}",cue:"chime",next:"L{}"))"#,
                i + 1
            ));
        }
        let lines = lines.join(",");
        for (target, stop, events) in [
            (
                r#"Line(text:"New",cue:"ding",next:"E")"#,
                Stop::Unread,
                vec![Event::Cue("ding".into())],
            ),
            (
                r#"Choice(options:[(id:"ok",label:"OK",next:"E")])"#,
                Stop::Choice,
                vec![],
            ),
            ("End", Stop::End, vec![Event::Ending(format!("L{n}"))]),
        ] {
            let src = format!(
                r#"(format:1,work:"w",chapter:"c",version:"v1",start:"L0",vars:[],
               nodes:[{lines},("L{n}",{target}),("E",End)])"#
            );
            let (mut s, _) = Session::start(chapter(src.as_bytes())).unwrap();
            let initial = s.view().ticket();
            let mut c = step(&mut s, SkipRead, &mut seen);
            assert_eq!(counts(&s), (1 + n.min(8), 1));
            assert_eq!(s.view().history().count() as u64, n.min(8));
            assert_eq!(
                s.apply(&initial, SkipRead, &reading(&seen)),
                Err(Fault::StaleTicket)
            );
            if n == 9 {
                assert_eq!(c, silent(Stop::Budget));
                assert_eq!(s.view().leads_to_choice(), stop == Stop::Choice);
                c = step(&mut s, SkipRead, &mut seen);
                assert_eq!(counts(&s), (10, 2));
            }
            assert_eq!(
                c,
                Commit {
                    read: None,
                    events,
                    stop
                }
            );
            let t = s.view().ticket();
            assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::NoChange));
            assert_eq!(s.view().ticket(), t);
        }
    }
}

#[test]
fn s3_rewind_is_silent_and_skip_only_emits_the_unread_destination() {
    let (mut s, _) = Session::start(chapter(FOG)).unwrap();
    let mut seen = BTreeSet::new();
    step(&mut s, Advance, &mut seen);
    step(&mut s, Choose("light".into()), &mut seen);
    let start = checkpoint(&s);
    step(&mut s, Advance, &mut seen);
    step(&mut s, Back(start), &mut seen);
    let replay = step(&mut s, SkipRead, &mut seen);
    assert_eq!(replay.stop, Stop::Unread);
    assert_eq!(replay.events, [Event::Cue("bell".into())]);
    let bell = checkpoint(&s);
    step(&mut s, Advance, &mut seen);
    assert_eq!(step(&mut s, Back(bell), &mut seen), silent(Stop::Back));
    assert_eq!(s.view().point().cue(), Some("bell"));
    assert_eq!(step(&mut s, SkipRead, &mut seen), silent(Stop::Choice));
}

#[test]
fn s4_each_line_uses_its_own_revision_and_exact_reading_context() {
    let book=chapter(br#"(format:1,work:"w",chapter:"c",version:"v1",start:"x",vars:[],nodes:[
        ("x",Line(text:"X",next:"y")),("y",Line(text:"Y",revision:Some("v2"),next:"e")),("e",End)])"#);
    let (mut s, _) = Session::start(book.clone()).unwrap();
    let mut seen = BTreeSet::new();
    assert_eq!(step(&mut s, Advance, &mut seen).read, Some(key("x")));
    let mut revised = key("y");
    revised.revision = "v2".into();
    assert_eq!(step(&mut s, Advance, &mut seen).read, Some(revised));
    let (mut fresh, _) = Session::start(book).unwrap();
    let ticket = fresh.view().ticket();
    for field in 0..6 {
        let mut other = key("x");
        match field {
            0 => other.work.push('2'),
            1 => other.chapter.push('2'),
            2 => other.line.push('2'),
            3 => other.language.push('2'),
            4 => other.revision.push('2'),
            _ => other.variant.push('2'),
        }
        let guessed = BTreeSet::from([other]);
        assert_eq!(
            fresh.apply(&ticket, SkipRead, &reading(&guessed)),
            Ok(silent(Stop::NoChange))
        );
        assert_eq!(fresh.view().ticket(), ticket);
    }
    let mut stale = BTreeSet::from([key("x"), key("y")]);
    assert_eq!(step(&mut fresh, SkipRead, &mut stale), silent(Stop::Unread));
    assert_eq!(fresh.view().point().node(), "y");
    assert_eq!(
        step(&mut fresh, SkipRead, &mut seen).events,
        [Event::Ending("e".into())]
    );
}

#[test]
fn s4_end_at_entry_is_announced_only_once() {
    let (mut s, initial) = Session::start(chapter(
        br#"(format:1,work:"w",chapter:"c",version:"v",start:"e",vars:[],nodes:[("e",End)])"#,
    ))
    .unwrap();
    assert_eq!(
        initial,
        Commit {
            read: None,
            events: vec![Event::Ending("e".into())],
            stop: Stop::End
        }
    );
    let mut seen = BTreeSet::new();
    for action in [Advance, SkipRead, Advance] {
        assert_eq!(step(&mut s, action, &mut seen), silent(Stop::NoChange));
    }
    assert_eq!(counts(&s), (1, 0));
    assert_eq!(s.view().history().count(), 0);
}

#[test]
fn s2_filtered_option_keeps_its_id_in_both_bottle_histories() {
    let book = chapter(FOG);
    for (route, lit) in [("light", true), ("leave", false)] {
        let (mut s, _) = Session::start(book.clone()).unwrap();
        let mut seen = BTreeSet::new();
        for action in [Advance, Choose(route.into()), Advance, Advance] {
            step(&mut s, action, &mut seen);
        }
        if !lit {
            let t = s.view().ticket();
            assert_eq!(
                s.apply(&t, Choose("signal".into()), &reading(&seen)),
                Err(Fault::InvalidAction)
            );
            assert_eq!(s.view().ticket(), t);
            assert_eq!(s.view().point().node(), "C2");
        }
        step(&mut s, Choose("bottle".into()), &mut seen);
        let read = step(&mut s, Advance, &mut seen);
        assert_eq!(read.events, [Event::Ending("E2".into())]);
        let view = s.view();
        assert_eq!(view.point().value("lit"), Some(Value::Bool(lit)));
        let choices: Vec<_> = view.history().filter_map(|entry| entry.choice).collect();
        assert_eq!(choices, [route, "bottle"]);
    }
}
