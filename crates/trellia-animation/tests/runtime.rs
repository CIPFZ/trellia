//! ADR-030，F4 空间与 F5 挥手时序的外部调用对照。
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use trellia_animation::*;

fn near(a: Vec2, b: Vec2) {
    assert!((a - b).length() < 2e-5, "{a:?} != {b:?}");
}
fn key<T>(at: u32, value: T) -> Key<T> {
    Key {
        at,
        value,
        curve: Curve::Linear,
    }
}
fn hand() -> Definition {
    let mut elbow = Joint::new(20, None);
    elbow.rest.translation = Vec2::new(100., 60.);
    elbow.rotation = vec![key(0, 0.), key(120, FRAC_PI_2)];
    let mut wrist = Joint::new(10, Some(20));
    wrist.rest.translation = Vec2::X * 40.;
    let mut open = Attachment::new(7, Vec2::new(24., 16.), Vec2::new(4., 6.));
    open.crop = Vec2::new(2., 3.);
    open.size = Vec2::new(18., 10.);
    let mut slot = Slot::new(44, 10, open);
    slot.attachments
        .push(Attachment::new(8, Vec2::splat(14.), Vec2::new(7., 5.)));
    Definition {
        joints: vec![wrist, elbow],
        slots: vec![slot],
        order: vec![44],
        ..Definition::new(7200, true)
    }
}
fn wave(looping: bool) -> Definition {
    let mut d = hand();
    d.looping = looping;
    d.joints[1].rotation.clear();
    d.joints[0].rotation = [0f32, 30., 0., -30., 0.]
        .into_iter()
        .enumerate()
        .map(|(i, x)| key(i as u32 * 1800, x.to_radians()))
        .collect();
    d.slots[0].rest = Some(8);
    d.slots[0].changes = vec![
        Step {
            at: 1800,
            value: Some(7),
        },
        Step {
            at: 5400,
            value: Some(8),
        },
    ];
    d.markers = vec![
        Marker { at: 0, id: 1 },
        Marker { at: 1800, id: 2 },
        Marker { at: 5400, id: 3 },
    ];
    d
}
const I: Affine2 = Affine2::IDENTITY;
fn player(d: Definition) -> Player {
    Player::new(Character::compile(d).unwrap())
}
fn events(p: &mut Player, dt: u64) -> Vec<Event> {
    p.advance(dt).unwrap().iter().map(|n| n.event).collect()
}
const A: Event = Event::Marker(1);
const B: Event = Event::Marker(2);
const C: Event = Event::Marker(3);

