//! ADR-023 总控追加反例，使用原 Animator 与严格 World 入口（UC-22、23、32）。
#![forbid(unsafe_code)]
#[path = "d1_assets/support.rs"]
#[expect(dead_code, reason = "只复用 D1 独立文件夹和示例资源")]
mod support;

use support::{ATLAS, BITE, PNG, Root};
use trellia_assets::{AssetError, Assets, Image};
use trellia_core::{App, Time, Vec2, World};
use trellia_gfx::{
    AnimationEvent, Animator, Atlas, GfxPlugin, Sprite, load_atlas_into, load_clip_into,
};

fn playback(durations: &[u32], looping: bool, speed: u32) -> Vec<(u64, String)> {
    let r = Root::new();
    let steps = durations
        .iter()
        .enumerate()
        .map(|(i, n)| format!(r#"(frame:"bite_0",ticks:{n},event:"{i}")"#))
        .collect::<Vec<_>>()
        .join(",");
    r.write(
        BITE,
        &format!(r#"AnimationClip(name:"c",looping:{looping},frames:[{steps}])"#),
    );
    let l = trellia_gfx::read_atlas_layout(&r.server(), ATLAS).unwrap();
    let timing = trellia_gfx::read_clip_timing(&r.server(), &l, BITE).unwrap();
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::ONE))
        .insert_resource(r.server());
    let w = app.world_mut();
    let a = load_atlas_into(w, ATLAS).unwrap();
    let c = load_clip_into(w, a, BITE).unwrap();
    assert_eq!(
        timing.frames(),
        w.resources
            .expect::<Assets<trellia_gfx::AnimationClip>>()
            .expect(c)
            .frames
    );
    let mut animator = Animator::new(c);
    animator.set_speed(speed, 1);
    let entity = w.spawn((Sprite::new(a), animator));
    let mut out = vec![];
    app.step_ticks_with(4, |w| {
        assert_eq!(w.get::<Sprite>(entity).unwrap().frame, 2);
        for e in w.events.this_tick::<AnimationEvent>() {
            out.push((
                w.resources.expect::<Time>().fixed_tick,
                e.value.event.clone(),
            ));
        }
    });
    if !looping {
        assert!(app.world().get::<Animator>(entity).unwrap().finished);
    }
    out
}

#[test]
fn same_position_still_enters_at_each_loop_boundary() {
    let events = playback(&[2], true, 1);
    eprintln!("single frame: {events:?}");
    assert_eq!(events, [(1, "0".into()), (2, "0".into()), (4, "0".into())]);
}
#[test]
fn first_tick_and_same_sprite_entries_keep_order_and_stop() {
    let frames = [1, 1, 1];
    for speed in [1, 3] {
        let end = if speed == 1 { 2 } else { 1 };
        assert_eq!(
            playback(&frames, false, speed),
            [(1, "0".into()), (1, "1".into()), (end, "2".into())]
        );
    }
    let events = playback(&[1, 2], true, 4);
    assert_eq!(
        &events[..4],
        &[
            (1, "0".into()),
            (1, "1".into()),
            (1, "0".into()),
            (1, "1".into())
        ]
    );
}

#[test]
fn shared_image_is_checked_for_each_layout_in_both_orders() {
    for bad_first in [true, false] {
        let root = Root::new();
        let valid = r#"(name:"a",x:0,y:0,w:1,h:1)"#;
        root.atlas("ok", PNG, valid);
        root.atlas("bad", PNG, r#"(name:"b",x:1,y:0,w:1,h:1)"#);
        let mut w = World::new();
        let mut images = Assets::default();
        let key = images.add_with_path(
            PNG,
            Image {
                width: 1,
                height: 1,
                rgba: vec![17; 4],
            },
        );
        w.resources.insert(images);
        w.resources.insert(root.server());
        let paths = if bad_first {
            ["bad", "ok"]
        } else {
            ["ok", "bad"]
        };
        for path in paths {
            let layout = trellia_gfx::read_atlas_layout(&root.server(), path).unwrap();
            assert_eq!(layout.validate_bounds(1, 1).is_ok(), path == "ok");
            let result = load_atlas_into(&mut w, path);
            eprintln!("path={path} {result:?}");
            if path == "ok" {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result, Err(AssetError::Validation { .. })));
            }
        }
        let atlases = w.resources.expect::<Assets<Atlas>>();
        assert_eq!(atlases.len(), 1);
        assert!(atlases.handle_by_path("bad").is_none());
        root.atlas("bad", PNG, valid);
        let fixed = load_atlas_into(&mut w, "bad").unwrap();
        assert_eq!(
            w.resources.expect::<Assets<Atlas>>().expect(fixed).image,
            key
        );
        let images = w.resources.expect::<Assets<Image>>();
        assert_eq!(images.len(), 1);
        assert_eq!(images.expect(key).rgba, [17; 4]);
    }
}
