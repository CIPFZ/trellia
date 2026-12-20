use super::*;

const DATA: &[u8] = b"v1:abcd";

fn plan() -> Plan {
    Plan::new(name("temp"), name("new"), DATA.to_vec(), DATA.len()).unwrap()
}

fn lock(s: &Scratch) -> Lease {
    s.open()
        .try_lock(&name("lock"), LockMode::CreateNew)
        .unwrap()
}

fn reject<T>(result: Result<T, Failure>) -> Failure {
    let failure = result.err().expect("应拒绝");
    assert!(failure.temp == name("temp") && failure.target == name("new"));
    let publication = match failure.link {
        Link::NotCalled | Link::Rejected => Publication::NotPublished,
        Link::Unknown | Link::Linked => Publication::Unconfirmed,
    };
    assert_eq!(failure.publication, publication);
    failure
}

fn replace(s: &Scratch, file: &str) {
    let path = s.0.join(file);
    fs::rename(&path, s.0.join("moved")).unwrap();
    fs::write(&path, DATA).unwrap();
}

#[test]
fn p1_plan_budget_roles_and_collisions() {
    for max in [DATA.len() - 1, usize::MAX] {
        assert_eq!(
            failure(Plan::new(name("temp"), name("new"), DATA.to_vec(), max)).reason,
            Reason::Limit
        );
    }
    assert_eq!(
        failure(Plan::new(name("A"), name("a"), vec![], 0)).reason,
        Reason::Conflict
    );
    let s = Scratch::new("roles");
    let mut lease = lock(&s);
    for (a, b) in [("LOCK", "new"), ("temp", "lock")] {
        let e = lease
            .put_new(Plan::new(name(a), name(b), vec![], 0).unwrap())
            .err()
            .unwrap();
        assert_eq!(e.fault.reason, Reason::Conflict);
        assert_eq!(e.cleanup, Cleanup::NotCreated);
        assert!(!e.temp_created);
    }
    assert_eq!(s.open().list(1).unwrap(), [OsString::from("lock")]);
    fs::write(s.0.join("temp"), DATA).unwrap();
    let e = reject(lease.put_new(plan()));
    assert_eq!(e.fault.reason, Reason::Conflict);
    assert!(!e.temp_created);
    assert_eq!(e.link, Link::NotCalled);
    assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
}

#[test]
fn p2_short_and_zero_writes() {
    let s = Scratch::new("short");
    let mut lease = lock(&s);
    lease.inject = |stage, path| {
        if stage == Stage::Write && fs::metadata(path.join("temp"))?.len() == 1 {
            return Ok(0);
        }
        Ok(1)
    };
    let e = reject(lease.put_new(plan()));
    assert_eq!(e.fault.io_kind, Some(io::ErrorKind::WriteZero));
    assert!(e.temp_created && e.temp_object.is_some());
    assert_eq!(e.cleanup, Cleanup::Removed);
    assert_eq!(e.link, Link::NotCalled);
    drop(e);
    lease.inject = |_, _| Ok(1);
    let receipt = lease.put_new(plan()).unwrap();
    assert_eq!(receipt.publication, Publication::Confirmed);
    assert_eq!(receipt.cleanup, Cleanup::Removed);
    assert!(receipt.temp_object.same_file(&receipt.object));
    assert_eq!(fs::read(s.0.join("new")).unwrap(), DATA);
}

#[test]
fn p2_file_sync_and_cleanup_keep_both_causes() {
    let s = Scratch::new("sync");
    let mut lease = lock(&s);
    lease.inject = |stage, _| match stage {
        Stage::FileSync => Err(io::Error::from_raw_os_error(5)),
        Stage::Cleanup => Err(io::ErrorKind::PermissionDenied.into()),
        _ => Ok(usize::MAX),
    };
    let e = reject(lease.prepare(plan()));
    assert_eq!(e.fault.raw_os_error, Some(5));
    assert_eq!(e.fault.stage, Stage::FileSync);
    assert!(matches!(
        e.cleanup,
        Cleanup::Failed(Fault {
            reason: Reason::Denied,
            ..
        })
    ));
    assert!(e.temp_created && e.temp_object.is_some());
    assert_eq!(e.link, Link::NotCalled);
    assert!(!s.0.join("new").exists());
}

