//! ADR-035：离线验证旧入口语义和逐位可重复性。verify_g2.py 用同一探针对照固定 G2。
use std::f32::consts::FRAC_PI_2;
use std::fmt::Write;
use trellia_animation::*;

fn key<T>(at: u32, value: T, curve: Curve) -> Key<T> {
    Key { at, value, curve }
}
fn base(looping: bool) -> Definition {
    let mut elbow = Joint::new(20, None);
    elbow.rest.translation = Vec2::new(100., 60.);
    elbow.rest.scale = Vec2::new(1.5, 0.75);
    elbow.rotation = vec![
        key(0, 0., Curve::Smooth),
        key(1800, FRAC_PI_2, Curve::Linear),
        key(7200, 0.3, Curve::Hold),
    ];
    let mut wrist = Joint::new(10, Some(20));
    wrist.rest.translation = Vec2::X * 40.;
    wrist.rotation = [0f32, 30., 0., -30., 0.]
        .into_iter()
        .enumerate()
        .map(|(i, x)| key(i as u32 * 1800, x.to_radians(), Curve::Linear))
        .collect();
    wrist.translation = vec![
        key(600, Vec2::new(40., 0.), Curve::Hold),
        key(3000, Vec2::new(44., 3.), Curve::Smooth),
        key(6000, Vec2::new(38., -2.), Curve::Linear),
    ];
    wrist.scale = vec![
        key(0, Vec2::ONE, Curve::Linear),
        key(7200, Vec2::new(-1., 1.2), Curve::Linear),
    ];
    let mut tip = Joint::new(30, Some(10));
    tip.rest.translation = Vec2::new(12., -4.);
    tip.rest.rotation = -0.4;
    let mut open = Attachment::new(7, Vec2::new(24., 16.), Vec2::new(4., 6.));
    open.crop = Vec2::new(2., 3.);
    open.size = Vec2::new(18., 10.);
    open.mount.rotation = 0.25;
    open.mount.scale = Vec2::new(0.5, 0.5);
    let mut hand = Slot::new(
        44,
        10,
        Attachment::new(8, Vec2::splat(14.), Vec2::new(7., 5.)),
    );
    hand.attachments.push(open);
    hand.changes = vec![
        Step {
            at: 1800,
            value: Some(7),
        },
        Step {
            at: 3600,
            value: None,
        },
        Step {
            at: 5400,
            value: Some(8),
        },
    ];
    hand.fade = vec![
        key(0, 1., Curve::Linear),
        key(3600, 0.25, Curve::Smooth),
        key(7200, 1., Curve::Linear),
    ];
    let mut arm = Slot::new(
        55,
        20,
        Attachment::new(9, Vec2::new(40., 12.), Vec2::new(0., 6.)),
    );
    arm.visibility = vec![
        Step {
            at: 2400,
            value: false,
        },
        Step {
            at: 4800,
            value: true,
        },
    ];
    arm.opacity = 0.5;
    let mut nail = Slot::new(
        66,
        30,
        Attachment::new(11, Vec2::splat(4.), Vec2::splat(2.)),
    );
    nail.rest = None;
    nail.changes = vec![Step {
        at: 1200,
        value: Some(11),
    }];
    Definition {
        joints: vec![tip, wrist, elbow],
        slots: vec![hand, arm, nail],
        order: vec![55, 44, 66],
        orders: vec![
            Step {
                at: 3000,
                value: vec![44, 55, 66],
            },
            Step {
                at: 6000,
                value: vec![66, 44, 55],
            },
        ],
        markers: vec![
            Marker { at: 1800, id: 2 },
            Marker { at: 0, id: 1 },
            Marker { at: 5400, id: 3 },
            Marker { at: 1800, id: 5 },
            Marker {
                at: if looping { 7199 } else { 7200 },
                id: 4,
            },
        ],
        ..Definition::new(7200, looping)
    }
}

