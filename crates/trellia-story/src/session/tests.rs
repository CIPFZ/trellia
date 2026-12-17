use super::*;

const LOOP: &[u8] = br#"(format:1,work:"book",chapter:"part",version:"1",start:"a",vars:[],
nodes:[("a",Line(text:"A",next:"a",cue:"bell",revision:Some("2")))])"#;

fn start() -> Session {
    let chapter = Arc::new(Chapter::from_ron(LOOP).unwrap());
    let (s, initial) = Session::start(chapter).unwrap();
    assert_eq!(initial.events, [Event::Cue("bell".into())]);
    assert_eq!(initial.stop, Stop::Advanced);
    s
}

fn reading(seen: &BTreeSet<ReadKey>) -> Reading<'_> {
    Reading {
        language: "zh",
        variant: "day",
        seen,
    }
}

fn seen_line() -> BTreeSet<ReadKey> {
    BTreeSet::from([ReadKey {
        work: "book".into(),
        chapter: "part".into(),
        line: "a".into(),
        language: "zh".into(),
        revision: "2".into(),
        variant: "day".into(),
    }])
}

#[test]
fn matching_counters_do_not_authorize_foreign_tickets_or_checkpoints() {
    let mut a = start();
    let (b, _) = Session::start(Arc::clone(&a.chapter)).unwrap();
    let own = a.view().ticket();
    let other = b.view().ticket();
    let foreign = b.view().checkpoints().next().unwrap().0;
    assert_ne!(own, other);
    drop(b);
    let empty = BTreeSet::new();
    let read = reading(&empty);
    let before = a.progress.clone();
    assert_eq!(
        a.apply(&other, Action::Advance, &read),
        Err(Fault::StaleTicket)
    );
    assert_eq!(
        a.apply(&own, Action::Back(foreign), &read),
        Err(Fault::ExpiredCheckpoint)
    );
    assert_eq!(a.progress, before);
    assert!(a.apply(&own, Action::Advance, &read).is_ok());
    assert_eq!(
        a.apply(&own, Action::Advance, &read),
        Err(Fault::StaleTicket)
    );
}

#[test]
fn last_skip_step_rolls_back_the_whole_batch_on_visit_overflow() {
    let mut s = start();
    s.progress.visit = u64::MAX - 7;
    let before = s.progress.clone();
    let ticket = s.view().ticket();
    assert_eq!(
        s.apply(&ticket, Action::SkipRead, &reading(&seen_line())),
        Err(Fault::Overflow)
    );
    assert_eq!(s.progress, before);
    assert_eq!(s.view().ticket(), ticket);
}

#[test]
fn sequence_overflow_drops_new_history_read_and_cue() {
    let mut s = start();
    s.progress.sequence = u64::MAX;
    let before = s.progress.clone();
    let ticket = s.view().ticket();
    let empty = BTreeSet::new();
    assert_eq!(
        s.apply(&ticket, Action::Advance, &reading(&empty)),
        Err(Fault::Overflow)
    );
    assert_eq!(s.progress, before);
    assert_eq!(
        s.apply(&ticket, Action::SkipRead, &reading(&empty))
            .unwrap()
            .stop,
        Stop::NoChange
    );
    assert_eq!(s.progress, before);
}

#[test]
fn two_batches_cross_sixteen_visits_without_replaying_cues() {
    let mut s = start();
    for n in 1..=2 {
        let ticket = s.view().ticket();
        let out = s
            .apply(&ticket, Action::SkipRead, &reading(&seen_line()))
            .unwrap();
        assert_eq!(
            out,
            Commit {
                stop: Stop::Budget,
                read: None,
                events: vec![]
            }
        );
        assert_eq!((s.view().visit(), s.view().sequence()), (1 + 8 * n, n));
        assert_eq!(s.view().history().count(), (8 * n) as usize);
    }
}

#[test]
fn passive_queries_and_language_changes_do_not_advance() {
    let mut s = start();
    let ticket = s.view().ticket();
    let mut tags = seen_line();
    let original = tags.pop_first().unwrap();
    for changed in [
        ReadKey {
            work: "other".into(),
            ..original.clone()
        },
        ReadKey {
            chapter: "other".into(),
            ..original.clone()
        },
        ReadKey {
            line: "other".into(),
            ..original.clone()
        },
        ReadKey {
            language: "en".into(),
            ..original.clone()
        },
        ReadKey {
            revision: "1".into(),
            ..original.clone()
        },
        ReadKey {
            variant: "night".into(),
            ..original.clone()
        },
    ] {
        let read = BTreeSet::from([changed]);
        let out = s.apply(&ticket, Action::SkipRead, &reading(&read)).unwrap();
        assert_eq!(
            out,
            Commit {
                stop: Stop::NoChange,
                read: None,
                events: vec![]
            }
        );
        assert_eq!(s.view().point().text(), Some("A"));
        assert_eq!(s.view().ticket(), ticket);
        assert_eq!(s.view().history().count(), 0);
    }
    let advanced = s.apply(&ticket, Action::Advance, &reading(&tags)).unwrap();
    assert_eq!(advanced.read, Some(original));
    assert_eq!(advanced.events, [Event::Cue("bell".into())]);
}