#[test]
fn p2_reopen_rejects_same_bytes_replacement() {
    let s = Scratch::new("reopen");
    let mut lease = lock(&s);
    lease.inject = |stage, path| {
        if stage == Stage::Prepare {
            fs::rename(path.join("temp"), path.join("moved"))?;
            fs::write(path.join("temp"), DATA)?;
        }
        Ok(usize::MAX)
    };
    let e = reject(lease.prepare(plan()));
    assert_eq!(e.fault.reason, Reason::Changed);
    assert!(matches!(e.cleanup, Cleanup::OwnershipUnknown(_)));
    assert!(
        e.temp_object
            .unwrap()
            .same_file(&s.open().inspect(&name("moved")).unwrap())
    );
    assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
}

#[test]
fn p3_prepare_recheck_before_publish_or_abort() {
    for (label, swap) in [("value", false), ("identity", true)] {
        let s = Scratch::new(label);
        let mut lease = lock(&s);
        let p = lease.prepare(plan()).unwrap();
        assert_eq!(p.bytes(), DATA);
        p.directory().recheck(p.temp(), p.temp_object()).unwrap();
        if swap {
            replace(&s, "temp")
        } else {
            fs::write(s.0.join("temp"), b"v1:wxyz").unwrap()
        }
        let e = reject(p.publish());
        assert_eq!(e.link, Link::NotCalled);
        assert_eq!(
            e.fault.reason,
            if swap {
                Reason::Changed
            } else {
                Reason::Mismatch
            }
        );
        assert!(matches!(e.cleanup, Cleanup::OwnershipUnknown(_)));
        assert!(s.0.join("temp").exists() && !s.0.join("new").exists());
    }
    let s = Scratch::new("abort");
    let mut lease = lock(&s);
    let p = lease.prepare(plan()).unwrap();
    replace(&s, "temp");
    assert!(matches!(p.abort(), Cleanup::OwnershipUnknown(_)));
    assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
}

#[test]
fn p3_recheck_lock_and_link_counts() {
    for file in ["temp", "lock"] {
        let s = Scratch::new(&format!("extra-{file}"));
        let mut lease = lock(&s);
        let p = lease.prepare(plan()).unwrap();
        fs::hard_link(s.0.join(file), s.0.join("extra")).unwrap();
        let e = reject(p.publish());
        assert_eq!(e.link, Link::NotCalled);
        assert!(matches!(e.cleanup, Cleanup::OwnershipUnknown(_)));
        assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
    }
}

#[test]
fn p4_authorization_race_has_one_winner() {
    use std::sync::{
        Barrier,
        atomic::{AtomicU8, Ordering::SeqCst},
    };
    for cancel_first in [true, false] {
        let s = Scratch::new(if cancel_first { "cancel" } else { "allow" });
        let mut lease = lock(&s);
        let gate = AtomicU8::new(0);
        let barrier = Barrier::new(2);
        let p = lease.prepare(plan()).unwrap();
        std::thread::scope(|scope| {
            let cancel = scope.spawn(|| {
                if !cancel_first {
                    barrier.wait();
                }
                let won = gate.compare_exchange(0, 1, SeqCst, SeqCst).is_ok();
                if cancel_first {
                    barrier.wait();
                }
                won
            });
            let target = p.target().clone();
            if cancel_first {
                barrier.wait();
            }
            let allowed = gate.compare_exchange(0, 2, SeqCst, SeqCst).is_ok();
            if !cancel_first {
                barrier.wait();
            }
            assert_ne!(cancel.join().unwrap(), allowed);
            if allowed {
                let linked = p.publish().unwrap();
                let verified = linked.verify().unwrap();
                assert_eq!(verified.bytes(), DATA);
                verified
                    .directory()
                    .recheck(&target, verified.object())
                    .unwrap();
                let receipt = verified.confirm().unwrap();
                assert_eq!(receipt.cleanup, Cleanup::Retained);
                assert!(receipt.object.same_file(&receipt.temp_object));
                assert_eq!(receipt.object.links().unwrap(), 2);
            } else {
                assert_eq!(p.abort(), Cleanup::Removed);
            }
        });
        lease.check().unwrap();
        assert_eq!(s.0.join("new").exists(), !cancel_first);
    }
}

#[test]
fn p5_collision_after_prepare_does_not_retry() {
    let s = Scratch::new("race");
    let mut lease = lock(&s);
    let p = lease.prepare(plan()).unwrap();
    fs::write(s.0.join("new"), b"other").unwrap();
    let e = reject(p.publish());
    assert_eq!(e.fault.reason, Reason::Conflict);
    assert_eq!(e.link, Link::Rejected);
    assert_eq!(e.cleanup, Cleanup::Removed);
    assert_eq!(fs::read(s.0.join("new")).unwrap(), b"other");
    assert_eq!(s.open().list(2).unwrap().len(), 2);
}