fn bits(log: &mut String, v: Vec2) {
    write!(log, "{:08x}{:08x}", v.x.to_bits(), v.y.to_bits()).unwrap();
}
fn pose(log: &mut String, p: &mut Player, placement: Affine2) {
    write!(log, "@{}:{} ", p.cycle(), p.position()).unwrap();
    match p.evaluate(placement) {
        Err(e) => write!(log, "E{e};").unwrap(),
        Ok(q) => {
            for id in [10, 20, 30, 99] {
                match q.joint(id) {
                    Some(m) => {
                        bits(log, m.matrix2.x_axis);
                        bits(log, m.matrix2.y_axis);
                        bits(log, m.translation);
                    }
                    None => log.push('-'),
                }
            }
            for part in q.parts() {
                write!(
                    log,
                    "|{}:{}:{:08x}",
                    part.slot,
                    part.attachment,
                    part.opacity.to_bits()
                )
                .unwrap();
                bits(log, part.origin);
                bits(log, part.u);
                bits(log, part.v);
                let centre = part.origin + (part.u + part.v) * 0.5;
                match part.pick(centre) {
                    Some(v) => bits(log, v),
                    None => log.push('x'),
                }
            }
            log.push(';');
        }
    }
}
fn notices(log: &mut String, r: Result<&[Notice], Error>) {
    match r {
        Err(e) => write!(log, "!{e:?}").unwrap(),
        Ok(ns) => {
            for n in ns {
                write!(log, "<{} {} {} {:?}>", n.step, n.cycle, n.at, n.event).unwrap();
            }
        }
    }
}

fn script(log: &mut String, d: Definition) {
    let c = Character::compile(d).unwrap();
    let mirror =
        Affine2::from_scale_angle_translation(Vec2::new(-1., 1.), 0.2, Vec2::new(160., 7.));
    let shear = Affine2::from_cols(Vec2::new(2., 0.5), Vec2::new(-0.3, 1.), Vec2::new(5., 9.));
    let mut q = Pose::default();
    for at in [
        0, 1, 599, 600, 1199, 1200, 1800, 2399, 2400, 3000, 3599, 3600, 4800, 5400, 5999, 6000,
        7199, 7200, 7201,
    ] {
        let r = c.sample(at, shear, &mut q).map(|()| &q);
        write!(log, "s{at}").unwrap();
        match r {
            Ok(q) => {
                for p in q.parts() {
                    write!(log, "|{}:{}", p.slot, p.attachment).unwrap();
                    bits(log, p.origin);
                }
                log.push(';');
            }
            Err(e) => write!(log, "E{e};").unwrap(),
        }
    }
    let mut a = Player::new(c.clone());
    let mut b = Player::new(c);
    for (i, dt) in [
        0u64, 1, 119, 120, 1560, 1, 7199, 7200, 3, 14399, 61, 0, 99999, 5,
    ]
    .into_iter()
    .enumerate()
    {
        notices(log, a.advance(dt));
        let place = [Affine2::IDENTITY, mirror, shear][i % 3];
        pose(log, &mut a, place);
    }
    for (num, den) in [(7, 3), (1, 7), (0, 1), (5, 2), (u32::MAX - 1, u32::MAX)] {
        b.set_speed(num, den).unwrap();
        for dt in [1u64, 2, 3, 1000, 7200] {
            notices(log, b.advance(dt));
            pose(log, &mut b, mirror);
        }
    }
    b.reverse = true;
    for dt in [1u64, 7, 4000, 30000] {
        notices(log, b.advance(dt));
        pose(log, &mut b, Affine2::IDENTITY);
    }
    b.reverse = false;
    b.set_speed(1, 1).unwrap();
    for at in [0, 1800, 7199, 7200, 7201] {
        write!(log, "k{:?}", b.seek(at)).unwrap();
        notices(log, b.advance(0));
        notices(log, b.advance(1));
        notices(log, b.advance(1799));
        pose(log, &mut b, Affine2::IDENTITY);
    }
    b.paused = true;
    notices(log, b.advance(5000));
    b.paused = false;
    write!(
        log,
        "{:?}{:?}",
        b.set_attachment(44, Some(7)),
        b.set_attachment(44, Some(9))
    )
    .unwrap();
    write!(
        log,
        "{:?}{:?}",
        b.set_attachment(99, None),
        b.set_order(Some(&[66, 55, 44]))
    )
    .unwrap();
    write!(
        log,
        "{:?}{:?}",
        b.set_order(Some(&[66, 55])),
        b.set_order(Some(&[66, 66, 44]))
    )
    .unwrap();
    pose(log, &mut b, mirror);
    b.set_attachment(55, None).unwrap();
    b.set_order(None).unwrap();
    b.restart();
    notices(log, b.advance(7200 * 3 + 1));
    pose(log, &mut b, Affine2::from_scale(Vec2::splat(f32::MAX)));
    pose(log, &mut b, Affine2::from_scale(Vec2::ZERO));
    notices(log, b.advance(u64::MAX));
    notices(log, b.advance(7200 * 5000));
    pose(log, &mut b, Affine2::IDENTITY);
}

