//! D5 文件身份、只读定义、推迟校验与实际动画对照（UC-22、23、30～32）。
#![forbid(unsafe_code)]
#[path = "d5_metadata/layout.rs"]
mod layout;
#[path = "d1_assets/support.rs"]
#[expect(dead_code, reason = "只复用 D1 隔离目录和素材常量")]
mod support;
use layout::{Sequence, Sheet, prefix};
use support::{ATLAS, BITE, PNG, Root, SMALL};
use trellia_assets::{AssetError, AssetServer, Assets, Image};
use trellia_core::{App, Time, Vec2, World};
use trellia_gfx::{
    AnimationClip, AnimationEvent, Animator, Atlas, GfxPlugin, Sprite, load_atlas_into,
    load_clip_into,
};

fn world(root: &Root) -> World {
    let mut w = World::new();
    w.resources.insert(root.server());
    w
}

#[test]
fn a_registration_key_does_not_prove_a_rereadable_source() {
    let root = Root::new();
    std::fs::remove_file(root.path(PNG)).unwrap();
    let mut w = world(&root);
    assert!(matches!(
        load_atlas_into(&mut w, ATLAS),
        Err(AssetError::Io { .. })
    ));
    let images = w.resources.expect_mut::<Assets<Image>>();
    assert!(images.is_empty() && images.handle_by_path(PNG).is_none());
    let key = images.add_with_path(
        PNG,
        Image {
            width: 128,
            height: 192,
            rgba: vec![17; 128 * 192 * 4],
        },
    );
    assert!(w.resources.expect::<Assets<Atlas>>().is_empty());
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    let c = load_clip_into(&mut w, a, BITE).unwrap();
    assert_eq!(
        w.resources
            .expect::<Assets<AnimationClip>>()
            .expect(c)
            .atlas,
        Some(a)
    );
    let atlas = w.resources.expect::<Assets<Atlas>>().expect(a);
    assert_eq!((atlas.frames.len(), atlas.image), (4, key));
    assert!(root.server().load_image(PNG).is_err());
    let other = AssetServer::with_root(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"))
        .load_image(PNG)
        .unwrap();
    let images = w.resources.expect_mut::<Assets<Image>>();
    assert_eq!(images.path_by_handle(key), Some(PNG));
    let old = images.expect(key);
    assert_eq!((old.width, old.height), (other.width, other.height));
    assert_ne!(old.rgba, other.rgba);
    assert_eq!(images.add_with_path(PNG, other), key);
    assert!(images.expect(key).rgba.iter().all(|&v| v == 17));
}

#[test]
fn definitions_match_full_and_tick_without_any_image_table() {
    let root = Root::new();
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::splat(128.)))
        .insert_resource(root.server());
    let w = app.world_mut();
    let a = load_atlas_into(w, ATLAS).unwrap();
    let c = load_clip_into(w, a, BITE).unwrap();
    let full = w
        .resources
        .expect::<Assets<AnimationClip>>()
        .expect(c)
        .clone();
    let frames = w
        .resources
        .expect::<Assets<Atlas>>()
        .expect(a)
        .frames
        .clone();
    let entity = w.spawn((Sprite::new(a), Animator::new(c)));
    let trace = |app: &mut App| {
        let mut events = vec![];
        app.step_ticks_with(100, |w| {
            for e in w.events.this_tick::<AnimationEvent>() {
                events.push((
                    w.resources.expect::<Time>().fixed_tick,
                    e.value.event.clone(),
                ));
            }
        });
        events
    };
    assert_eq!(
        trace(&mut app),
        [(20, "bite_hit".into()), (70, "bite_hit".into())]
    );
    let w = app.world_mut();
    std::fs::remove_file(root.path(PNG)).unwrap();
    w.resources.remove::<Assets<Image>>().unwrap();
    w.resources.remove::<Assets<AnimationClip>>().unwrap();
    let second = load_clip_into(w, a, BITE).unwrap();
    *w.get_mut::<Animator>(entity).unwrap() = Animator::new(second);
    assert_eq!(
        w.resources.expect::<Assets<AnimationClip>>().expect(second),
        &full
    );
    let l = root
        .server()
        .load_ron::<Sheet>(ATLAS)
        .unwrap()
        .layout()
        .unwrap();
    let seq = root.server().load_ron::<Sequence>(BITE).unwrap();
    assert_eq!((&seq.name, seq.looping), (&full.name, full.looping));
    assert_eq!(l.image, PNG);
    assert_eq!(l.frames, frames);
    assert_eq!(l.resolve(seq).unwrap(), full.frames);
    assert_eq!(
        trace(&mut app),
        [(120, "bite_hit".into()), (170, "bite_hit".into())]
    );
}

