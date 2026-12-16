// Included inside audio::link::tests in the instrumented copy.
#[test]
fn t5_budget() {
    assert_eq!(OPEN_TIMEOUT, Duration::from_secs(10));
    assert_eq!(BACKOFF_SECS, [1, 2, 4, 8, 16, 30]);
    let mut r = Rig::new(false);
    let end = r.exhaust();
    assert_eq!(end, 61);
    for s in end..=end + 60 {
        assert_eq!(r.link.maintain(r.at(s), false), (Change::None, None));
    }
    assert_eq!(r.launches(), 6);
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

// The current Link constructor receives only the return instant. The fake
// clock records elapsed startup separately, with no injected last_start.
#[test]
fn t5_diagnose() {
    for (resume, elapsed, trigger) in [
        (false, 0, 0),
        (true, 0, 0),
        (false, 0, 999),
        (false, 0, 1000),
        (false, 1500, 1500),
    ] {
        let mut r = Rig::new(false);
        let started = r.t0;
        let returned = started + Duration::from_millis(elapsed);
        let launch = r.link.launch.take().unwrap();
        r.link = Link::new(Err(OpenFailure::plain("startup")), launch, returned);
        assert_eq!(r.link.next_try, Some(returned + Duration::from_secs(1)));
        let at = started + Duration::from_millis(trigger);
        if !resume {
            r.link.request_retry();
        }
        r.link.maintain(at, resume);
        println!(
            "T5 startup {} {elapsed} {trigger} {}",
            usize::from(resume),
            r.launches()
        );
        if !resume && trigger == 0 {
            println!("T5 initial_gap_starts {}", r.launches());
        }
    }

    let mut r = Rig::new(false);
    for s in [1, 10, 11, 13] {
        r.link.maintain(r.at(s), false);
        println!(
            "T5 recovery {} {} {} {}",
            s,
            r.launches(),
            r.senders.borrow().len(),
            usize::from(r.link.pending.is_some())
        );
    }

    // The old result may be rejected on send or discarded during maintenance.
    // An implementation that waits for actual completion can now launch again.
    let old = r.senders.borrow_mut().remove(0);
    drop(old.send(Ok(fake(&r.drops))));
    let mut now = r.at(13);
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
    assert_eq!(r.drops.load(Ordering::SeqCst), 1);
    assert_eq!(r.senders.borrow().len(), 1);
    r.complete(true).unwrap();
    assert_eq!(r.link.maintain(now, false).0, Change::Restored);
    assert!(r.link.live().is_some());
    println!(
        "T5 late {} {}",
        r.drops.load(Ordering::SeqCst),
        usize::from(r.link.live().is_some())
    );
}
