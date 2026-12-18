use super::*;
#[test]
fn l6_verify_refuses_identical_replacement() {
    let root = sandbox("replacement");
    let (ch, b) = fixture();
    for name in [LOCK, ANCHOR, "profile.1", "profile.2"] {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        let (mut store, a) = create(&dir, ch.clone(), b.clone()).unwrap();
        let next = action(&ch, &a, false);
        store
            .commit(&a, &next, &Permit::new(&store.lease()))
            .unwrap();
        let file = dir.join(name);
        let backup = root.join(format!("backup-{name}"));
        if let Err(e) = fs::rename(&file, &backup) {
            assert!(
                cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)),
                "{e}"
            );
            continue;
        }
        fs::copy(backup, &file).unwrap();
        assert!(store.verify().is_err(), "{name}");
        assert!(store.maintain().is_err(), "{name}");
    }
}

#[test]
fn l10_failure_boundaries_and_recovery() {
    let (ch, b) = fixture();
    for (stage, expected) in [
        ("half", Error::Failed),
        ("synced", Error::Failed),
        ("permit", Error::Unknown),
        ("linked", Error::Unknown),
        ("reopened", Error::Unknown),
        ("confirmed", Error::Cleanup),
    ] {
        let root = sandbox("faults");
        let (mut store, a) = create(&root, ch.clone(), b.clone()).unwrap();
        let next = action(&ch, &a, false);
        store.set_probe(move |at| {
            if at == stage {
                Err(Error::Failed)
            } else {
                Ok(())
            }
        });
        let permit = Permit::new(&store.lease());
        assert_eq!(store.commit(&a, &next, &permit), Err(expected), "{stage}");
        store.probe = None;
        let stable = if matches!(stage, "linked" | "reopened" | "confirmed") {
            next
        } else {
            a
        };
        assert_eq!(store.verify().unwrap(), stable);
        if expected == Error::Cleanup {
            assert!(!store.writable())
        } else {
            store.maintain().unwrap()
        }
        drop(store);
        let (mut resumed, state) = Store::open(&root, ch.clone()).unwrap();
        assert_eq!(state, stable);
        resumed.maintain().unwrap();
        assert!(!root.join(TEMP).exists());
    }
}

#[test]
fn l6_known_link_then_rollback_is_not_a_failed_save() {
    let dir = sandbox("rollback");
    let (ch, b) = fixture();
    let (mut store, old) = create(&dir, ch.clone(), b).unwrap();
    let next = action(&ch, &old, false);
    store.set_probe(|at| {
        if at == "linked" {
            Err(Error::Failed)
        } else {
            Ok(())
        }
    });
    assert_eq!(
        store.commit(&old, &next, &Permit::new(&store.lease())),
        Err(Error::Unknown)
    );
    let target = dir.join("profile.2");
    if let Err(e) = fs::remove_file(&target) {
        assert!(
            cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)),
            "{e}"
        );
        return;
    }
    if target.exists() {
        if let Ok(s) = store.verify() {
            assert_eq!(s, next)
        }
    } else {
        assert!(store.verify().is_err());
        assert!(store.maintain().is_err());
    }
    assert!(dir.join(TEMP).exists());
}
#[test]
fn l8_original_changed_after_permit_blocks_link() {
    let dir = sandbox("change");
    let (ch, b) = fixture();
    let (mut store, old) = create(&dir, ch.clone(), b).unwrap();
    let next = action(&ch, &old, false);
    let previous = dir.join("profile.1");
    store.set_probe(move |at| {
        if at == "permit" {
            fs::write(&previous, b"replacement")?
        }
        Ok(())
    });
    assert_eq!(
        store.commit(&old, &next, &Permit::new(&store.lease())),
        Err(Error::Unknown)
    );
    assert!(!dir.join("profile.2").exists());
    assert!(store.verify().is_err());
}