fn errors(log: &mut String) {
    let cases: Vec<fn(&mut Definition)> = vec![
        |d| d.joints[1].id = 30,
        |d| d.joints[1].parent = Some(99),
        |d| d.joints[2].parent = Some(30),
        |d| d.joints[2].rest.rotation = f32::NAN,
        |d| d.joints[1].rotation[1].at = 0,
        |d| d.joints[1].translation[0].value.x = f32::INFINITY,
        |d| d.joints[1].scale[1].at = 7201,
        |d| d.slots[0].joint = 99,
        |d| d.slots[0].changes[0].value = Some(77),
        |d| d.slots[0].attachments[1].crop.x = 10.,
        |d| d.slots[0].attachments[1].id = 8,
        |d| d.slots[1].attachments[0].id = 8,
        |d| d.slots[1].id = 44,
        |d| d.slots[0].fade[1].value = 1.5,
        |d| d.slots[0].opacity = -0.1,
        |d| d.slots[0].changes[1].at = 1800,
        |d| d.slots[1].visibility[1].at = 9000,
        |d| d.slots[0].attachments[0].size.y = 0.,
        |d| d.slots[0].attachments[0].mount.scale.x = f32::NAN,
        |d| d.slots[0].rest = Some(70),
        |d| d.markers[0].at = 7201,
        |d| d.orders[0].value = vec![44, 44, 66],
        |d| d.orders[1].at = 3000,
        |d| d.orders[0].value = vec![44, 55],
        |d| d.order = vec![44, 55, 77],
        |d| d.order.clear(),
        |d| d.duration = 0,
        |d| {
            d.duration = 1800;
            d.joints.clear();
        },
    ];
    for (i, f) in cases.into_iter().enumerate() {
        for looping in [false, true] {
            let mut d = base(looping);
            f(&mut d);
            match Character::compile(d) {
                Ok(_) => write!(log, "#{i}{looping}ok;").unwrap(),
                Err(e) => write!(log, "#{i}{looping}{e:?};").unwrap(),
            }
        }
    }
    let mut d = base(true);
    d.markers[4].at = 7200;
    write!(log, "{:?}", Character::compile(d).err()).unwrap();
}

fn trace() -> String {
    let mut log = String::new();
    script(&mut log, base(true));
    script(&mut log, base(false));
    errors(&mut log);
    let mut d = Definition::new(1, true);
    d.markers.push(Marker { at: 0, id: 1 });
    let mut p = Player::new(Character::compile(d).unwrap());
    notices(&mut log, p.advance(MAX_NOTICES as u64));
    notices(
        &mut log,
        p.advance(MAX_NOTICES as u64 - 1).map(|n| &n[n.len() - 1..]),
    );
    log
}

#[test]
fn g2_outputs_are_bit_identical() {
    let log = trace();
    if let Some(path) = std::env::var_os("G2_COMPAT_DUMP") {
        std::fs::write(path, &log).unwrap();
    }
    // 同一构建重复执行必须逐位相等。跨版本逐位比较由验证器完成，无需单测读取 Git。
    assert_eq!(log.len(), 45_593);
    assert!(log == trace(), "相同构建重复执行 G2 探针的结果不一致");
    let (looped, once) = log.split_once(";s0|").unwrap();
    for run in [looped, once] {
        assert_eq!(run.matches('@').count(), 52);
        assert!(run.contains("s1800|55:9"));
        assert!(run.contains("s3600|66:11"));
        assert!(run.contains("s6000|66:11"));
        assert!(run.contains("<4 0 1800 Marker(2)><4 0 1800 Marker(5)>@0:1800 "));
        assert!(run.contains("kErr(Invalid(\"定位时刻 7201 越界\"))"));
    }
    assert!(looped.contains("<6 0 7199 Marker(4)><6 1 0 Marker(1)>"));
    assert!(!looped.contains("Complete>"));
    assert!(once.contains("<6 0 7200 Marker(4)><6 0 7200 Complete>@0:7200 "));
    assert_eq!(once.matches("Complete>").count(), 4);
    assert_eq!(once.matches("falseInvalid(").count(), 28);
    assert_eq!(once.matches("trueInvalid(").count(), 28);
    assert!(once.ends_with("!TooManyNotices<1 4095 0 Marker(1)>"));
}
