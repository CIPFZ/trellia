//! 现场、静默回看与单片段对照。只读取标准目录。
use super::*;
use trellia_animation::{Control, Event, Op, Phase};
fn fox() -> Preview {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let (p, i) = character_player::inspect(&path, &Default::default()).unwrap();
    Preview::new(&p, i).unwrap()
}
fn op(seq: u64, at: u64, control: Control) -> Op {
    Op {
        instance: 1,
        seq,
        at,
        control,
        expect: None,
    }
}
fn click(at: u64) -> Op {
    op(1, at, Control::Trigger(100))
}
fn parts(p: &Preview) -> Vec<u32> {
    p.pose().parts().iter().map(|v| v.attachment).collect()
}

#[test]
fn three_clocks_and_frozen_live_history() {
    let mut p = fox();
    p.sample(1, 1800, false).unwrap();
    assert_eq!(parts(&p), [1, 5, 2, 3]);
    for (start, target, eyes) in [(0, 1800, 6), (720, 2520, 5)] {
        p.begin().unwrap();
        p.advance(9000, &[click(start)]).unwrap();
        let original = p.pose().clone();
        let history = p.history().to_vec();
        assert_eq!(history.len(), 2);
        for _ in 0..3 {
            p.review(target).unwrap();
            assert_eq!(parts(&p), [1, eyes, 2, 3]);
            let status = p.status().unwrap();
            assert_eq!(
                (status.idle_position, status.position),
                (target as u32, 1800)
            );
            assert_eq!(p.history(), history);
        }
        p.return_live();
        assert_eq!(p.pose(), &original);
        assert!(!p.playing());
        p.leave();
        assert_eq!(p.position(), 1800);
    }
}
#[test]
fn ordered_boundary_controls_and_limits() {
    for (at, control, late, count) in [
        (1680, Control::Cancel, false, 0),
        (1800, Control::Cancel, false, 0),
        (1920, Control::Cancel, false, 1),
        (1800, Control::Cancel, true, 1),
        (1800, Control::Trigger(100), false, 1),
    ] {
        let mut p = fox();
        p.begin().unwrap();
        p.advance(0, &[click(0)]).unwrap();
        if late {
            p.advance(at, &[]).unwrap();
        }
        p.advance(if late { 0 } else { at }, &[op(2, at, control)])
            .unwrap();
        assert_eq!(p.history().len(), count);
        let pose = p.pose().clone();
        p.review(at).unwrap();
        assert_eq!(&pose, p.pose());
        assert_eq!(p.history().len(), count);
    }
    let mut p = fox();
    p.begin().unwrap();
    p.live.as_mut().unwrap().max_batches = 1;
    p.advance(1800, &[click(0)]).unwrap();
    assert!(p.advance(1, &[]).is_err());
    assert!(!p.playing());
    assert_eq!(p.end(), 1800);
    p.review(1800).unwrap();
    assert_eq!(parts(&p), [1, 6, 2, 3]);
}
#[test]
fn ten_poses_match_under_all_frame_partitions() {
    let mut p = fox();
    let mut reference = Vec::new();
    for steps in [
        &[7920][..],
        &[240],
        &[120],
        &[50],
        &[0, 13, 171, 240, 1, 92],
    ] {
        p.begin().unwrap();
        p.advance(0, &[click(0)]).unwrap();
        let mut n = 0;
        for (k, (at, y, elbow, wrist, eye, hand, phase)) in [
            (0, 0., 0., 0., 5, 4, Phase::Active),
            (1680, -1.4, 18.666667, 28., 6, 4, Phase::Active),
            (1800, -1.5, 20., 30., 6, 3, Phase::Active),
            (1920, -1.6, 20., 28., 5, 3, Phase::Active),
            (4800, 0., 20., -20., 5, 3, Phase::Active),
            (5400, -0.5, 20., -30., 5, 4, Phase::Active),
            (6480, -1.4, 20., -12., 6, 4, Phase::Active),
            (7200, -2., 20., 0., 5, 4, Phase::Return),
            (7560, -1.7, 10., 0., 5, 4, Phase::Return),
            (7920, -1.4, 0., 0., 5, 4, Phase::Idle),
        ]
        .into_iter()
        .enumerate()
        {
            while p.end() < at {
                let dt = steps[n % steps.len()].min(at - p.end());
                n += 1;
                p.advance(dt, &[]).unwrap();
            }
            assert_eq!(p.status().unwrap().phase, phase);
            assert_eq!(parts(&p), [1, eye, 2, hand]);
            let pose = p.pose();
            assert!((pose.local(1).unwrap().translation.y - y).abs() < 0.0001);
            for (j, angle) in [(2, elbow), (3, wrist)] {
                assert!((pose.local(j).unwrap().rotation.to_degrees() - angle).abs() < 0.0001);
            }
            let last = pose.parts().last().unwrap();
            assert_eq!(
                pose.hit(last.origin + 0.5 * (last.u + last.v)).unwrap().0,
                3
            );
            if reference.len() <= k {
                reference.push(pose.clone());
            }
            assert_eq!(&reference[k], pose);
            p.review(at).unwrap();
            assert_eq!(p.pose(), &reference[k]);
            p.return_live();
            p.play();
        }
        assert_eq!(
            p.history()
                .iter()
                .map(|e| (e.time, e.event))
                .collect::<Vec<_>>(),
            [(1800, Event::Marker(1)), (7200, Event::Complete)]
        );
    }
}
#[test]
fn player_stages_pose_before_committing_events() {
    let mut player = trellia_animation::Player::with_clip(fox().character, 20).unwrap();
    // 1680 + 1/3，成功重试需要原余量才能恰好跨到 1800。
    player.set_speed(1, 3).unwrap();
    assert!(
        player
            .advance_with_pose(5041, Affine2::IDENTITY)
            .unwrap()
            .is_empty()
    );
    let before = player.pose().clone();
    let hand = before.parts().last().unwrap();
    let point = hand.origin + 0.5 * (hand.u + hand.v);
    let picked = before.hit(point).unwrap();
    assert_eq!(picked.0, 3);
    assert!(
        player
            .advance_with_pose(359, Affine2::from_scale(Vec2::splat(1e38)))
            .is_err()
    );
    assert_eq!((player.position(), player.cycle()), (1680, 0));
    assert_eq!(&before, player.pose());
    assert_eq!(player.pose().hit(point), Some(picked));
    let notices = player.advance_with_pose(359, Affine2::IDENTITY).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (notices[0].at, notices[0].step, notices[0].event),
        (1800, 2, Event::Marker(1))
    );
    assert_eq!(player.position(), 1800);
    assert_eq!(player.pose().parts().last().unwrap().attachment, 3);
    assert!(
        player
            .advance_with_pose(3, Affine2::IDENTITY)
            .unwrap()
            .is_empty()
    );
    assert_eq!(player.position(), 1801);
}
#[test]
fn sources_follow_the_selected_clock_and_return() {
    use trellia_animation::Property::*;
    let mut p = fox();
    p.sample(1, 1800, false).unwrap();
    assert_eq!(p.source(Attachment(4)), "静止值");
    p.begin().unwrap();
    p.advance(1800, &[click(0)]).unwrap();
    assert_eq!(p.source(Attachment(4)), "待机");
    assert_eq!(p.source(Rotation(3)), "回应");
    p.advance(5760, &[]).unwrap();
    assert!(p.source(Rotation(2)).contains("50%"));
}
#[test]
fn partial_replay_is_cancellable_and_zero_click_is_not_lost() {
    let mut p = fox();
    p.begin().unwrap();
    p.advance(0, &[click(0)]).unwrap();
    for _ in 0..300 {
        p.advance(10, &[]).unwrap();
    }
    let pose = p.pose().clone();
    p.request(2520).unwrap();
    assert!(!p.pump().unwrap());
    assert_eq!(p.pose(), &pose);
    p.request(0).unwrap();
    assert!(p.pump().unwrap());
    assert_eq!(p.status().unwrap().phase, Phase::Active);
    p.return_live();
    p.advance(600, &[op(2, 3000, Control::Cancel)]).unwrap();
    assert_eq!(p.end(), 3000);
    assert_eq!(p.receipts().len(), 1);
}

