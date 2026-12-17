use crate::Snapshot;
use crate::session::*;

fn start(bytes: &[u8]) -> Session {
    Session::start(Arc::new(Chapter::from_ron(bytes).unwrap()))
        .unwrap()
        .0
}

fn ferry() -> Session {
    start(include_bytes!("../../../tests/fixtures/loop.ron"))
}

fn choose(session: &mut Session, id: &str) {
    let reading = Reading {
        language: "zh",
        variant: "",
        seen: &BTreeSet::new(),
    };
    session
        .apply(
            &session.view().ticket(),
            Action::Choose(id.into()),
            &reading,
        )
        .unwrap();
}

fn rejected(session: &mut Session, ticket: &Ticket, saved: &Snapshot, expected: Fault) {
    let before = session.progress.clone();
    let valid = session.view().ticket();
    assert_eq!(session.restore(ticket, saved), Err(expected));
    assert_eq!(session.progress, before);
    assert_eq!(session.view().ticket(), valid);
}

#[test]
fn restore_overflow_discards_the_entire_candidate() {
    let mut session = ferry();
    let saved = session.snapshot();
    choose(&mut session, "again");
    choose(&mut session, "leave");
    for (visit, sequence) in [(u64::MAX, 2), (3, u64::MAX)] {
        session.progress.visit = visit;
        session.progress.sequence = sequence;
        let ticket = session.view().ticket();
        rejected(&mut session, &ticket, &saved, Fault::Overflow);
    }
    session.progress.visit = u64::MAX - 1;
    session.progress.sequence = u64::MAX - 1;
    session.restore(&session.view().ticket(), &saved).unwrap();
    assert_eq!(
        (session.view().visit(), session.view().sequence()),
        (u64::MAX, u64::MAX)
    );
}

#[test]
fn stale_ticket_precedes_snapshot_validation() {
    let mut session = ferry();
    let ticket = session.view().ticket();
    choose(&mut session, "again");
    let foreign = start(include_bytes!("../../../examples/fog.ron")).snapshot();
    rejected(&mut session, &ticket, &foreign, Fault::StaleTicket);
    let fresh = session.view().ticket();
    rejected(&mut session, &fresh, &foreign, Fault::InvalidSnapshot);
}

#[test]
fn restore_retains_identity_but_resume_issues_a_fresh_one() {
    let mut session = ferry();
    choose(&mut session, "again");
    let saved = session.snapshot();
    let old = session.view().ticket();
    let resumed = Session::resume(Arc::clone(&session.chapter), &saved).unwrap();
    assert_ne!(resumed.owner, session.owner);
    assert_eq!((resumed.view().visit(), resumed.view().sequence()), (1, 0));
    assert_eq!(
        resumed.progress.history.marks().collect::<Vec<_>>(),
        [(1, old.current)]
    );
    let result = session.restore(&old, &saved).unwrap();
    assert_eq!(
        result,
        Commit {
            read: None,
            events: vec![],
            stop: Stop::Restored
        }
    );
    assert_eq!(session.owner, old.owner);
    assert_eq!((session.view().visit(), session.view().sequence()), (3, 2));
    assert_eq!(
        session.progress.history.marks().collect::<Vec<_>>(),
        [(3, old.current)]
    );
    assert!(
        session
            .progress
            .history
            .steps()
            .eq(resumed.progress.history.steps())
    );
}

#[test]
fn a_restored_suffix_keeps_its_byte_charge_when_advancing_and_rewinding() {
    // 单步超过 512 字节，让字节上限先于条数上限触发。
    let vars = (0..12)
        .map(|i| format!(r#"("v{i:046}",Bool(false))"#))
        .collect::<Vec<_>>()
        .join(",");
    let source = include_str!("../../../tests/fixtures/loop.ron")
        .replace("vars:[]", &format!("vars:[{vars}]"));
    let mut session = start(source.as_bytes());
    let charge = crate::history::step_bytes(&session.chapter, 0, Some(0), 0);
    let capacity = 65536 / charge;
    assert!(capacity < 128);
    for _ in 0..capacity {
        choose(&mut session, "again");
    }
    assert!(!session.view().truncated());
    let saved = session.snapshot();
    let mut resumed = Session::resume(Arc::clone(&session.chapter), &saved).unwrap();
    let mark = resumed.view().checkpoints().next().unwrap().0;
    choose(&mut resumed, "again");
    assert!(resumed.view().truncated());
    assert_eq!(resumed.view().history().count(), capacity);
    let read = Reading {
        language: "zh",
        variant: "",
        seen: &BTreeSet::new(),
    };
    resumed
        .apply(&resumed.view().ticket(), Action::Back(mark), &read)
        .unwrap();
    assert_eq!(resumed.view().history().count(), capacity - 1);
    let trimmed = resumed.snapshot();
    session.restore(&session.view().ticket(), &trimmed).unwrap();
    assert!(session.view().truncated());
    assert_eq!(session.view().history().count(), capacity - 1);
    choose(&mut session, "leave");
    assert_eq!(session.view().history().count(), capacity);
    assert!(session.view().point().is_end());
}