#[test]
fn prefix_catches_bounds_but_not_truncated_pixels_and_retry_revalidates() {
    let root = Root::new();
    let s = root.server();
    let mut w = world(&root);
    let bytes = s.read_bytes(PNG).unwrap();
    let sheet = || s.load_ron::<Sheet>(ATLAS).unwrap().layout().unwrap();
    for n in [0, 23, 400] {
        std::fs::write(root.path(PNG), &bytes[..n]).unwrap();
        let dims = prefix(&root.path(PNG));
        assert_eq!(dims.is_ok(), n == 400);
        if let Ok(size) = dims {
            assert!(sheet().fits(size));
        }
        assert!(matches!(
            load_atlas_into(&mut w, ATLAS),
            Err(AssetError::Image { .. })
        ));
        assert!(w.resources.expect::<Assets<Image>>().is_empty());
    }
    root.copy(SMALL, PNG);
    assert!(!sheet().fits(prefix(&root.path(PNG)).unwrap()));
    assert!(matches!(
        load_atlas_into(&mut w, ATLAS),
        Err(AssetError::Validation { .. })
    ));
    assert!(w.resources.expect::<Assets<Atlas>>().is_empty());
    root.copy(PNG, PNG);
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    assert_eq!(
        sheet().frames,
        w.resources.expect::<Assets<Atlas>>().expect(a).frames
    );
    assert_eq!(w.resources.expect::<Assets<Image>>().len(), 1);
}

#[test]
fn shared_image_survives_source_damage_and_cannot_rebind_a_clip() {
    let root = Root::new();
    let mut w = world(&root);
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    let c = load_clip_into(&mut w, a, BITE).unwrap();
    let shared = w.resources.expect::<Assets<Atlas>>().expect(a).image;
    let original = root.server().load_image(PNG).unwrap();
    root.write(PNG, "corrupt");
    root.atlas("one.ron", PNG, support::FRAME);
    let one = load_atlas_into(&mut w, "one.ron").unwrap();
    assert_eq!(
        w.resources.expect::<Assets<Atlas>>().expect(one).image,
        shared
    );
    let l = root
        .server()
        .load_ron::<Sheet>("one.ron")
        .unwrap()
        .layout()
        .unwrap();
    assert_eq!(
        l.resolve(root.server().load_ron(BITE).unwrap()),
        Err("missing frame")
    );
    assert!(matches!(
        load_clip_into(&mut w, one, BITE),
        Err(AssetError::Validation { .. })
    ));
    root.copy(BITE, "cold.ron");
    assert!(matches!(
        load_clip_into(&mut w, one, "cold.ron"),
        Err(AssetError::Validation { .. })
    ));
    for i in 0..20 {
        let path = format!("copy-{i}.ron");
        let seq = format!("clip-{i}.ron");
        root.copy(ATLAS, &path);
        root.copy(BITE, &seq);
        let alias = load_atlas_into(&mut w, &path).unwrap();
        let clip = load_clip_into(&mut w, alias, &seq).unwrap();
        assert_eq!(load_atlas_into(&mut w, &path).unwrap(), alias);
        assert_eq!(load_clip_into(&mut w, alias, &seq).unwrap(), clip);
        assert_eq!(w.resources.expect::<Assets<Image>>().len(), 1);
        assert_eq!(w.resources.expect::<Assets<Atlas>>().len(), i + 3);
        assert_eq!(w.resources.expect::<Assets<AnimationClip>>().len(), i + 2);
    }
    assert_eq!(load_clip_into(&mut w, a, BITE).unwrap(), c);
    assert!(w.resources.expect::<Assets<Image>>().expect(shared) == &original);
    assert!(load_atlas_into(&mut world(&root), ATLAS).is_err());
}