#[test]
fn end_key_without_interaction_and_off_grid_notice() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let temp = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/h1")
        .join(format!("clock-{}", std::process::id()));
    std::fs::create_dir_all(temp.join("images")).unwrap();
    for source in std::fs::read_dir(path.join("images")).unwrap() {
        let source = source.unwrap();
        std::fs::copy(source.path(), temp.join("images").join(source.file_name())).unwrap();
    }
    let text = std::fs::read_to_string(path.join("character.ron")).unwrap();
    let text = text
        .replace("4800, value: (0, 0)", "4800, value: (0, -7)")
        .replace("1800, id: 1", "1821, id: 1");
    std::fs::write(
        temp.join("character.ron"),
        format!("{}\n)", text.split("interaction: Some").next().unwrap()),
    )
    .unwrap();
    let (pkg, index) = character_player::inspect(&temp, &Default::default()).unwrap();
    let mut p = Preview::new(&pkg, index).unwrap();
    assert!(p.begin().is_err());
    p.sample(0, 4800, false).unwrap();
    assert_eq!(p.pose().local(1).unwrap().translation.y, -7.);
    p.play();
    p.advance(0, &[]).unwrap();
    assert_eq!(p.position(), 0);
    assert_eq!(p.pose().local(1).unwrap().translation.y, 0.);
    std::fs::write(temp.join("character.ron"), text).unwrap();
    let (pkg, i) = character_player::inspect(&temp, &Default::default()).unwrap();
    let mut p = Preview::new(&pkg, i).unwrap();
    p.begin().unwrap();
    p.advance(0, &[click(0)]).unwrap();
    for _ in 0..36 {
        p.advance(50, &[]).unwrap();
    }
    assert!(p.history().is_empty());
    p.advance(50, &[]).unwrap();
    assert_eq!(p.history()[0].time, 1821);
    std::fs::remove_dir_all(temp).unwrap();
}
