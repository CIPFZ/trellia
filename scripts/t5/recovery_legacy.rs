// ADR-028: constructor only receives the time at which synchronous open returned.
fn t5_failed(elapsed: Duration) -> Rig {
    let mut r = Rig::new(false);
    let launch = r.link.launch.take().unwrap();
    r.link = Link::new(Err(OpenFailure::plain("startup")), launch, r.t0 + elapsed);
    r
}

fn t5_eligible(r: &Rig) -> usize {
    usize::from(r.link.pending.is_some())
}

// No completion token or notification in this interface.
fn t5_release(r: &mut Rig, _end: u64) -> [i32; 3] {
    let old = r.senders.borrow_mut().remove(0);
    assert!(old.send(Ok(fake(&r.drops))).is_err());
    [-1; 3]
}
