// Included inside audio::link::tests in the instrumented copy.
#[test]
fn t5_budget() {
    assert_eq!(OPEN_TIMEOUT, Duration::from_secs(10));
    assert_eq!(BACKOFF_SECS, [1, 2, 4, 8, 16, 30]);
    let mut r = Rig::new(false);
    let mut end = 0;
    let mut attempts = Vec::new();
    for _ in BACKOFF_SECS {
        let due = r.link.maintain(r.at(end), false).1.unwrap();
        end = r.secs(due);
        r.link.maintain(due, false);
        attempts.push(end);
        r.complete(false).unwrap();
    }
    assert_eq!(attempts, [1, 3, 7, 15, 31, 61]);
    assert_eq!(end, 61);
    for s in end..=end + 60 {
        assert_eq!(r.link.maintain(r.at(s), false), (Change::None, None));
    }
    assert_eq!(r.launches(), 6);
    r.link.request_retry();
    r.link.maintain(r.at(end + 60), false);
    assert_eq!(r.launches(), 7);
    let times = attempts
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    println!("T5 budget {times} {} {}", end + 60, r.launches());
    for lifetime in [9, 10] {
        let mut r = Rig::new(false);
        r.link.maintain(r.at(1), false);
        r.complete(true).unwrap();
        r.link.maintain(r.at(1), false);
        r.break_live(CpalErrorKind::DeviceChanged);
        assert_eq!(r.link.maintain(r.at(2), false), (Change::None, None));
        r.break_live(CpalErrorKind::DeviceNotAvailable);
        let lost = r.at(1 + lifetime);
        let (change, due) = r.link.maintain(lost, false);
        assert_eq!(change, Change::Lost);
        assert_eq!(r.launches(), if lifetime == 9 { 1 } else { 2 });
        assert_eq!(
            due,
            Some(lost + Duration::from_secs(if lifetime == 9 { 2 } else { 10 }))
        );
    }
}

fn t5_startup(hint: u8, elapsed: u64, trigger: u64) -> usize {
    let mut r = t5_failed(Duration::from_millis(elapsed));
    let returned = r.t0 + Duration::from_millis(elapsed);
    let due = returned + Duration::from_secs(1);
    assert_eq!(r.link.next_try, Some(due));
    if hint == 3 {
        assert_eq!(r.link.maintain(returned, false).1, Some(due));
        r.link.maintain(due - Duration::from_millis(1), false);
        assert_eq!(r.launches(), 0);
    }
    let mut wake = crate::AudioWake::default();
    let mut raw = egui::RawInput::default();
    match hint {
        0 => r.link.request_retry(),
        1 => raw.focused = false,
        2 => {
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .minimized = Some(true)
        }
        3 => {}
        _ => unreachable!(),
    }
    wake.observe(&raw);
    wake.observe(&egui::RawInput::default());
    assert_eq!(wake.resumed, matches!(hint, 1 | 2));
    r.link
        .maintain(r.t0 + Duration::from_millis(trigger), wake.resumed);
    r.launches()
}

#[test]
fn t5_diagnose() {
    for (hint, elapsed, trigger) in [
        (0, 0, 0),
        (1, 0, 0),
        (0, 0, 999),
        (0, 0, 1000),
        (0, 1500, 1500),
    ] {
        let count = t5_startup(hint, elapsed, trigger);
        println!("T5 startup {hint} {elapsed} {trigger} {count}");
        if hint == 0 && trigger == 0 {
            println!("T5 initial_gap_starts {count}");
        }
    }
    for hint in 0..3 {
        for (elapsed, trigger) in [
            (0, 0),
            (0, 999),
            (0, 1000),
            (200, 200),
            (200, 1000),
            (1500, 1500),
        ] {
            let count = t5_startup(hint, elapsed, trigger);
            println!("T5 hint {hint} {elapsed} {trigger} {count}");
        }
    }
    for elapsed in [200, 1500] {
        let trigger = elapsed + 1000;
        let count = t5_startup(3, elapsed, trigger);
        println!("T5 hint 3 {elapsed} {trigger} {count}");
    }
    for end in [13, 16] {
        t5_timeout(end);
    }
}

fn t5_timeout(end: u64) {
    let mut r = Rig::new(false);
    for s in [1, 10, 11, 13, 14, 15, 16]
        .into_iter()
        .take_while(|s| *s <= end)
    {
        let (change, due) = r.link.maintain(r.at(s), false);
        assert_eq!(change, Change::None);
        let launches = r.launches();
        let active = r.senders.borrow().len();
        let eligible = t5_eligible(&r);
        if end == 13 {
            println!("T5 recovery {s} {launches} {active} {eligible}");
        } else if s >= 13 {
            let deadline = due.map_or(-1, |t| r.secs(t) as i64);
            println!("T5 waiting {s} {launches} {active} {eligible} {deadline}");
        }
    }
    let [before, after, wakes] = t5_release(&mut r, end);
    let released = r.drops.load(Ordering::SeqCst);
    let previous = r.launches();
    let mut now = r.at(end);
    loop {
        let (change, due) = r.link.maintain(now, false);
        assert_eq!(change, Change::None);
        assert!(r.link.live().is_none());
        if !r.senders.borrow().is_empty() {
            break;
        }
        let next = due.expect("missing retry after stale completion");
        assert!(now < next && next <= r.at(43));
        now = next;
    }
    assert_eq!(released, 1);
    assert_eq!(r.senders.borrow().len(), 1);
    assert_eq!(r.launches(), 2);
    r.complete(true).unwrap();
    assert_eq!(r.link.maintain(now, false).0, Change::Restored);
    assert_eq!(r.link.maintain(now, false), (Change::None, None));
    assert!(r.link.live().is_some());
    let live = usize::from(r.link.live().is_some());
    println!(
        "T5 finish {end} {released} {previous} {before} {after} {wakes} {} {live}",
        r.secs(now)
    );
    if end == 13 {
        println!("T5 late {released} {live}");
    }
}
