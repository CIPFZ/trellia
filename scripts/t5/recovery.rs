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

// Record policy gaps separately from a green regression run.
#[test]
fn t5_diagnose() {
    let mut r = Rig::new(false);
    r.link.request_retry();
    r.link.maintain(r.at(0), false);
    println!("T5 initial_gap_starts {}", r.launches());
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
    assert!(
        r.senders
            .borrow_mut()
            .remove(0)
            .send(Ok(fake(&r.drops)))
            .is_err()
    );
    r.complete(true).unwrap();
    assert_eq!(r.link.maintain(r.at(13), false).0, Change::Restored);
}
