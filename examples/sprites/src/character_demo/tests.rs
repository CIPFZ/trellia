use super::*;

fn state(r: &HeadlessRunner) -> &Duo {
    r.app().world().resources.expect::<Duo>()
}
fn tiles(r: &HeadlessRunner) -> Vec<(u32, bool)> {
    r.last_draw_list()
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Affine { src_px, quad, .. } => {
                assert_eq!(c.sort_y, BASE);
                Some((src_px.min.x as u32 / 64, quad.u.perp_dot(quad.v) < 0.))
            }
            _ => None,
        })
        .collect()
}
#[test]
fn controls_are_local_and_silent_while_paused() {
    let mut r = HeadlessRunner::new(demo());
    r.press_key(Key::Space);
    r.press_key(Key::ArrowRight);
    let a = &state(&r).actors[0];
    assert_eq!(a.player.position(), 1800);
    assert!(a.log.is_empty());
    let before = tiles(&r);
    assert_eq!(before.len(), 10);
    assert_eq!(before[4], (3, false));
    let other = state(&r).actors[1].player.position();
    for key in [Key::Digit3, Key::Digit4, Key::Digit5, Key::Digit6] {
        r.press_key(key);
    }
    let after = tiles(&r);
    assert_eq!(after[2], (4, true));
    assert!(after[..5].iter().all(|&(_, m)| m));
    assert_eq!(&after[5..], &before[5..]);
    let a = &state(&r).actors[0];
    assert_eq!(a.player.position(), 1800);
    assert!(a.log.is_empty());
    assert_ne!(state(&r).actors[1].player.position(), other);
    r.press_key(Key::Space);
    assert!(state(&r).actors[0].player.position() < 1800);
    r.press_key(Key::Digit2);
    r.press_key(Key::Space);
    assert!(state(&r).actors[1].player.paused);
    assert!(!state(&r).actors[0].player.paused);
}
#[test]
fn restart_and_seek_display_only_crossed_markers() {
    let mut r = HeadlessRunner::new(demo());
    r.frames(30);
    assert_eq!(state(&r).actors[0].log, "AB");
    r.press_key(Key::ArrowLeft);
    assert_eq!(state(&r).actors[0].log, "AB");
    r.press_key(Key::Digit0);
    assert_eq!(state(&r).actors[0].log, "A");
}

#[test]
fn wrist_stays_attached_in_both_orders_and_facing_directions() {
    let mut r = HeadlessRunner::new(demo());
    for key in [
        Key::Space,
        Key::ArrowRight,
        Key::Digit4,
        Key::Digit5,
        Key::Digit3,
        Key::Digit4,
    ] {
        r.press_key(key);
        let q: Vec<_> = r
            .last_draw_list()
            .iter()
            .filter_map(|c| match c.kind {
                DrawKind::Affine { quad, .. } => Some(quad),
                _ => None,
            })
            .collect();
        let at = |i: usize, x: f32, y: f32| q[i].origin + (q[i].u * x + q[i].v * y) / 64.;
        let start = if state(&r).actors[0].back { 0 } else { 2 };
        for i in [start, 7] {
            assert!(at(i, 52., 32.).distance(at(i + 1, 12., 32.)) < 1e-4);
            assert!(at(i + 1, 52., 32.).distance(at(i + 2, 35., 43.)) < 1e-4);
        }
    }
    assert!(r.take_audio_log().is_empty());
}