#[test]
fn wrist_crop_mirror_swap_and_pick() {
    let mut p = player(hand());
    near(
        p.evaluate(I).unwrap().joint(10).unwrap().translation,
        Vec2::new(140., 60.),
    );
    p.seek(120).unwrap();
    let pose = p.evaluate(I).unwrap();
    near(pose.joint(10).unwrap().translation, Vec2::splat(100.));
    let part = pose.parts()[0];
    near(part.origin, Vec2::new(103., 98.));
    near(part.u, Vec2::new(0., 18.));
    near(part.v, Vec2::new(-10., 0.));
    near(part.pick(Vec2::new(98., 106.)).unwrap(), Vec2::new(10., 8.));
    let mirror = Affine2::from_scale_angle_translation(Vec2::new(-1., 1.), 0., Vec2::new(160., 0.));
    let mirrored = p.evaluate(mirror).unwrap();
    near(
        mirrored.joint(10).unwrap().translation,
        Vec2::new(60., 100.),
    );
    near(
        mirrored.parts()[0].pick(Vec2::new(62., 106.)).unwrap(),
        Vec2::new(10., 8.),
    );
    assert_eq!(p.evaluate(mirror * mirror).unwrap().parts(), &[part]);
    p.set_attachment(44, Some(8)).unwrap();
    let fist = p.evaluate(I).unwrap().parts()[0];
    near(fist.pick(Vec2::splat(100.)).unwrap(), Vec2::new(7., 5.));
    p.set_attachment(44, None).unwrap();
    assert_eq!(p.evaluate(I).unwrap().parts(), &[part]);
}
#[test]
fn installation_rotates_about_anchor_and_pick_is_half_open() {
    let mut d = hand();
    d.slots[0].attachments[0].mount.rotation = FRAC_PI_2;
    let mut p = player(d);
    let part = p.evaluate(I).unwrap().parts()[0];
    near(part.pick(Vec2::new(140., 60.)).unwrap(), Vec2::new(4., 6.));
    near(part.pick(part.origin).unwrap(), Vec2::new(2., 3.));
    assert!(part.pick(Vec2::splat(f32::INFINITY)).is_none());
    let mut p = player(hand());
    let part = p.evaluate(I).unwrap().parts()[0];
    assert!(part.pick(part.origin + part.u).is_none());
    assert!(part.pick(part.origin + part.v).is_none());
    for scale in [Vec2::ZERO, Vec2::X] {
        let part = p.evaluate(Affine2::from_scale(scale)).unwrap().parts()[0];
        assert!(part.pick(part.origin).is_none());
    }
    let tiny = p
        .evaluate(Affine2::from_scale(Vec2::splat(1e-18)))
        .unwrap()
        .parts()[0];
    assert!(tiny.pick(tiny.origin).is_some());
    let mut bad = tiny;
    bad.v = bad.u + bad.v * 1e-8;
    assert!(bad.pick(bad.origin).is_none());
}
#[test]
fn parent_scale_retains_shear() {
    let mut d = hand();
    d.joints[1].rotation.clear();
    d.joints[1].rest.scale = Vec2::new(2., 1.);
    d.joints[0].rest = Transform {
        rotation: 0.6_f32.atan2(0.8),
        ..Default::default()
    };
    d.slots[0].attachments[0] = Attachment::new(7, Vec2::splat(5.), Vec2::ZERO);
    let mut p = player(d);
    let q = p.evaluate(I).unwrap().parts()[0];
    near(q.origin, Vec2::new(100., 60.));
    near(q.u, Vec2::new(8., 3.));
    near(q.v, Vec2::new(-6., 4.));
    near(q.origin + q.u + q.v, Vec2::new(102., 67.));
    assert!((q.u.dot(q.v) + 36.).abs() < 1e-5);
}
#[test]
fn pure_preview_random_access_and_shared_instances() {
    let c = Character::compile(wave(true)).unwrap();
    let mut a = Player::new(c.clone());
    let mut b = Player::new(c.clone());
    assert_eq!(Arc::strong_count(&c), 3);
    let mut buf = Pose::default();
    for (at, id, deg) in [
        (1800, 7, 30f32),
        (900, 8, 15.),
        (1800, 7, 30.),
        (5400, 8, -30.),
        (7200, 8, 0.),
    ] {
        c.sample(at, I, &mut buf).unwrap();
        assert_eq!(buf.parts()[0].attachment, id);
        near(
            buf.joint(10).unwrap().matrix2.x_axis,
            Vec2::from_angle(deg.to_radians()),
        );
    }
    assert_eq!(a.position(), 0);
    assert_eq!(events(&mut a, 1800), [A, B]);
    for _ in 0..4 {
        assert_eq!(a.evaluate(I).unwrap().parts()[0].attachment, 7);
        assert!(events(&mut a, 0).is_empty());
    }
    b.set_attachment(44, Some(8)).unwrap();
    b.seek(1800).unwrap();
    assert_eq!(b.evaluate(I).unwrap().parts()[0].attachment, 8);
    assert!(events(&mut b, 1).is_empty());
    assert_eq!(a.position(), 1800);
}
#[test]
fn wave_boundaries_reverse_and_restart() {
    let mut p = player(wave(true));
    p.seek(14 * 120).unwrap();
    let batch = p.advance(62 * 120).unwrap();
    assert_eq!(
        batch.iter().map(|n| (n.cycle, n.event)).collect::<Vec<_>>(),
        [(0, B), (0, C), (1, A), (1, B)]
    );
    assert_eq!(p.position(), 16 * 120);
    p.seek(59 * 120).unwrap();
    assert_eq!(events(&mut p, 120), [A]);
    assert_eq!(p.position(), 0);
    assert!(events(&mut p, 120).is_empty());
    assert_eq!(p.position(), 120);
    p.seek(46 * 120).unwrap();
    p.reverse = true;
    assert!(events(&mut p, 32 * 120).is_empty());
    p.reverse = false;
    assert_eq!(events(&mut p, 240), [B]);
    p.seek(0).unwrap();
    p.reverse = true;
    assert!(events(&mut p, 1).is_empty());
    assert_eq!((p.cycle(), p.position()), (-1, 7199));
    p.reverse = false;
    assert_eq!(events(&mut p, 1), [A]);
}
#[test]
fn once_end_is_ordered_and_seek_is_silent() {
    let mut d = wave(false);
    d.markers.push(Marker { at: 7200, id: 4 });
    let mut p = player(d);
    p.seek(59 * 120).unwrap();
    assert_eq!(events(&mut p, 720), [Event::Marker(4), Event::Complete]);
    assert_eq!(p.position(), 7200);
    assert!(events(&mut p, 1000).is_empty());
    p.seek(7200).unwrap();
    assert!(events(&mut p, 1).is_empty());
    p.reverse = true;
    assert!(events(&mut p, 1).is_empty());
    p.reverse = false;
    assert_eq!(events(&mut p, 1), [Event::Marker(4), Event::Complete]);
    p.restart();
    assert_eq!(events(&mut p, 1), [A]);
    p.reverse = true;
    assert!(events(&mut p, 99999).is_empty());
    assert_eq!(p.position(), 0);
}
#[test]
fn rate_change_preserves_fraction_pause_and_zero_do_not_consume_start() {
    let mut p = player(wave(true));
    p.paused = true;
    assert!(events(&mut p, 120).is_empty());
    p.paused = false;
    p.set_speed(0, 1).unwrap();
    assert!(events(&mut p, 120).is_empty());
    p.set_speed(1, 3).unwrap();
    assert!(events(&mut p, 0).is_empty());
    assert_eq!(events(&mut p, 1), [A]);
    assert_eq!(p.position(), 0);
    p.paused = true;
    assert!(events(&mut p, 120).is_empty());
    p.paused = false;
    p.set_speed(1, 2).unwrap();
    events(&mut p, 1);
    assert_eq!(p.position(), 0);
    p.set_speed(1, 6).unwrap();
    events(&mut p, 1);
    assert_eq!(p.position(), 1);
    p.set_speed(2, 3).unwrap();
    events(&mut p, 1);
    p.reverse = true;
    events(&mut p, 1);
    assert_eq!(p.position(), 1);
    p.seek(1800).unwrap();
    p.reverse = false;
    assert!(events(&mut p, 1).is_empty());
    assert_eq!(p.position(), 1800);
}
#[test]
fn frame_partition_preserves_order_rounds_and_pose() {
    type Outcome = (Vec<(i64, u32, Event)>, u32, i64, Vec<Part>);
    fn run(ds: &[u64]) -> Outcome {
        let mut p = player(wave(true));
        p.seek(14 * 120).unwrap();
        p.set_speed(7, 3).unwrap();
        let mut log = vec![];
        let mut left = 7200 * 5 + 17;
        for &dt in ds.iter().cycle() {
            let dt = dt.min(left);
            left -= dt;
            for n in p.advance(dt).unwrap() {
                log.push((n.cycle, n.at, n.event));
            }
            if left == 0 {
                break;
            }
        }
        (
            log,
            p.position(),
            p.cycle(),
            p.evaluate(I).unwrap().parts().to_vec(),
        )
    }
    for ds in [&[240][..], &[120], &[50], &[0, 1, 3, 220, 600, 7199]] {
        assert_eq!(run(ds), run(&[99999]));
    }
}
#[test]
fn curves_order_visibility_and_overrides() {
    let mut d = wave(true);
    d.joints[0].rotation = vec![key(0, 350f32.to_radians()), key(100, 370f32.to_radians())];
    d.joints[0].translation = vec![
        Key {
            at: 0,
            value: Vec2::ZERO,
            curve: Curve::Smooth,
        },
        key(100, Vec2::splat(64.)),
    ];
    d.joints[0].scale = vec![
        Key {
            at: 0,
            value: Vec2::ONE,
            curve: Curve::Hold,
        },
        key(100, Vec2::splat(2.)),
    ];
    d.slots[0].fade = vec![key(0, 1.), key(100, 0.)];
    d.slots
        .push(Slot::new(55, 20, Attachment::new(9, Vec2::ONE, Vec2::ZERO)));
    d.slots[1].visibility = vec![Step {
        at: 60,
        value: false,
    }];
    d.order.push(55);
    d.orders.push(Step {
        at: 50,
        value: vec![55, 44],
    });
    let mut p = player(d.clone());
    p.seek(25).unwrap();
    let q = p.evaluate(I).unwrap();
    near(q.joint(10).unwrap().translation, Vec2::new(110., 70.));
    assert_eq!(q.parts()[0].slot, 44);
    assert!((q.parts()[0].opacity - 0.75).abs() < 1e-6);
    p.seek(50).unwrap();
    let q = p.evaluate(I).unwrap();
    assert_eq!(q.parts()[0].slot, 55);
    near(q.joint(10).unwrap().matrix2.x_axis, Vec2::X);
    p.set_order(Some(&[44, 55])).unwrap();
    assert_eq!(p.evaluate(I).unwrap().parts()[0].slot, 44);
    p.set_order(None).unwrap();
    p.seek(60).unwrap();
    assert_eq!(p.evaluate(I).unwrap().parts().len(), 1);
    p.seek(100).unwrap();
    near(
        p.evaluate(I).unwrap().joint(10).unwrap().matrix2.x_axis,
        Vec2::from_angle(10f32.to_radians()) * 2.,
    );
    d.joints[0].rotation[1].value = 10f32.to_radians();
    let mut p = player(d);
    p.seek(50).unwrap();
    near(
        p.evaluate(I).unwrap().joint(10).unwrap().matrix2.x_axis,
        -Vec2::X,
    );
}

