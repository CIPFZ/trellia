//! UC-86 L8。相邻合法、校验正确也不能提前到达节点或凭空增加确认数。
use super::*;

fn path() -> (Arc<Chapter>, Vec<State>) {
    let (chapter, _) = fixture();
    let mut states = vec![State::decode(include_bytes!("format/v01-S1.bin")).unwrap()];
    for _ in 0..6 {
        states.push(action(&chapter, states.last().unwrap(), false));
    }
    (chapter, states)
}

fn reject_pair(ch: &Arc<Chapter>, left: State, right: State) {
    // 保留两个各自完整、相邻动作自洽的正式代。写入时重算校验。
    assert_eq!(left.next(right.kind, right.current.clone()).unwrap(), right);
    let dir = sandbox("early");
    File::create_new(dir.join(LOCK)).unwrap();
    fs::write(dir.join(ANCHOR), codec::anchor((1, 2)).unwrap()).unwrap();
    for row in [&left, &right] {
        let bytes = row.encode().unwrap();
        assert_eq!(State::decode(&bytes).unwrap(), *row);
        fs::write(dir.join(format!("profile.{}", row.v % 3)), bytes).unwrap();
    }
    assert_eq!(Store::open(&dir, ch.clone()).unwrap_err(), Error::Invalid);
}

#[test]
fn l8_early_lamp_with_resealed_c1_and_s2() {
    let (ch, p) = path();
    let c1 = State {
        n: 1,
        first: 1,
        ..p[1].clone()
    };
    reject_pair(&ch, c1.clone(), action(&ch, &c1, false));
}

#[test]
fn l8_early_s5_confirm_with_resealed_neighbors() {
    let (ch, p) = path();
    let s5 = State {
        v: 5,
        ..p[5].clone()
    };
    reject_pair(&ch, s5.clone(), action(&ch, &s5, false));
}

#[test]
fn l8_unread_batch_cannot_reach_c2_in_four_generations() {
    let (ch, p) = path();
    let c2 = p[2].next(Kind::Step, p[4].current.clone()).unwrap();
    reject_pair(&ch, p[2].clone(), c2);
}

#[test]
fn l8_resealed_bookmark_source_predates_route() {
    let (ch, p) = path();
    let early = State {
        bookmark: Some(p[6].current.clone()),
        bookmark_v: 6,
        v: 10,
        ..p[6].clone()
    };
    reject_pair(&ch, early.clone(), action(&ch, &early, true));
}

#[test]
fn l8_repeated_confirmation_and_counter_limits() {
    let (ch, p) = path();
    let first = State {
        n: 2,
        v: 8,
        ..p[6].clone()
    };
    reject_pair(&ch, first.clone(), action(&ch, &first, true));
    let back = State {
        n: 1,
        first: 1,
        v: 7,
        kind: Kind::Back,
        ..p[5].clone()
    };
    reject_pair(&ch, back.clone(), action(&ch, &back, false));
    let overflow = State {
        v: u64::MAX,
        n: u64::MAX - 1,
        ..p[6].clone()
    };
    assert!(codec::validate(&ch, &overflow, (1, 2)).is_err());
}

#[test]
fn l8_first_and_repeated_confirmation_then_back_skip_and_bookmark() {
    let (ch, b) = fixture();
    let root = sandbox("earliest");
    let (mut store, mut state) = create(&root, ch.clone(), b).unwrap();
    let mut live = Session::start(ch.clone()).unwrap().0;
    let mut seen = BTreeSet::new();
    for v in 2..=11 {
        let back = |node: &str| {
            Action::Back(
                live.view()
                    .checkpoints()
                    .find(|(_, p)| p.node() == node)
                    .unwrap()
                    .0,
            )
        };
        let (kind, action) = match v {
            3 => (Kind::Step, Action::Choose("light".into())),
            6 => (Kind::Step, Action::Choose("signal".into())),
            7 | 9 => (Kind::Confirm, Action::Advance),
            8 => (Kind::Back, back("S5")),
            10 => (Kind::Back, back("S2")),
            11 => (Kind::Step, Action::SkipRead),
            _ => (Kind::Step, Action::Advance),
        };
        let commit = live
            .apply(
                &live.view().ticket(),
                action,
                &Reading {
                    language: "zh",
                    variant: "",
                    seen: &seen,
                },
            )
            .unwrap();
        seen.extend(commit.read);
        let next = state.next(kind, live.snapshot().encode().unwrap()).unwrap();
        store
            .commit(&state, &next, &Permit::new(&store.lease()))
            .unwrap();
        state = next;
        assert_eq!(state.v, v);
        if v == 7 || v == 9 {
            assert_eq!(
                (name(&ch, &state), state.n),
                ("E1".into(), if v == 7 { 1 } else { 2 })
            );
        }
    }
    assert_eq!(name(&ch, &state), "C2");
    let saved = state.next(Kind::Save, state.current.clone()).unwrap();
    store
        .commit(&state, &saved, &Permit::new(&store.lease()))
        .unwrap();
    assert_eq!(saved.bookmark_v, 11);
    let mark = Snapshot::decode(&ch, saved.bookmark.as_ref().unwrap()).unwrap();
    live.restore(&live.view().ticket(), &mark).unwrap();
    state = saved
        .next(Kind::Load, live.snapshot().encode().unwrap())
        .unwrap();
    store
        .commit(&saved, &state, &Permit::new(&store.lease()))
        .unwrap();
    drop(store);
    assert_eq!(Store::open(&root, ch).unwrap().1, state);
}

#[test]
fn l8_earliest_s5_bookmark_load_and_repeat_confirm() {
    let (ch, p) = path();
    let mut state = p[5].clone();
    for kind in [Kind::Save, Kind::Confirm, Kind::Load, Kind::Confirm] {
        let next = match kind {
            Kind::Save => state.next(kind, state.current.clone()).unwrap(),
            Kind::Load => state.next(kind, state.bookmark.clone().unwrap()).unwrap(),
            _ => action(&ch, &state, false),
        };
        let from = codec::validate(&ch, &state, (1, 2)).unwrap();
        let to = codec::validate(&ch, &next, (1, 2)).unwrap();
        codec::adjacent(&state, &from, &next, &to).unwrap();
        state = next;
    }
    assert_eq!((state.v, state.n, state.bookmark_v), (10, 2, 6));
}
