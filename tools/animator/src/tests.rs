use super::*;

#[test]
fn zoom_preserves_pointer_and_bounds() {
    let mut view = View::default();
    view.pan([14., -70.]);
    for p in [[75., 9.], [-88., 4.]] {
        let anchor = view.local(p);
        for factor in [1.5, 1000., 0.0001, 0., f32::NAN] {
            view.zoom_at(p, factor);
            assert!((0.125..=8.).contains(&view.zoom()));
            for (x, y) in view.local(p).into_iter().zip(anchor) {
                assert!((x - y).abs() < 0.001);
            }
        }
    }
    let saved = view;
    view.pan([f32::INFINITY, 1.]);
    assert_eq!(view, saved);
}

#[test]
fn listing_is_ordered_and_does_not_parse_or_write_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/animator-tests")
        .join(format!("list-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("图片")).unwrap();
    let file = dir.join("character.ron");
    std::fs::write(&file, b"not a character").unwrap();
    let entries = list(&dir).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].directory);
    assert_eq!(entries[1].path, file);
    assert_eq!(entries[1].bytes, 15);
    assert!(list(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"not a character");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn portable_fox_index_and_silent_sampling() {
    use trellia_animation::{Affine2, Pose};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let (p, index) = character_player::inspect(&dir, &Default::default()).unwrap();
    assert_eq!(index.joints[2].parent, Some(2));
    assert_eq!(index.slots[2].attachments[0].anchor, (34., 56.));
    assert_eq!(index.clips[1].markers[0].at, 1800);
    let mut pose = Pose::default();
    p.character
        .sample_clip(20, 1800, Affine2::IDENTITY, &mut pose)
        .unwrap();
    assert_eq!(
        pose.parts()
            .iter()
            .map(|p| p.attachment)
            .collect::<Vec<_>>(),
        [1, 5, 2, 3]
    );
}

#[test]
fn hidden_hand_and_mirrored_fox_have_the_same_slot_index() {
    use trellia_animation::{Affine2, Pose, Vec2};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let (p, _) = character_player::inspect(&dir, &Default::default()).unwrap();
    let mut pose = Pose::inspected();
    for sx in [1., -1., 0.] {
        p.character
            .sample_clip(20, 1800, Affine2::from_scale(Vec2::new(sx, 1.)), &mut pose)
            .unwrap();
        assert_eq!(
            pose.slots().iter().map(|s| s.id).collect::<Vec<_>>(),
            [1, 4, 2, 3]
        );
        let hand = pose.parts().last().unwrap();
        let point = hand.origin + (hand.u + hand.v) * 0.5;
        let picked = pose.hit(point).map(|(k, _)| pose.parts()[k].slot);
        assert_eq!(picked, (sx != 0.).then_some(3));
    }
}