#[test]
fn malformed_bindings_and_keys_are_local_errors() {
    fn rejects(f: fn(&mut Definition), s: &str) {
        let mut d = wave(true);
        f(&mut d);
        let Err(e) = Character::compile(d) else {
            panic!("accepted {s}")
        };
        assert!(e.to_string().contains(s), "{e}");
    }
    rejects(|d| d.joints[1].id = 10, "10");
    rejects(|d| d.joints[1].parent = Some(99), "99");
    rejects(|d| d.joints[1].parent = Some(10), "10");
    rejects(|d| d.joints[1].rest.rotation = f32::NAN, "20");
    rejects(|d| d.slots[0].joint = 99, "99");
    rejects(|d| d.slots[0].changes[0].value = Some(77), "77");
    rejects(|d| d.slots[0].attachments[0].crop.x = 10., "7");
    rejects(|d| d.slots[0].attachments[1].id = 7, "7");
    rejects(|d| d.slots[0].fade = vec![key(8, 1.1)], "44");
    rejects(|d| d.slots[0].changes[1].at = 1800, "44");
    rejects(|d| d.joints[0].rotation[2].at = 1800, "10");
    rejects(|d| d.joints[0].rotation[4].at = 7201, "10");
    rejects(|d| d.markers[2].at = 7200, "7200");
    rejects(
        |d| {
            d.orders.push(Step {
                at: 5,
                value: vec![44, 44],
            })
        },
        "5",
    );
    rejects(|d| d.order.clear(), "顺序");
    rejects(|d| d.duration = 0, "时长");
}
#[test]
fn bounded_advance_is_atomic_and_duplicates_are_kept() {
    let mut d = wave(true);
    d.markers.push(Marker { at: 1800, id: 2 });
    d.markers.push(Marker { at: 1800, id: 4 });
    let mut p = player(d);
    assert!(p.advance(u64::MAX).is_err());
    assert!(p.advance(7200 * 4097).is_err());
    assert!(p.seek(7201).is_err());
    assert!(p.set_speed(1, 0).is_err());
    assert!(p.set_attachment(44, Some(99)).is_err());
    assert!(p.set_order(Some(&[77])).is_err());
    assert_eq!((p.cycle(), p.position()), (0, 0));
    assert_eq!(events(&mut p, 1800), [A, B, B, Event::Marker(4)]);
    let mut p = player(Definition::new(1, true));
    assert!(p.advance(u64::MAX).is_err());
    assert_eq!(p.cycle(), 0);
    assert!(p.advance(1_000_000_000).unwrap().is_empty());
    assert_eq!(p.cycle(), 1_000_000_000);
}