#[test]
fn p5_ambiguous_link_and_lost_result_require_silent_recheck() {
    let s = Scratch::new("unknown");
    let mut lease = lock(&s);
    fs::write(s.0.join("old"), b"old").unwrap();
    let before = s.open().read(&name("old"), 3).unwrap();
    lease.inject = |stage, _| {
        if stage == Stage::Link {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(usize::MAX)
        }
    };
    let e = reject(lease.put_new(plan()));
    assert_eq!(e.link, Link::Unknown);
    assert_eq!(e.cleanup, Cleanup::Retained);
    lease.check().unwrap();
    let dir = lease.directory();
    let mut names = dir.list(4).unwrap();
    names.sort();
    assert_eq!(names, ["lock", "new", "old", "temp"]);
    let old = dir.read(&name("old"), 3).unwrap();
    assert!(old.object().same_file(before.object()));
    assert_eq!(old.bytes(), before.bytes());
    let new = dir.read(&name("new"), DATA.len()).unwrap();
    assert!(e.temp_object.unwrap().same_file(new.object()));
    dir.recheck(&name("temp"), new.object()).unwrap();
    assert_eq!(new.object().links().unwrap(), 2);
    assert_eq!(new.bytes(), DATA);
    dir.sync().unwrap();
    lease.check().unwrap();
    lease.release().unwrap();
    let reopened = s
        .open()
        .try_lock(&name("lock"), LockMode::Existing)
        .unwrap();
    assert_eq!(
        reopened
            .directory()
            .read(&name("new"), DATA.len())
            .unwrap()
            .bytes(),
        DATA
    );
}

#[test]
fn p6_cleanup_requires_both_names_and_is_idempotent() {
    for file in ["temp", "new"] {
        let s = Scratch::new(&format!("swap-{file}"));
        let mut lease = lock(&s);
        let mut linked = lease.prepare(plan()).unwrap().publish().unwrap();
        replace(&s, file);
        assert!(matches!(
            linked.cleanup_temp(),
            Cleanup::OwnershipUnknown(_)
        ));
        assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
        let e = reject(linked.verify());
        assert_eq!(e.link, Link::Linked);
        assert!(matches!(e.cleanup, Cleanup::OwnershipUnknown(_)));
    }
    let s = Scratch::new("once");
    let mut lease = lock(&s);
    let mut linked = lease.prepare(plan()).unwrap().publish().unwrap();
    assert_eq!(linked.cleanup_temp(), Cleanup::Removed);
    fs::write(s.0.join("temp"), DATA).unwrap();
    assert_eq!(linked.cleanup_temp(), Cleanup::Removed);
    assert_eq!(reject(linked.verify()).link, Link::Linked);
    assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
}

#[test]
fn p6_cleanup_failure_preserves_confirmation_and_faults() {
    for sync_fail in [true, false] {
        let s = Scratch::new(if sync_fail { "both" } else { "cleanup" });
        let mut lease = lock(&s);
        lease.inject = if sync_fail {
            |stage, _| match stage {
                Stage::Cleanup | Stage::Sync => Err(io::ErrorKind::PermissionDenied.into()),
                _ => Ok(usize::MAX),
            }
        } else {
            |stage, _| {
                if stage == Stage::Cleanup {
                    Err(io::ErrorKind::PermissionDenied.into())
                } else {
                    Ok(usize::MAX)
                }
            }
        };
        let cleanup = if sync_fail {
            let e = reject(lease.put_new(plan()));
            assert_eq!(e.fault.stage, Stage::Sync);
            assert_eq!(e.link, Link::Linked);
            assert!(e.object.is_some());
            e.cleanup
        } else {
            let r = lease.put_new(plan()).unwrap();
            assert_eq!(r.publication, Publication::Confirmed);
            r.cleanup
        };
        assert!(matches!(
            cleanup,
            Cleanup::Failed(Fault {
                stage: Stage::Cleanup,
                ..
            })
        ));
        assert_eq!(fs::read(s.0.join("new")).unwrap(), DATA);
    }
}

#[test]
fn p7_verify_and_confirm_recheck_value_and_identity() {
    for confirm in [false, true] {
        for swap in [false, true] {
            let s = Scratch::new(&format!("formal-{confirm}-{swap}"));
            let mut lease = lock(&s);
            let mut linked = lease.prepare(plan()).unwrap().publish().unwrap();
            assert_eq!(linked.cleanup_temp(), Cleanup::Removed);
            let change = || {
                if swap {
                    replace(&s, "new")
                } else {
                    fs::write(s.0.join("new"), b"v1:wxyz").unwrap()
                }
            };
            let e = if confirm {
                let verified = linked.verify().unwrap();
                change();
                reject(verified.confirm())
            } else {
                change();
                reject(linked.verify())
            };
            assert_eq!(e.link, Link::Linked);
            assert_eq!(
                e.fault.reason,
                if swap {
                    Reason::Changed
                } else {
                    Reason::Mismatch
                }
            );
            assert_eq!(e.cleanup, Cleanup::Removed);
        }
    }
}

