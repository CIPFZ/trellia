//! ADR-035，G3.1：一份结构绑定多个片段，旧定义经新编译路径保持 G2 语义。
use trellia_animation::*;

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

#[test]
fn g2_clip_through_old_and_new_compilation_is_identical() {
    // 同一片段分别经旧 Definition 与新 Model 编译，单片段播放器逐位一致。
    let mut d = Definition::new(7200, true);
    let mut elbow = Joint::new(2, None);
    elbow.rest.translation = Vec2::new(100., 60.);
    let mut wrist = Joint::new(3, Some(2));
    wrist.rest.translation = Vec2::X * 40.;
    wrist.rotation = vec![key(0, 0.), key(1800, deg(30.)), key(3600, 0.)];
    let mut hand = Slot::new(
        3,
        3,
        Attachment::new(4, Vec2::splat(14.), Vec2::new(7., 5.)),
    );
    hand.attachments
        .push(Attachment::new(3, Vec2::splat(20.), Vec2::splat(4.)));
    hand.changes = vec![
        Step {
            at: 1800,
            value: Some(3),
        },
        Step {
            at: 5400,
            value: None,
        },
    ];
    hand.fade = vec![key(0, 1.), key(7200, 0.5)];
    d.joints = vec![elbow.clone(), wrist.clone()];
    d.slots = vec![hand.clone()];
    d.order = vec![3];
    d.markers = vec![Marker { at: 0, id: 1 }, Marker { at: 1800, id: 2 }];
    let mut clip = Clip::new(5, 7200, true);
    clip.tracks = vec![
        Track::Rotation {
            joint: 3,
            keys: wrist.rotation.clone(),
        },
        Track::Attachment {
            slot: 3,
            keys: hand.changes.clone(),
        },
        Track::Opacity {
            slot: 3,
            keys: hand.fade.clone(),
        },
    ];
    clip.markers = d.markers.clone();
    wrist.rotation.clear();
    hand.changes.clear();
    hand.fade.clear();
    let model = Model {
        id: 1,
        joints: vec![elbow, wrist],
        slots: vec![hand],
        order: vec![3],
        clips: vec![Clip::new(9, 100, false), clip],
        interaction: None,
    };
    let old = Character::compile(d).unwrap();
    let new = Character::build(model).unwrap();
    assert_eq!(new.default_clip(), 9);
    assert!(Player::with_clip(new.clone(), 77).is_err());
    let mut a = Player::new(old);
    let mut b = Player::with_clip(new.clone(), 5).unwrap();
    let mirror = Affine2::from_scale_angle_translation(Vec2::new(-1., 1.), 0.3, Vec2::splat(9.));
    for (i, dt) in [0u64, 1, 1799, 3000, 7200 * 3, 5].into_iter().enumerate() {
        assert_eq!(a.advance(dt).unwrap(), b.advance(dt).unwrap());
        if i == 3 {
            a.reverse = true;
            b.reverse = true;
            a.seek(100).unwrap();
            b.seek(100).unwrap();
        }
        assert_eq!(a.evaluate(mirror).unwrap(), b.evaluate(mirror).unwrap());
    }
    let mut pose = Pose::default();
    new.sample_clip(5, 1800, mirror, &mut pose).unwrap();
    b.seek(1800).unwrap();
    assert_eq!(&pose, b.evaluate(mirror).unwrap());
    assert!(new.sample_clip(5, 7201, mirror, &mut pose).is_err());
}

/// 改坏模型的一处，以及错误消息中应出现的定位片段。
type Case = (fn(&mut Model), &'static str);

#[test]
fn shared_structure_lists_clips_and_rejects_bad_bindings() {
    let model = || {
        let mut hand = Slot::new(3, 2, Attachment::new(4, Vec2::splat(8.), Vec2::ZERO));
        hand.attachments
            .push(Attachment::new(5, Vec2::splat(8.), Vec2::ZERO));
        let mut wave = Clip::new(20, 100, false);
        wave.tracks = vec![
            Track::Rotation {
                joint: 2,
                keys: vec![key(0, 0.), key(100, 1.)],
            },
            Track::Attachment {
                slot: 3,
                keys: vec![Step {
                    at: 50,
                    value: Some(5),
                }],
            },
        ];
        Model {
            id: 4,
            joints: vec![Joint::new(1, None), Joint::new(2, Some(1))],
            slots: vec![
                Slot::new(1, 1, Attachment::new(1, Vec2::splat(8.), Vec2::ZERO)),
                hand,
            ],
            order: vec![1, 3],
            clips: vec![Clip::new(10, 40, true), wave],
            interaction: None,
        }
    };
    let c = Character::build(model()).unwrap();
    assert_eq!((c.id(), c.default_clip()), (4, 10));
    assert_eq!(
        c.clips()
            .map(|i| (i.id, i.duration, i.looping))
            .collect::<Vec<_>>(),
        [(10, 40, true), (20, 100, false)]
    );
    assert_eq!(c.triggers().count(), 0);
    let mut pose = Pose::default();
    c.sample_clip(20, 50, Affine2::IDENTITY, &mut pose).unwrap();
    assert_eq!(pose.parts()[1].attachment, 5);
    assert!((pose.local(2).unwrap().rotation - 0.5).abs() < 1e-6);
    c.sample(0, Affine2::IDENTITY, &mut pose).unwrap();
    assert_eq!(pose.parts()[1].attachment, 4);
    assert_eq!(pose.hit(Vec2::splat(4.)).map(|h| h.0), Some(1));
    let cases: [Case; 10] = [
        (|m: &mut Model| m.clips[1].id = 10, "角色 4 动作 10 重复"),
        (
            |m: &mut Model| m.clips[1].duration = 0,
            "动作 20 时长必须为正",
        ),
        (
            |m: &mut Model| {
                m.clips[1].tracks[1] = Track::Attachment {
                    slot: 3,
                    keys: vec![Step {
                        at: 1,
                        value: Some(1),
                    }],
                }
            },
            "附件 1 属于插槽 1，不能装在插槽 3",
        ),
        (
            |m: &mut Model| {
                m.clips[1].tracks.push(Track::Rotation {
                    joint: 2,
                    keys: vec![key(0, 0.)],
                })
            },
            "轨道 2（关节 2 旋转）与前面的轨道重复",
        ),
        (
            |m: &mut Model| {
                m.clips[1].tracks.push(Track::Scale {
                    joint: 9,
                    keys: vec![key(0, Vec2::ONE)],
                })
            },
            "引用不存在的关节 9",
        ),
        (
            |m: &mut Model| m.slots[1].changes.push(Step { at: 0, value: None }),
            "插槽 3 含轨道",
        ),
        (|m: &mut Model| m.joints[1].parent = Some(2), "成环"),
        (|m: &mut Model| m.order = vec![3, 3], "重复插槽 3"),
        (|m: &mut Model| m.clips.clear(), "至少需要一个动作片段"),
        (
            |m: &mut Model| m.clips[1].markers.push(Marker { at: 101, id: 1 }),
            "单次片段不得超过时长",
        ),
    ];
    for (f, needle) in cases {
        let mut m = model();
        f(&mut m);
        let e = Character::build(m).expect_err(needle).to_string();
        assert!(e.contains(needle), "{e} 不含 {needle}");
    }
}