#[test]
fn exact_notice_limit_and_fraction_overflow_can_retry() {
    let mut d = Definition::new(1, true);
    d.markers.push(Marker { at: 0, id: 1 });
    let mut p = player(d);
    assert_eq!(p.advance(MAX_NOTICES as u64), Err(Error::TooManyNotices));
    let batch = p.advance(MAX_NOTICES as u64 - 1).unwrap();
    assert_eq!(batch.len(), MAX_NOTICES);
    assert_eq!(batch[0].step, 1);
    assert_eq!(batch[MAX_NOTICES - 1].cycle, MAX_NOTICES as i64 - 1);
    assert_eq!(events(&mut p, 1), [A]);

    let mut p = player(wave(true));
    for den in [u32::MAX, u32::MAX - 1] {
        p.set_speed(1, den).unwrap();
        p.advance(1).unwrap();
    }
    p.set_speed(1, 7).unwrap();
    assert_eq!(p.advance(1), Err(Error::Overflow));
    p.set_speed(u32::MAX - 1, u32::MAX).unwrap();
    p.advance(1).unwrap();
    assert_eq!(p.position(), 1);
}
#[test]
fn split_wave_and_same_boundary_operations() {
    let mut p = player(wave(true));
    p.seek(14 * 120).unwrap();
    let log: Vec<_> = (0..62).flat_map(|_| events(&mut p, 120)).collect();
    assert_eq!(log, [B, C, A, B]);
    assert_eq!(p.position(), 16 * 120);
    p.seek(15 * 120).unwrap();
    assert!(events(&mut p, 1).is_empty());
    assert_eq!(p.evaluate(I).unwrap().parts()[0].attachment, 7);
    p.set_attachment(44, Some(8)).unwrap();
    assert!(p.set_attachment(44, Some(9)).is_err());
    assert_eq!(p.evaluate(I).unwrap().parts()[0].attachment, 8);
    assert!(
        p.evaluate(Affine2::from_scale(Vec2::splat(f32::MAX)))
            .is_err()
    );
    assert_eq!(p.evaluate(I).unwrap().parts()[0].attachment, 8);
}