#[test]
fn p7_stop_and_drop_are_not_confirmation_or_rollback() {
    for mode in 0..4 {
        let s = Scratch::new(&format!("drop-{mode}"));
        let mut lease = lock(&s);
        let p = lease.prepare(plan()).unwrap();
        match mode {
            0 => drop(p),
            1 => drop(p.publish().unwrap()),
            2 => assert_eq!(p.publish().unwrap().stop().link, Link::Linked),
            _ => assert_eq!(
                p.publish().unwrap().verify().unwrap().stop().publication,
                Publication::Unconfirmed
            ),
        }
        assert!(s.0.join("temp").exists());
        assert_eq!(s.0.join("new").exists(), mode > 0);
    }
}

#[test]
fn p8_zero_record_and_thread_evidence() {
    fn send<T: Send>() {}
    send::<Failure>();
    send::<Receipt>();
    let s = Scratch::new("empty");
    let mut lease = lock(&s);
    let r = lease
        .put_new(Plan::new(name("temp"), name("new"), vec![], 0).unwrap())
        .unwrap();
    assert!(r.object.is_empty());
    assert!(r.temp == name("temp") && r.target == name("new"));
    assert!(s.open().read(&name("new"), 0).unwrap().bytes().is_empty());
}

#[test]
fn p5_lost_response_is_never_a_system_rejection() {
    for denied in [true, false] {
        let s = Scratch::new(&format!("lost-{denied}"));
        let mut lease = lock(&s);
        lease.inject = if denied {
            |stage, _| {
                if stage == Stage::Link {
                    Err(io::ErrorKind::PermissionDenied.into())
                } else {
                    Ok(usize::MAX)
                }
            }
        } else {
            |stage, _| {
                if stage == Stage::Link {
                    Err(io::ErrorKind::AlreadyExists.into())
                } else {
                    Ok(usize::MAX)
                }
            }
        };
        let e = reject(lease.put_new(plan()));
        assert_eq!(e.link, Link::Unknown);
        assert_eq!(e.cleanup, Cleanup::Retained);
        assert_eq!(fs::read(s.0.join("new")).unwrap(), DATA);
        assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
    }
}

#[test]
fn p7_change_during_sync_prevents_confirmation() {
    let s = Scratch::new("during-sync");
    let mut lease = lock(&s);
    lease.inject = |stage, path| {
        if stage == Stage::Sync {
            fs::write(path.join("new"), b"v1:wxyz")?;
        }
        Ok(usize::MAX)
    };
    let e = reject(lease.put_new(plan()));
    assert_eq!(e.link, Link::Linked);
    assert_eq!(e.fault.reason, Reason::Mismatch);
    assert_eq!(e.cleanup, Cleanup::Removed);
    assert!(e.object.is_some());
}

#[test]
fn p7_missing_formal_file_and_changed_lock_do_not_roll_back() {
    let s = Scratch::new("missing-target");
    let mut lease = lock(&s);
    let linked = lease.prepare(plan()).unwrap().publish().unwrap();
    fs::rename(s.0.join("new"), s.0.join("moved")).unwrap();
    let e = reject(linked.verify());
    assert_eq!(e.link, Link::Linked);
    assert_eq!(e.fault.reason, Reason::Missing);
    assert_eq!(e.fault.stage, Stage::Verify);
    assert_eq!(fs::read(s.0.join("temp")).unwrap(), DATA);
    fs::rename(s.0.join("moved"), s.0.join("new")).unwrap();
    lease.check().unwrap();
    assert_eq!(s.open().list(3).unwrap().len(), 3);

    let s = Scratch::new("changed-lock");
    let mut lease = lock(&s);
    let verified = lease
        .prepare(plan())
        .unwrap()
        .publish()
        .unwrap()
        .verify()
        .unwrap();
    fs::rename(s.0.join("lock"), s.0.join("old-lock")).unwrap();
    fs::write(s.0.join("lock"), []).unwrap();
    let e = reject(verified.confirm());
    assert_eq!(e.link, Link::Linked);
    assert_eq!(e.fault.stage, Stage::Lock);
    assert!(e.object.is_some());
    assert_eq!(fs::read(s.0.join("new")).unwrap(), DATA);
}
