//! ADR-035，G3.7 A1～A9 的纯求值验收。G3.5 固定的小狐狸数据与 assets/demo/fox/character.ron 一致。
use trellia_animation::*;

const TORSO: u32 = 1;
const ELBOW: u32 = 2;
const WRIST: u32 = 3;
const HAND: u32 = 3;
const EYES: u32 = 4;
const OPEN: u32 = 3;
const FIST: u32 = 4;
const EYES_OPEN: u32 = 5;
const EYES_CLOSED: u32 = 6;
const IDLE: u32 = 10;
const WAVE: u32 = 20;
const CLICK: u32 = 100;
const BELL: u32 = 1;

fn key<T>(at: u32, value: T) -> Key<T> {
    Key {
        at,
        value,
        curve: Curve::Linear,
    }
}
fn deg(d: f32) -> f32 {
    d.to_radians()
}
fn image(id: u32, w: f32, h: f32, ax: f32, ay: f32) -> Attachment {
    let mut a = Attachment::new(id, Vec2::new(w, h), Vec2::new(ax, ay));
    a.mount.scale = Vec2::splat(0.5);
    a
}

fn fox() -> Model {
    let torso = Joint::new(TORSO, None);
    let mut elbow = Joint::new(ELBOW, Some(TORSO));
    elbow.rest.translation = Vec2::new(46., -54.);
    let mut wrist = Joint::new(WRIST, Some(ELBOW));
    wrist.rest.translation = Vec2::new(0., -32.);
    let mut hand = Slot::new(HAND, WRIST, image(OPEN, 68., 68., 34., 56.));
    hand.attachments.push(image(FIST, 52., 56., 26., 44.));
    hand.rest = Some(FIST);
    let mut eyes = Slot::new(EYES, TORSO, image(EYES_OPEN, 112., 44., 56., 274.));
    eyes.attachments
        .push(image(EYES_CLOSED, 112., 44., 56., 274.));
    let mut idle = Clip::new(IDLE, 4800, true);
    idle.tracks = vec![
        Track::Translation {
            joint: TORSO,
            keys: vec![
                key(0, Vec2::ZERO),
                key(2400, Vec2::new(0., -2.)),
                key(4800, Vec2::ZERO),
            ],
        },
        Track::Attachment {
            slot: EYES,
            keys: vec![
                Step {
                    at: 0,
                    value: Some(EYES_OPEN),
                },
                Step {
                    at: 1680,
                    value: Some(EYES_CLOSED),
                },
                Step {
                    at: 1920,
                    value: Some(EYES_OPEN),
                },
            ],
        },
        Track::Rotation {
            joint: WRIST,
            keys: vec![key(0, 0.)],
        },
        Track::Attachment {
            slot: HAND,
            keys: vec![Step {
                at: 0,
                value: Some(FIST),
            }],
        },
    ];
    let mut wave = Clip::new(WAVE, 7200, false);
    wave.tracks = vec![
        Track::Rotation {
            joint: WRIST,
            keys: [0., 30., 0., -30., 0.]
                .into_iter()
                .enumerate()
                .map(|(i, d)| key(i as u32 * 1800, deg(d)))
                .collect(),
        },
        Track::Rotation {
            joint: ELBOW,
            keys: vec![key(0, 0.), key(1800, deg(20.))],
        },
        Track::Attachment {
            slot: HAND,
            keys: vec![
                Step {
                    at: 1800,
                    value: Some(OPEN),
                },
                Step {
                    at: 5400,
                    value: Some(FIST),
                },
            ],
        },
    ];
    wave.markers = vec![Marker { at: 1800, id: BELL }];
    Model {
        id: 1,
        joints: vec![torso, elbow, wrist],
        slots: vec![
            Slot::new(1, TORSO, image(1, 400., 472., 200., 412.)),
            Slot::new(2, ELBOW, image(2, 44., 108., 22., 86.)),
            hand,
            eyes,
        ],
        order: vec![1, 4, 2, 3],
        clips: vec![idle, wave],
        interaction: Some(Interaction {
            idle: IDLE,
            responses: vec![Response {
                trigger: CLICK,
                clip: WAVE,
                enter: 0,
                exit: 720,
                writes: vec![
                    Property::Rotation(ELBOW),
                    Property::Rotation(WRIST),
                    Property::Attachment(HAND),
                ],
            }],
        }),
    }
}

/// 一行可比较的观察值：待机相位、躯干偏移、肘角、腕角、眼睛、手型、阶段。
#[derive(Clone, Debug, PartialEq)]
struct Row {
    idle: u32,
    torso: f32,
    elbow: f32,
    wrist: f32,
    eyes: u32,
    hand: u32,
    phase: Phase,
}

fn observe(p: &mut Performer) -> Row {
    let status = p.status();
    let pose = p.evaluate(Affine2::IDENTITY).unwrap();
    let part = |slot| {
        pose.parts()
            .iter()
            .find(|x| x.slot == slot)
            .map_or(0, |x| x.attachment)
    };
    Row {
        idle: status.idle_position,
        torso: pose.local(TORSO).unwrap().translation.y,
        elbow: pose.local(ELBOW).unwrap().rotation.to_degrees(),
        wrist: pose.local(WRIST).unwrap().rotation.to_degrees(),
        eyes: part(EYES),
        hand: part(HAND),
        phase: status.phase,
    }
}

