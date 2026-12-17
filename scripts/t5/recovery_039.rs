// ADR-039: Rig calls the actual constructor with both synchronous timestamps.
// Immediate entry means one retained worker per entered, unreturned mock call.
fn t5_failed(elapsed: Duration) -> Rig {
    Rig::timed(false, elapsed, true)
}

fn t5_eligible(r: &Rig) -> usize {
    usize::from(r.link.pending.as_ref().is_some_and(|p| p.result.is_some()))
}

fn t5_release(r: &mut Rig, end: u64) -> [i32; 3] {
    let (wake, calls) = window_waker();
    let (mut old, _) = r.senders.borrow_mut().remove(0);
    old.wake = Arc::downgrade(&wake);
    let now = r.at(end);
    assert!(old.send(Ok(fake(&r.drops)), now).is_err());
    assert_eq!(r.drops.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let before = r.link.needs_maintenance();
    // Returning the rejected stream is not a completion signal.
    assert_eq!(r.link.maintain(now, false), (Change::None, None));
    assert_eq!(r.launches(), 1);
    drop(old);
    let after = r.link.needs_maintenance();
    assert_eq!(r.launches(), 1);
    [
        before.into(),
        after.into(),
        calls.load(Ordering::SeqCst) as i32,
    ]
}