fn op(seq: u64, at: u64, control: Control) -> Op {
    Op {
        instance: 7,
        seq,
        at,
        expect: None,
        control,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}
fn performer() -> Performer {
    Performer::new(Character::build(fox()).unwrap(), 7).unwrap()
}

/// 时刻、待机相位、躯干偏移、肘角、腕角、眼睛、手型、阶段与新通知。
type Expect = (u64, u32, f32, f32, f32, u32, u32, Phase, &'static [Event]);

#[test]
fn wave_table_matches_g3_acceptance() {
    let mut p = performer();
    let start = p.advance(0, &[op(1, 0, Control::Trigger(CLICK))]).unwrap();
    assert_eq!(start.acks[0].verdict, Verdict::Accepted);
    let table: [Expect; 10] = [
        (0, 0, 0., 0., 0., EYES_OPEN, FIST, Phase::Active, &[]),
        (
            1680,
            1680,
            -1.4,
            18.666667,
            28.,
            EYES_CLOSED,
            FIST,
            Phase::Active,
            &[],
        ),
        (
            1800,
            1800,
            -1.5,
            20.,
            30.,
            EYES_CLOSED,
            OPEN,
            Phase::Active,
            &[Event::Marker(BELL)],
        ),
        (
            1920,
            1920,
            -1.6,
            20.,
            28.,
            EYES_OPEN,
            OPEN,
            Phase::Active,
            &[],
        ),
        (4800, 0, 0., 20., -20., EYES_OPEN, OPEN, Phase::Active, &[]),
        (
            5400,
            600,
            -0.5,
            20.,
            -30.,
            EYES_OPEN,
            FIST,
            Phase::Active,
            &[],
        ),
        (
            6480,
            1680,
            -1.4,
            20.,
            -12.,
            EYES_CLOSED,
            FIST,
            Phase::Active,
            &[],
        ),
        (
            7200,
            2400,
            -2.,
            20.,
            0.,
            EYES_OPEN,
            FIST,
            Phase::Return,
            &[Event::Complete],
        ),
        (
            7560,
            2760,
            -1.7,
            10.,
            0.,
            EYES_OPEN,
            FIST,
            Phase::Return,
            &[],
        ),
        (7920, 3120, -1.4, 0., 0., EYES_OPEN, FIST, Phase::Idle, &[]),
    ];
    let mut now = 0;
    for (at, idle, torso, elbow, wrist, eyes, hand, phase, events) in table {
        let got: Vec<_> = p
            .advance(at - now, &[])
            .unwrap()
            .cues
            .iter()
            .map(|c| c.event)
            .collect();
        now = at;
        assert_eq!(got, events, "时刻 {at}");
        let row = observe(&mut p);
        assert_eq!(
            (row.idle, row.eyes, row.hand, row.phase),
            (idle, eyes, hand, phase),
            "时刻 {at}"
        );
        for (name, a, b) in [
            ("躯干", row.torso, torso),
            ("肘", row.elbow, elbow),
            ("腕", row.wrist, wrist),
        ] {
            assert!(close(a, b), "时刻 {at} {name} {a} != {b}");
        }
    }
    let again = p
        .advance(0, &[op(2, 7920, Control::Trigger(CLICK))])
        .unwrap();
    assert_eq!(again.acks[0].verdict, Verdict::Accepted);
}

type Logical = (u64, Layer, u64, u32, i64, u32, Event);
fn logical(c: &Cue) -> Logical {
    (
        c.time,
        c.layer,
        c.generation,
        c.clip,
        c.cycle,
        c.at,
        c.event,
    )
}
fn bells(cues: &[Logical]) -> usize {
    cues.iter().filter(|c| c.6 == Event::Marker(BELL)).count()
}
fn completes(cues: &[Logical]) -> usize {
    cues.iter().filter(|c| c.6 == Event::Complete).count()
}

/// 按给定步长循环推进到 total。操作交给第一次终点不早于其时刻的调用，采样点强制成为调用终点。
fn drive(
    p: &mut Performer,
    total: u64,
    steps: &[u64],
    ops: &[Op],
    samples: &[u64],
) -> (Vec<(u64, Row)>, Vec<Logical>) {
    let mut rows = vec![];
    let mut cues = vec![];
    let mut now = p.status().time;
    let mut next = 0;
    let mut steps = steps.iter().copied().cycle();
    while now < total || next < ops.len() {
        let mut end = (now + steps.next().unwrap()).min(total);
        if let Some(&s) = samples.iter().find(|&&s| s > now) {
            end = end.min(s);
        }
        if samples.contains(&now) && rows.is_empty() {
            end = now;
        }
        let take = ops[next..].iter().take_while(|o| o.at <= end).count();
        let batch = &ops[next..next + take];
        next += take;
        let out = p.advance(end - now, batch).unwrap();
        cues.extend(out.cues.iter().map(logical));
        now = end;
        if samples.contains(&now) && rows.last().is_none_or(|(t, _)| *t != now) {
            rows.push((now, observe(p)));
        }
        if now >= total && next >= ops.len() {
            break;
        }
    }
    (rows, cues)
}

const POINTS: [u64; 10] = [0, 1680, 1800, 1920, 4800, 5400, 6480, 7200, 7560, 7920];

#[test]
fn frame_partitions_agree_on_poses_and_logical_cues() {
    let ops = [
        op(1, 0, Control::Trigger(CLICK)),
        op(2, 1800, Control::Trigger(CLICK)),
        op(3, 7920, Control::Trigger(CLICK)),
        op(4, 9000, Control::Cancel),
        op(5, 9000, Control::Trigger(CLICK)),
    ];
    let mut samples = POINTS.to_vec();
    samples.extend([9000, 9720, 20000]);
    let reference = drive(&mut performer(), 20000, &[120], &ops, &samples);
    assert_eq!(reference.0.len(), samples.len());
    assert_eq!(bells(&reference.1), 1);
    assert_eq!(completes(&reference.1), 1);
    for steps in [
        &[240][..],
        &[50],
        &[0, 1, 3, 220, 600, 7199, 13, 0, 0, 77],
        &[0, 0, 0, 37],
    ] {
        let got = drive(&mut performer(), 20000, steps, &ops, &samples);
        assert_eq!(got.1, reference.1, "{steps:?}");
        for ((t, a), (u, b)) in got.0.iter().zip(&reference.0) {
            assert_eq!(
                (t, a.idle, a.eyes, a.hand, a.phase),
                (u, b.idle, b.eyes, b.hand, b.phase)
            );
            for (x, y) in [(a.torso, b.torso), (a.elbow, b.elbow), (a.wrist, b.wrist)] {
                assert!(close(x, y), "{steps:?} @{t}: {x} {y}");
            }
        }
    }
    // 一次大步只比较最终姿态和完整通知。
    let mut big = performer();
    let (_, cues) = drive(&mut big, 20000, &[20000], &ops, &[]);
    assert_eq!(cues, reference.1);
    assert_eq!(observe(&mut big), reference.0.last().unwrap().1);
}

fn cancel_at(at: u64) -> Vec<Logical> {
    let ops = [
        op(1, 0, Control::Trigger(CLICK)),
        op(2, at, Control::Cancel),
    ];
    drive(&mut performer(), 9000, &[120], &ops, &[]).1
}

#[test]
fn interruptions_decide_the_bell_once() {
    assert_eq!(bells(&cancel_at(1680)), 0);
    assert_eq!(bells(&cancel_at(1800)), 0);
    assert_eq!(bells(&cancel_at(1920)), 1);
    for at in [1680, 1800, 1920] {
        assert_eq!(completes(&cancel_at(at)), 0);
    }
    // 同一调用跨过 1800 的取消也只看演出时刻。
    let mut p = performer();
    let out = p
        .advance(
            3000,
            &[
                op(1, 0, Control::Trigger(CLICK)),
                op(2, 1800, Control::Cancel),
            ],
        )
        .unwrap();
    assert!(out.cues.is_empty());
    // 1800 的普通重复点击被忽略，铃声照常。
    let ops = [
        op(1, 0, Control::Trigger(CLICK)),
        op(2, 1800, Control::Trigger(CLICK)),
    ];
    let mut p = performer();
    let out = p.advance(1800, &ops).unwrap();
    assert_eq!(out.acks[1].verdict, Verdict::Busy);
    assert_eq!(out.cues.len(), 1);
    // 已提交 1800 后收到“现在取消”，不撤回已交付的铃声。
    let mut p = performer();
    let first = p
        .advance(1800, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    assert_eq!(first.cues.len(), 1);
    let later = p.advance(0, &[op(2, 1800, Control::Cancel)]).unwrap();
    assert_eq!(later.acks[0].verdict, Verdict::Accepted);
    assert!(later.cues.is_empty());
    assert_eq!(p.status().phase, Phase::Return);
    // 早于已提交时刻的迟到控制被拒绝，状态不变。
    let before = p.status();
    assert!(p.advance(10, &[op(3, 1799, Control::Cancel)]).is_err());
    assert_eq!(p.status(), before);
}

fn with_end_marker(exit: u32) -> Performer {
    let mut m = fox();
    m.clips[1].markers.push(Marker { at: 7200, id: 9 });
    m.clips[1].markers.push(Marker { at: 0, id: 8 });
    m.interaction.as_mut().unwrap().responses[0].exit = exit;
    Performer::new(Character::build(m).unwrap(), 7).unwrap()
}

#[test]
fn end_marker_then_complete_unless_interrupted() {
    let events = |p: &mut Performer, dt, ops: &[Op]| -> (Vec<(u64, Event)>, Vec<Verdict>) {
        let out = p.advance(dt, ops).unwrap();
        (
            out.cues.iter().map(|c| (c.generation, c.event)).collect(),
            out.acks.iter().map(|a| a.verdict).collect(),
        )
    };
    let start = [op(1, 0, Control::Trigger(CLICK))];
    // 自然到达：末端标记先于完成。新层零点标记在首次正向推进时交付。
    let mut p = with_end_marker(720);
    let (e, _) = events(&mut p, 1, &start);
    assert_eq!(e, [(1, Event::Marker(8))]);
    let (e, _) = events(&mut p, 7199, &[]);
    assert_eq!(
        e,
        [
            (1, Event::Marker(BELL)),
            (1, Event::Marker(9)),
            (1, Event::Complete)
        ]
    );
    // 同刻普通重入仍属忙碌期，不影响交付。
    let mut p = with_end_marker(720);
    let (e, v) = events(
        &mut p,
        7200,
        &[start[0], op(2, 7200, Control::Trigger(CLICK))],
    );
    assert_eq!(&e[2..], [(1, Event::Marker(9)), (1, Event::Complete)]);
    assert_eq!(v, [Verdict::Accepted, Verdict::Busy]);
    // 同刻取消：旧末端标记和完成都不交付。
    let mut p = with_end_marker(720);
    let (e, _) = events(&mut p, 7200, &[start[0], op(2, 7200, Control::Cancel)]);
    assert_eq!(e, [(1, Event::Marker(8)), (1, Event::Marker(BELL))]);
    assert_eq!(p.status().phase, Phase::Return);
    // 同刻显式替换：旧末端被抑制，新代次零点等首次正向推进。
    let mut p = with_end_marker(720);
    let (e, _) = events(
        &mut p,
        7200,
        &[start[0], op(2, 7200, Control::Replace(CLICK))],
    );
    assert_eq!(e, [(1, Event::Marker(8)), (1, Event::Marker(BELL))]);
    assert_eq!(p.status().generation, 2);
    let (e, _) = events(&mut p, 0, &[]);
    assert!(e.is_empty());
    let (e, _) = events(&mut p, 1, &[]);
    assert_eq!(e, [(2, Event::Marker(8))]);
    // 零时长淡回：同一批点击不能再次进入。
    let mut p = with_end_marker(0);
    let (e, v) = events(
        &mut p,
        7200,
        &[start[0], op(2, 7200, Control::Trigger(CLICK))],
    );
    assert_eq!(e.last(), Some(&(1, Event::Complete)));
    assert_eq!(v[1], Verdict::Busy);
    assert_eq!(p.status().phase, Phase::Idle);
    let (_, v) = events(&mut p, 0, &[op(3, 7200, Control::Trigger(CLICK))]);
    assert_eq!(v, [Verdict::Accepted]);
}

fn with_hug(enter: u32) -> Performer {
    let mut m = fox();
    let i = m.interaction.as_mut().unwrap();
    let mut hug = i.responses[0].clone();
    hug.trigger = 200;
    hug.enter = enter;
    i.responses.push(hug);
    Performer::new(Character::build(m).unwrap(), 7).unwrap()
}

#[test]
fn return_window_ignores_clicks_and_allows_explicit_replacement() {
    let mut p = with_hug(400);
    p.advance(7560, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    assert!(close(observe(&mut p).elbow, 10.));
    let out = p
        .advance(0, &[op(2, 7560, Control::Trigger(CLICK))])
        .unwrap();
    assert_eq!(out.acks[0].verdict, Verdict::Busy);
    let out = p.advance(0, &[op(3, 7560, Control::Replace(200))]).unwrap();
    assert_eq!(out.acks[0].verdict, Verdict::Accepted);
    assert!(close(observe(&mut p).elbow, 10.), "替换从当前 10° 起步");
    p.advance(200, &[]).unwrap();
    let wave_elbow = 20. * 200. / 1800.;
    assert!(close(observe(&mut p).elbow, 10. + 0.5 * (wave_elbow - 10.)));
    // 未替换时，7920 恰好再点击可以触发。
    let mut p = performer();
    let ops = [
        op(1, 0, Control::Trigger(CLICK)),
        op(2, 7920, Control::Trigger(CLICK)),
    ];
    let out = p.advance(7920, &ops).unwrap();
    assert_eq!(out.acks[1].verdict, Verdict::Accepted);
    assert_eq!(p.status().generation, 2);
    // 同刻取消优先，同一层每个时刻最多一次有效切换。
    let mut p = with_hug(400);
    let ops = [
        op(1, 0, Control::Trigger(CLICK)),
        op(2, 3000, Control::Replace(200)),
        op(3, 3000, Control::Cancel),
        op(4, 3000, Control::Restart),
    ];
    let out = p.advance(3000, &ops).unwrap();
    let v: Vec<_> = out.acks.iter().map(|a| a.verdict).collect();
    assert_eq!(
        v,
        [
            Verdict::Accepted,
            Verdict::Redundant,
            Verdict::Accepted,
            Verdict::Redundant
        ]
    );
    assert_eq!(p.status().phase, Phase::Return);
    // 淡回中替换，再连续替换，旧链不残留：最终只剩一个回应。
    let out = p
        .advance(100, &[op(5, 3100, Control::Replace(200))])
        .unwrap();
    assert_eq!(out.acks[0].verdict, Verdict::Accepted);
    for (i, at) in (3101..3110).enumerate() {
        p.advance(1, &[op(6 + i as u64, at, Control::Replace(200))])
            .unwrap();
    }
    let s = p.status();
    assert_eq!((s.phase, s.generation, s.position), (Phase::Active, 11, 0));
}

/// 手算对照：待机腕角 10°（之后变到 16°），挥手 50°、抱紧 −20°。
fn hand_model() -> Model {
    let mut m = fox();
    m.clips[0].tracks[2] = Track::Rotation {
        joint: WRIST,
        keys: vec![
            Key {
                at: 0,
                value: deg(10.),
                curve: Curve::Hold,
            },
            key(200, deg(10.)),
            Key {
                at: 400,
                value: deg(16.),
                curve: Curve::Hold,
            },
        ],
    };
    let mut wave = Clip::new(30, 1000, false);
    wave.tracks = vec![Track::Rotation {
        joint: WRIST,
        keys: vec![key(0, deg(50.))],
    }];
    let mut hug = Clip::new(40, 1000, false);
    hug.tracks = vec![
        Track::Rotation {
            joint: WRIST,
            keys: vec![key(0, deg(-20.))],
        },
        Track::Attachment {
            slot: HAND,
            keys: vec![Step {
                at: 0,
                value: Some(OPEN),
            }],
        },
    ];
    m.clips.extend([wave, hug]);
    let writes = vec![Property::Rotation(WRIST), Property::Attachment(HAND)];
    m.interaction.as_mut().unwrap().responses = vec![
        Response {
            trigger: 1,
            clip: 30,
            enter: 400,
            exit: 400,
            writes: writes.clone(),
        },
        Response {
            trigger: 2,
            clip: 40,
            enter: 200,
            exit: 400,
            writes,
        },
    ];
    m
}

#[test]
fn hand_calculated_blend_values() {
    let mut p = Performer::new(Character::build(hand_model()).unwrap(), 7).unwrap();
    p.advance(100, &[op(1, 0, Control::Trigger(1))]).unwrap();
    assert!(close(observe(&mut p).wrist, 20.));
    p.advance(100, &[op(2, 100, Control::Replace(2))]).unwrap();
    let row = observe(&mut p);
    assert!(close(row.wrist, 0.), "{}", row.wrist);
    assert_eq!(row.hand, OPEN, "权重 0.5 时离散值取目标");
    assert_eq!(row.eyes, EYES_OPEN);
    p.advance(200, &[op(3, 200, Control::Cancel)]).unwrap();
    let row = observe(&mut p);
    assert!(close(row.wrist, 8.), "{}", row.wrist);
    assert_eq!(p.status().phase, Phase::Return);
    p.advance(199, &[]).unwrap();
    assert_eq!(p.status().phase, Phase::Return);
    p.advance(1, &[]).unwrap();
    assert_eq!(p.status().phase, Phase::Idle);
    assert!(close(observe(&mut p).wrist, 16.));
}

#[test]
fn first_key_during_entry_starts_from_the_value_shown_then() {
    // 进入 400，手型首键 1800 改为腕角首键 200：时刻 300 权重 0.5。
    let build = || {
        let mut m = hand_model();
        m.clips[2].tracks[0] = Track::Rotation {
            joint: WRIST,
            keys: vec![key(200, deg(50.))],
        };
        Performer::new(Character::build(m).unwrap(), 7).unwrap()
    };
    let mut p = build();
    p.advance(300, &[op(1, 0, Control::Trigger(1))]).unwrap();
    let one = observe(&mut p).wrist;
    assert!(close(one, 10. + 0.5 * 40.), "{one}");
    let mut q = build();
    q.advance(0, &[op(1, 0, Control::Trigger(1))]).unwrap();
    for _ in 0..300 {
        q.advance(1, &[]).unwrap();
    }
    assert!(close(observe(&mut q).wrist, one));
    // 进入已结束才出现的首键立即接管。
    let mut m = hand_model();
    m.clips[2].tracks[0] = Track::Rotation {
        joint: WRIST,
        keys: vec![key(600, deg(50.))],
    };
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    p.advance(599, &[op(1, 0, Control::Trigger(1))]).unwrap();
    assert!(close(observe(&mut p).wrist, 16.));
    p.advance(1, &[]).unwrap();
    assert!(close(observe(&mut p).wrist, 50.));
}

fn spin(from: f32, keys: Vec<Key<f32>>, placement: Affine2) -> Vec<f32> {
    let mut m = hand_model();
    m.clips[0].tracks[2] = Track::Rotation {
        joint: WRIST,
        keys: vec![key(0, deg(from))],
    };
    m.clips[2].tracks = vec![Track::Rotation { joint: WRIST, keys }];
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    p.advance(0, &[op(1, 0, Control::Trigger(1))]).unwrap();
    (0..=5)
        .map(|_| {
            let local = p
                .evaluate(placement)
                .unwrap()
                .local(WRIST)
                .unwrap()
                .rotation;
            p.advance(200, &[]).unwrap();
            local.to_degrees()
        })
        .collect()
}

#[test]
fn rotation_turns_are_fixed_at_transition_start() {
    let mirror = Affine2::from_scale(Vec2::new(-1., 1.));
    let a = spin(350., vec![key(0, deg(370.))], Affine2::IDENTITY);
    assert!(close(a[1], 360.) && close(a[2], 370.), "{a:?}");
    let b = spin(350., vec![key(0, deg(10.))], mirror);
    assert!(
        close(b[1], 360.) && close(b[2], 10.),
        "过渡中走最短等价角，结束后用作者角度 {b:?}"
    );
    // 半圈取负方向。
    let c = spin(0., vec![key(0, deg(180.))], Affine2::IDENTITY);
    assert!(close(c[1], -90.), "{c:?}");
    // 多圈：起点对齐等价角，片段内部仍保留作者的圈数。
    let d = spin(
        10.,
        vec![key(0, deg(730.)), key(1000, deg(-350.))],
        Affine2::IDENTITY,
    );
    // 200 时目标 514°，起点补偿 −720°：10 + 0.5 × (514 − 720 − 10)。
    assert!(close(d[1], -98.), "{d:?}");
    assert!(
        close(d[2], 298.) && close(d[5], -350.),
        "进入结束后按作者角度 {d:?}"
    );
}

#[test]
fn negative_scale_switches_at_half_and_shear_stays_finite() {
    let mut m = hand_model();
    m.joints[0].rest.scale = Vec2::new(2., 1.);
    m.joints[1].rest.rotation = 0.6;
    m.joints[2].rest.scale = Vec2::new(-1., 1.);
    m.clips[2].tracks = vec![Track::Scale {
        joint: WRIST,
        keys: vec![key(0, Vec2::new(1., 3.))],
    }];
    m.interaction.as_mut().unwrap().responses[0].writes = vec![Property::Scale(WRIST)];
    m.interaction.as_mut().unwrap().responses[1]
        .writes
        .push(Property::Scale(WRIST));
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    p.advance(199, &[op(1, 0, Control::Trigger(1))]).unwrap();
    let s = p
        .evaluate(Affine2::IDENTITY)
        .unwrap()
        .local(WRIST)
        .unwrap()
        .scale;
    assert_eq!(s.x, -1.);
    assert!(close(s.y, 1. + 2. * 199. / 400.));
    p.advance(1, &[]).unwrap();
    let pose = p.evaluate(Affine2::from_scale(Vec2::new(-1., 1.))).unwrap();
    assert_eq!(pose.local(WRIST).unwrap().scale.x, 1.);
    let hand = pose.parts().iter().find(|x| x.slot == HAND).unwrap();
    assert!(hand.u.perp_dot(hand.v) < 0., "放置镜像只翻转一次");
    assert!(hand.origin.is_finite());
}

#[test]
fn layers_pass_through_and_overrides_do_not_leak_into_transitions() {
    let mut m = hand_model();
    // 待机在 100 改为张手；回应的手型首键在 1800，之后显式清空。
    m.clips[0].tracks[3] = Track::Attachment {
        slot: HAND,
        keys: vec![
            Step {
                at: 0,
                value: Some(FIST),
            },
            Step {
                at: 100,
                value: Some(OPEN),
            },
        ],
    };
    m.clips[2].tracks = vec![Track::Attachment {
        slot: HAND,
        keys: vec![
            Step {
                at: 1800,
                value: Some(FIST),
            },
            Step {
                at: 2000,
                value: None,
            },
        ],
    }];
    m.clips[2].duration = 3000;
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    p.advance(1500, &[op(1, 0, Control::Trigger(1))]).unwrap();
    assert_eq!(observe(&mut p).hand, OPEN, "首键前透出待机");
    p.advance(300, &[]).unwrap();
    assert_eq!(observe(&mut p).hand, FIST);
    p.advance(200, &[]).unwrap();
    assert_eq!(observe(&mut p).hand, 0, "显式空槽清空");
    // 换装覆盖不进入过渡起点，解除后显示当前合成值。
    let mut p = Performer::new(Character::build(hand_model()).unwrap(), 7).unwrap();
    p.set_attachment(HAND, Some(OPEN)).unwrap();
    assert_eq!(observe(&mut p).hand, OPEN);
    p.advance(0, &[op(1, 0, Control::Trigger(1))]).unwrap();
    p.set_attachment(HAND, None).unwrap();
    p.advance(150, &[]).unwrap();
    assert_eq!(observe(&mut p).hand, FIST);
    // 隐藏插槽不因覆盖而显示，顺序始终是完整排列。
    let mut m = fox();
    m.clips[0].tracks.push(Track::Visibility {
        slot: EYES,
        keys: vec![
            Step { at: 0, value: true },
            Step {
                at: 100,
                value: false,
            },
        ],
    });
    m.clips[1].tracks.push(Track::Order {
        keys: vec![Step {
            at: 900,
            value: vec![2, 3, 1, 4],
        }],
    });
    m.interaction.as_mut().unwrap().responses[0]
        .writes
        .push(Property::Order);
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    p.set_attachment(EYES, Some(EYES_CLOSED)).unwrap();
    p.advance(899, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    let slots = |p: &mut Performer| -> Vec<u32> {
        p.evaluate(Affine2::IDENTITY)
            .unwrap()
            .parts()
            .iter()
            .map(|x| x.slot)
            .collect()
    };
    assert_eq!(slots(&mut p), [1, 2, 3]);
    p.advance(1, &[]).unwrap();
    assert_eq!(slots(&mut p), [2, 3, 1]);
}

#[test]
fn two_layers_keep_same_named_markers_and_budget_is_atomic() {
    let mut m = fox();
    m.clips[0].markers.push(Marker { at: 1800, id: BELL });
    let build = |m: &Model| Performer::new(Character::build(m.clone()).unwrap(), 7).unwrap();
    let mut p = build(&m);
    let out = p
        .advance(1800, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    let layers: Vec<_> = out.cues.iter().map(|c| (c.layer, c.event)).collect();
    assert_eq!(
        layers,
        [
            (Layer::Idle, Event::Marker(BELL)),
            (Layer::Response, Event::Marker(BELL))
        ]
    );
    // 预算：每单位一个待机标记，回应在 4094 完成。合计 4096 成功，4097 失败且不提交。
    let mut m = fox();
    m.clips[0].duration = 1;
    m.clips[0].tracks.clear();
    m.clips[0].markers = vec![Marker { at: 0, id: 5 }];
    m.clips[1].duration = 4094;
    m.clips[1].tracks.clear();
    m.clips[1].markers.clear();
    let mut p = build(&m);
    let before = p.status();
    let pose = p.evaluate(Affine2::IDENTITY).unwrap().clone();
    assert_eq!(
        p.advance(4095, &[op(1, 0, Control::Trigger(CLICK))])
            .unwrap_err(),
        Error::TooManyNotices
    );
    assert_eq!(p.status(), before);
    assert_eq!(p.evaluate(Affine2::IDENTITY).unwrap(), &pose);
    // 失败未消费序号，可以带同一操作拆分重试。
    let mut split = vec![];
    for (dt, ops) in [
        (2000, vec![op(1, 0, Control::Trigger(CLICK))]),
        (2095, vec![]),
    ] {
        split.extend(p.advance(dt, &ops).unwrap().cues.iter().map(logical));
    }
    let mut q = build(&m);
    let full: Vec<_> = q
        .advance(4094, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap()
        .cues
        .iter()
        .map(logical)
        .collect();
    assert_eq!(full.len(), MAX_NOTICES);
    assert_eq!(full.last().unwrap().6, Event::Complete);
    let rest: Vec<_> = q
        .advance(1, &[])
        .unwrap()
        .cues
        .iter()
        .map(logical)
        .collect();
    assert_eq!([full, rest].concat(), split);
    // 不可拆分的同刻集合在加载时报内容错误。
    let mut m = fox();
    m.clips[0].markers = vec![Marker { at: 5, id: 1 }; MAX_NOTICES];
    let e = Character::build(m).unwrap_err();
    assert!(e.to_string().contains("同一时刻"), "{e}");
}

#[test]
fn silent_rehearsal_pause_and_isolation() {
    let c = Character::build(fox()).unwrap();
    let mut live = Performer::new(c.clone(), 7).unwrap();
    let mut review = Performer::new(c.clone(), 7).unwrap();
    review
        .rehearse(1800, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    for _ in 0..3 {
        let row = observe(&mut review);
        assert_eq!((row.eyes, row.hand), (EYES_CLOSED, OPEN));
    }
    assert_eq!(live.status().time, 0);
    assert!(live.advance(0, &[]).unwrap().cues.is_empty());
    // 暂停期间点击不排队，恢复首帧不追赶。
    let ops = [
        op(1, 100, Control::Pause),
        op(2, 200, Control::Trigger(CLICK)),
    ];
    let out = live.advance(1_000_000, &ops).unwrap();
    assert_eq!(out.acks[1].verdict, Verdict::Paused);
    assert!(out.cues.iter().all(|c| c.layer == Layer::Idle));
    assert_eq!(live.status().idle_position, 100);
    live.advance(120, &[op(3, 1_000_000, Control::Resume)])
        .unwrap();
    let s = live.status();
    assert_eq!(
        (s.idle_position, s.phase, s.paused),
        (220, Phase::Idle, false)
    );
    // 重置回到初态，待机重新从零交付。
    let mut m = fox();
    m.clips[0].markers.push(Marker { at: 0, id: 3 });
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    let out = p
        .advance(
            5000,
            &[
                op(1, 0, Control::Trigger(CLICK)),
                op(2, 5000, Control::Reset),
            ],
        )
        .unwrap();
    assert_eq!(
        out.cues.iter().filter(|c| c.layer == Layer::Idle).count(),
        2,
        "{:?}",
        out.cues
    );
    let out = p.advance(1, &[]).unwrap();
    assert_eq!((out.cues[0].generation, out.cues[0].time), (2, 5000));
    assert_eq!(p.status().phase, Phase::Idle);
}

#[test]
fn instances_share_the_character_and_stay_independent() {
    let c = Character::build(fox()).unwrap();
    let mut a = Performer::new(c.clone(), 1).unwrap();
    let mut b = Performer::new(c.clone(), 2).unwrap();
    assert_eq!(std::sync::Arc::strong_count(&c), 3);
    let mut trigger = op(1, 0, Control::Trigger(CLICK));
    trigger.instance = 1;
    let mut pause = op(1, 0, Control::Pause);
    pause.instance = 2;
    a.advance(1800, &[trigger]).unwrap();
    b.advance(1800, &[pause]).unwrap();
    b.set_attachment(HAND, Some(OPEN)).unwrap();
    b.set_order(Some(&[3, 2, 4, 1])).unwrap();
    assert_eq!(observe(&mut a).hand, OPEN);
    assert_eq!(observe(&mut a).elbow, 20.);
    let row = observe(&mut b);
    assert_eq!((row.idle, row.elbow, row.hand), (0, 0., OPEN));
    assert_eq!(a.evaluate(Affine2::IDENTITY).unwrap().parts()[0].slot, 1);
    drop(a);
    assert_eq!(std::sync::Arc::strong_count(&c), 2);
    assert!(b.advance(10, &[]).is_ok());
    assert!(Performer::new(Character::compile(Definition::new(10, true)).unwrap(), 1).is_err());
}

#[test]
fn malformed_operations_fail_atomically() {
    let mut p = performer();
    p.advance(100, &[op(5, 0, Control::Trigger(CLICK))])
        .unwrap();
    let before = p.status();
    let pose = p.evaluate(Affine2::IDENTITY).unwrap().clone();
    let mut other = op(6, 100, Control::Cancel);
    other.instance = 9;
    for bad in [
        vec![other],
        vec![op(6, 99, Control::Cancel)],
        vec![op(6, 301, Control::Cancel)],
        vec![op(7, 120, Control::Cancel), op(6, 150, Control::Cancel)],
        vec![op(6, 150, Control::Cancel), op(7, 120, Control::Cancel)],
    ] {
        let e = p.advance(200, &bad).unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{e}");
        assert_eq!(p.status(), before);
        assert_eq!(p.evaluate(Affine2::IDENTITY).unwrap(), &pose);
    }
    assert_eq!(p.advance(u64::MAX, &[]).unwrap_err(), Error::Overflow);
    // 已消费序号与过期代次被忽略，未知触发不破坏当前状态。
    let mut stale = op(7, 100, Control::Cancel);
    stale.expect = Some(0);
    let out = p
        .advance(
            0,
            &[
                op(5, 100, Control::Cancel),
                stale,
                op(8, 100, Control::Replace(77)),
            ],
        )
        .unwrap();
    let v: Vec<_> = out.acks.iter().map(|a| a.verdict).collect();
    assert_eq!(v, [Verdict::Consumed, Verdict::Stale, Verdict::Unknown]);
    assert_eq!(p.status().phase, Phase::Active);
    let mut fresh = op(9, 100, Control::Restart);
    fresh.expect = Some(1);
    p.advance(0, &[fresh]).unwrap();
    assert_eq!((p.status().generation, p.status().position), (2, 0));
}

#[test]
fn malformed_models_report_character_clip_object_and_key() {
    fn rejects(f: fn(&mut Model), needle: &str) {
        let mut m = fox();
        f(&mut m);
        let e = Character::build(m).expect_err(needle).to_string();
        assert!(e.contains(needle), "{e} 不含 {needle}");
    }
    rejects(|m| m.clips[1].id = IDLE, "动作 10 重复");
    rejects(|m| m.joints[2].parent = Some(3), "成环");
    rejects(|m| m.joints[1].parent = Some(9), "缺父 9");
    rejects(|m| m.joints[0].rotation.push(key(0, 0.)), "关节 1 含轨道");
    rejects(|m| m.slots[1].joint = 9, "插槽 2 缺关节 9");
    rejects(|m| m.slots[3].attachments[1].id = 1, "附件 1 重复");
    rejects(|m| m.order = vec![1, 4, 2], "顺序长度");
    rejects(
        |m| {
            m.clips[1].tracks.push(Track::Rotation {
                joint: WRIST,
                keys: vec![key(0, 0.)],
            })
        },
        "动作 20 轨道 3（关节 3 旋转）与前面的轨道重复",
    );
    rejects(
        |m| {
            m.clips[1].tracks[0] = Track::Rotation {
                joint: 8,
                keys: vec![key(0, 0.)],
            }
        },
        "引用不存在的关节 8",
    );
    rejects(
        |m| {
            m.clips[1].tracks[2] = Track::Attachment {
                slot: HAND,
                keys: vec![Step {
                    at: 1,
                    value: Some(5),
                }],
            }
        },
        "附件 5 属于插槽 4，不能装在插槽 3",
    );
    rejects(
        |m| {
            m.clips[1].tracks[2] = Track::Attachment {
                slot: HAND,
                keys: vec![Step {
                    at: 1,
                    value: Some(50),
                }],
            }
        },
        "未知附件 50",
    );
    rejects(
        |m| {
            if let Track::Rotation { keys, .. } = &mut m.clips[1].tracks[0] {
                keys[2].at = 1800;
            }
        },
        "第 2 键（时刻 1800）未严格递增",
    );
    rejects(
        |m| {
            if let Track::Rotation { keys, .. } = &mut m.clips[1].tracks[0] {
                keys[1].value = f32::NAN;
            }
        },
        "第 1 键（时刻 1800）数值 NaN 非有限",
    );
    rejects(
        |m| {
            m.clips[1].tracks.push(Track::Order {
                keys: vec![Step {
                    at: 0,
                    value: vec![1, 2],
                }],
            })
        },
        "顺序长度",
    );
    rejects(
        |m| {
            m.clips[1].tracks.push(Track::Opacity {
                slot: 1,
                keys: vec![],
            })
        },
        "没有关键帧",
    );
    rejects(
        |m| m.clips[0].markers.push(Marker { at: 4800, id: 1 }),
        "循环片段须早于时长",
    );
    rejects(
        |m| m.interaction.as_mut().unwrap().idle = 99,
        "缺少默认待机动作 99",
    );
    rejects(
        |m| m.interaction.as_mut().unwrap().idle = WAVE,
        "待机动作 20 必须循环",
    );
    rejects(
        |m| m.interaction.as_mut().unwrap().responses[0].clip = IDLE,
        "必须单次播放",
    );
    rejects(
        |m| m.interaction.as_mut().unwrap().responses[0].enter = 7201,
        "进入时长 7201 超过",
    );
    rejects(
        |m| {
            m.interaction.as_mut().unwrap().responses[0]
                .writes
                .pop()
                .map(drop)
                .unwrap()
        },
        "写入未声明的属性：插槽 3 附件",
    );
    rejects(
        |m| {
            let r = m.interaction.as_mut().unwrap();
            r.responses.push(r.responses[0].clone());
        },
        "触发 100 重复",
    );
    rejects(
        |m| {
            m.interaction.as_mut().unwrap().responses[0]
                .writes
                .push(Property::Opacity(9))
        },
        "不存在的插槽 9 不透明度",
    );
    rejects(|m| m.clips.clear(), "至少需要一个动作片段");
}

/// 复核用例：待机的躯干在 1,680 缩放为 1，到 1,800 线性升到 peak。
fn swelling(peak: f32) -> std::sync::Arc<Character> {
    let mut m = fox();
    m.clips[0].tracks.push(Track::Scale {
        joint: TORSO,
        keys: vec![
            key(0, Vec2::ONE),
            key(1680, Vec2::ONE),
            key(1800, Vec2::new(peak, 1.)),
        ],
    });
    Character::build(m).unwrap()
}

fn bell_count(cues: &[Cue]) -> usize {
    cues.iter()
        .filter(|c| c.layer == Layer::Response && c.event == Event::Marker(BELL))
        .count()
}

#[test]
fn pose_overflow_commits_nothing_and_keeps_the_last_picture() {
    let mut p = Performer::new(swelling(1e38), 7).unwrap();
    let id = Affine2::IDENTITY;
    let start = p
        .advance_with_pose(0, &[op(1, 0, Control::Trigger(CLICK))], id)
        .unwrap();
    assert_eq!(start.acks[0].verdict, Verdict::Accepted);
    assert_eq!(start.pose.parts().len(), 4);
    p.advance_with_pose(1680, &[], id).unwrap();
    let (status, picture) = (p.status(), p.pose().clone());
    let hit = p.pose().hit(Vec2::new(0., -200.));
    assert!(hit.is_some());
    // 1,800 合成溢出：时钟、代次、已消费序号、回执、通知与画面都不提交。
    let retry = [op(2, 1700, Control::Trigger(CLICK))];
    for _ in 0..2 {
        let e = p.advance_with_pose(120, &retry, id).unwrap_err();
        assert!(e.to_string().contains("溢出"), "{e}");
        assert_eq!(p.status(), status);
        assert_eq!(p.pose(), &picture);
        assert_eq!(p.pose().hit(Vec2::new(0., -200.)), hit);
    }
    // 同一输入换一个让结果有限的放置即可成功，铃声与回执恰好交付一次。
    let tiny = Affine2::from_scale(Vec2::splat(1e-30));
    let out = p.advance_with_pose(120, &retry, tiny).unwrap();
    assert_eq!(bell_count(out.cues), 1);
    assert_eq!(out.acks.len(), 1);
    assert_eq!(out.acks[0].seq, 2);
    assert_eq!(p.status().time, 1800);
    let again = p.advance_with_pose(0, &retry, tiny).unwrap();
    assert!(again.acks.iter().all(|a| a.verdict != Verdict::Accepted));
    assert_eq!(bell_count(again.cues), 0, "序号 2 已消费，不会重复交付");
}

#[test]
fn same_character_overflows_only_under_some_placements() {
    let c = swelling(1e34);
    let mut near = Performer::new(c.clone(), 7).unwrap();
    let mut far = Performer::new(c, 7).unwrap();
    let id = Affine2::IDENTITY;
    let big = Affine2::from_scale(Vec2::splat(1e5));
    let click = [op(1, 0, Control::Trigger(CLICK))];
    near.advance_with_pose(1680, &click, id).unwrap();
    far.advance_with_pose(1680, &click, big).unwrap();
    let out = near.advance_with_pose(120, &[], id).unwrap();
    assert_eq!(bell_count(out.cues), 1);
    let before = (far.status(), far.pose().clone());
    assert!(far.advance_with_pose(120, &[], big).is_err());
    assert_eq!((far.status(), far.pose().clone()), before);
    // 放置恢复正常后补上同一段时间，铃声只交付一次。
    let out = far.advance_with_pose(120, &[], id).unwrap();
    assert_eq!(bell_count(out.cues), 1);
    assert_eq!(near.pose(), far.pose());
    assert_eq!(
        bell_count(far.advance_with_pose(1, &[], id).unwrap().cues),
        0
    );
}

#[test]
fn pure_paths_and_silent_preview_respect_the_pose_boundary() {
    let id = Affine2::IDENTITY;
    // 纯推进不求姿态，逻辑照常；求值失败时保留上次画面。
    let mut p = Performer::new(swelling(1e38), 7).unwrap();
    p.advance(1680, &[op(1, 0, Control::Trigger(CLICK))])
        .unwrap();
    let picture = p.evaluate(id).unwrap().clone();
    assert_eq!(bell_count(p.advance(120, &[]).unwrap().cues), 1);
    assert!(p.evaluate(id).is_err());
    assert_eq!(p.pose(), &picture);
    assert_eq!(p.status().time, 1800);
    // 静默预览：失败不提交，成功不交付通知。
    let mut q = Performer::new(swelling(1e38), 7).unwrap();
    q.rehearse_with_pose(1680, &[op(1, 0, Control::Trigger(CLICK))], id)
        .unwrap();
    assert_eq!(q.pose(), &picture);
    let before = q.status();
    assert!(q.rehearse_with_pose(120, &[], id).is_err());
    assert_eq!((q.status(), q.pose()), (before, &picture));
    let tiny = Affine2::from_scale(Vec2::splat(1e-30));
    q.rehearse_with_pose(120, &[], tiny).unwrap();
    assert_eq!(q.status().time, 1800);
    assert!(q.advance(1, &[]).unwrap().cues.is_empty());
    // 与无溢出的同一份角色相比，带姿态与纯推进得到相同的状态与通知。
    let c = Character::build(fox()).unwrap();
    let (mut a, mut b) = (
        Performer::new(c.clone(), 7).unwrap(),
        Performer::new(c, 7).unwrap(),
    );
    for (i, dt) in [0u64, 1800, 1, 3599, 1800, 2400].into_iter().enumerate() {
        let ops = [op(i as u64 + 1, a.status().time, Control::Trigger(CLICK))];
        let x: Vec<Cue> = a.advance(dt, &ops).unwrap().cues.to_vec();
        let y = b.advance_with_pose(dt, &ops, id).unwrap();
        assert_eq!(x, y.cues);
        let pose = y.pose.clone();
        assert_eq!(a.evaluate(id).unwrap(), &pose);
        assert_eq!(a.status(), b.status());
    }
}

/// 待机跨越 2^62 个周期，每周期四条通知。先用宽整数核算，再决定是否可交付。
#[test]
fn oversized_marker_range_is_rejected_before_narrowing() {
    let mut m = fox();
    m.clips[0].duration = 1;
    m.clips[0].tracks.clear();
    m.clips[0].markers = vec![Marker { at: 0, id: BELL }; 4];
    let mut p = Performer::new(Character::build(m).unwrap(), 7).unwrap();
    let before = p.status();
    assert_eq!(
        p.advance(1_u64 << 62, &[]).unwrap_err(),
        Error::TooManyNotices
    );
    assert_eq!(p.status(), before);
    assert_eq!(p.advance(1, &[]).unwrap().cues.len(), 8);
}
