//! ADR-019 追加反例和手工片段兼容性。

use super::*;
use trellia_core::{App, Time, Vec2};
use trellia_gfx::{AnimationEvent, Animator, GfxPlugin, Sprite, load_clip};

fn direct(
    w: &mut World,
    atlas: Handle<Atlas>,
    path: &str,
) -> Result<Handle<AnimationClip>, AssetError> {
    let mut clips = w.resources.remove::<Assets<AnimationClip>>().unwrap();
    let result = load_clip(
        w.resources.expect(),
        w.resources.expect(),
        &mut clips,
        atlas,
        path,
    );
    w.resources.insert(clips);
    result
}

fn playback(app: &mut App, atlas: Handle<Atlas>, clip: Handle<AnimationClip>) {
    let entity = app
        .world_mut()
        .spawn((Sprite::new(atlas), Animator::new(clip)));
    app.step_ticks_with(50, |w| {
        let tick = w.resources.expect::<Time>().fixed_tick;
        let sprite = w.get::<Sprite>(entity).unwrap();
        assert_eq!(sprite.atlas, atlas);
        let frame = &w.resources.expect::<Assets<Atlas>>().expect(atlas).frames[sprite.frame];
        let expected = if (20..30).contains(&tick) {
            "bite_1"
        } else {
            "bite_0"
        };
        assert_eq!(frame.name, expected, "tick {tick}");
        let events = w.events.this_tick::<AnimationEvent>();
        if tick == 20 {
            assert_eq!(events.len(), 1);
            assert_eq!(
                events[0].value,
                AnimationEvent {
                    entity,
                    event: "bite_hit".into()
                }
            );
        } else {
            assert!(events.is_empty(), "tick {tick}");
        }
    });
}

fn mixed(direct_first: bool) {
    let root = Root::new();
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)));
    let w = app.world_mut();
    w.resources.insert(root.server());
    let a = load_atlas_into(w, ATLAS).unwrap();
    let atlases = w.resources.expect_mut::<Assets<Atlas>>();
    let mut reversed = atlases.expect(a).clone();
    reversed.frames.reverse();
    reversed.by_name = reversed
        .frames
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.clone(), i))
        .collect();
    let b = atlases.add(reversed);
    type Load = fn(&mut World, Handle<Atlas>, &str) -> Result<Handle<AnimationClip>, AssetError>;
    let (first, second): (Load, Load) = if direct_first {
        (direct, load_clip_into)
    } else {
        (load_clip_into, direct)
    };
    let clip = first(w, a, BITE).unwrap();
    let original = w
        .resources
        .expect::<Assets<AnimationClip>>()
        .expect(clip)
        .clone();
    std::fs::remove_file(root.path(BITE)).unwrap();
    assert_eq!(second(w, a, BITE).unwrap(), clip);
    let result = second(w, b, BITE);
    let clips = w.resources.expect::<Assets<AnimationClip>>();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips.handle_by_path(BITE), Some(clip));
    assert_eq!(clips.expect(clip), &original);
    assert_eq!(first(w, a, BITE).unwrap(), clip);
    playback(&mut app, a, clip);
    let err = result.unwrap_err();
    assert!(err.to_string().contains(&format!("{b:?}")));
    validation(err, &root, BITE, &format!("{a:?}"));
}

#[test]
fn direct_then_world_rejects_reversal_and_preserves_playback() {
    mixed(true);
}

#[test]
fn world_then_direct_rejects_reversal_and_preserves_playback() {
    mixed(false);
}

#[test]
fn another_descriptor_uses_replacement_png_dimensions() {
    let results = both(|root, l| {
        root.copy(SMALL, PNG);
        root.atlas(BAD, PNG, "");
        validation(l.atlas(BAD).unwrap_err(), root, BAD, "帧列表为空");
        root.copy(PNG, PNG);
        let expected = root.server().load_image(PNG).unwrap();
        assert_eq!((expected.width, expected.height), (128, 192));
        let result = l.atlas(ATLAS);
        eprintln!("replacement {result:?} {:?}", l.counts());
        result.map(|h| {
            let img = l.atlases().expect(h).image;
            assert_eq!(l.images().handle_by_path(PNG), Some(img));
            let loaded = l.images().expect(img);
            assert_eq!((loaded.width, loaded.height), (128, 192));
            assert_eq!(loaded.rgba, expected.rgba);
            assert_eq!(l.counts(), (1, 1, 0, PIXELS));
            assert!(l.atlases().handle_by_path(BAD).is_none());
        })
    });
    for result in results {
        result.unwrap();
    }
}

#[test]
fn another_descriptor_requires_deleted_png_then_retries() {
    let results = both(|root, l| {
        root.atlas(BAD, PNG, &format!("{FRAME},{FRAME}"));
        validation(l.atlas(BAD).unwrap_err(), root, BAD, "重复");
        std::fs::remove_file(root.path(PNG)).unwrap();
        let result = l.atlas(ATLAS);
        eprintln!("deleted {result:?} {:?}", l.counts());
        let missing = matches!(result, Err(AssetError::Io{path,..}) if path==root.path(PNG));
        let clean = l.counts() == (0, 0, 0, 0)
            && l.images().handle_by_path(PNG).is_none()
            && [BAD, ATLAS]
                .iter()
                .all(|p| l.atlases().handle_by_path(p).is_none());
        root.copy(PNG, PNG);
        let a = l.atlas(ATLAS).unwrap();
        let c = l.clip(a, BITE).unwrap();
        assert_eq!(l.names(a, c), NAMES);
        assert_eq!(l.counts(), (1, 1, 1, PIXELS));
        (missing, clean)
    });
    assert_eq!(results, [(true, true); 2]);
}

fn manual(atlas: Option<Handle<Atlas>>) -> AnimationClip {
    AnimationClip {
        atlas,
        name: "manual".into(),
        looping: true,
        frames: [(2, 20, None), (3, 10, Some("bite_hit")), (2, 20, None)]
            .map(
                |(atlas_frame, duration_ticks, event)| trellia_gfx::AnimationFrame {
                    atlas_frame,
                    duration_ticks,
                    event: event.map(str::to_owned),
                },
            )
            .into(),
    }
}

#[test]
fn anonymous_unbound_clip_plays_by_handle() {
    let root = Root::new();
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)));
    let w = app.world_mut();
    w.resources.insert(root.server());
    let a = load_atlas_into(w, ATLAS).unwrap();
    let clips = w.resources.expect_mut::<Assets<AnimationClip>>();
    let h = clips.add(manual(None));
    assert_eq!(clips.handle_by_path(BITE), None);
    playback(&mut app, a, h);
}

#[test]
fn named_manual_binding_wins_over_duplicate_registration() {
    let root = Root::new();
    let mut w = World::new();
    w.resources.insert(root.server());
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    root.copy(ATLAS, BAD);
    let b = load_atlas_into(&mut w, BAD).unwrap();
    std::fs::remove_file(root.path(BITE)).unwrap();
    let mut clips = Assets::default();
    let original = manual(Some(a));
    assert_ne!(original, manual(Some(b)));
    assert_ne!(original, manual(None));
    let h = clips.add_with_path(BITE, original.clone());
    assert_eq!(clips.add_with_path(BITE, manual(Some(b))), h);
    w.resources.insert(clips);
    for load in [direct, load_clip_into] {
        assert_eq!(load(&mut w, a, BITE).unwrap(), h);
        let err = load(&mut w, b, BITE).unwrap_err();
        assert!(err.to_string().contains(&format!("请求图集 {b:?}")));
        validation(err, &root, BITE, &format!("已绑定图集 {a:?}"));
        let clips = w.resources.expect::<Assets<AnimationClip>>();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips.handle_by_path(BITE), Some(h));
        assert_eq!(clips.expect(h), &original);
    }
}

#[test]
fn cold_parse_precedes_handle_check_but_hot_invalid_request_precedes_missing_binding() {
    let root = Root::new();
    let mut w = World::new();
    w.resources.insert(root.server());
    let mut other = World::new();
    other.resources.insert(root.server());
    let invalid = load_atlas_into(&mut other, ATLAS).unwrap();
    root.write(BITE, "broken(");
    assert!(
        matches!(load_clip_into(&mut w,invalid,BITE),Err(AssetError::Ron{path,..}) if path==root.path(BITE))
    );
    let clips = w.resources.expect_mut::<Assets<AnimationClip>>();
    assert!(clips.is_empty());
    let h = clips.add_with_path(BITE, manual(None));
    for load in [direct, load_clip_into] {
        validation(
            load(&mut w, invalid, BITE).unwrap_err(),
            &root,
            BITE,
            &format!("{invalid:?}"),
        );
    }
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    validation(direct(&mut w, a, BITE).unwrap_err(), &root, BITE, "绑定");
    let clips = w.resources.expect::<Assets<AnimationClip>>();
    assert_eq!(clips.handle_by_path(BITE), Some(h));
    assert_eq!(clips.expect(h), &manual(None));
}

#[test]
fn failures_do_not_consume_slots_or_undo_successes() {
    both(|root, l| {
        let mut other = World::new();
        other.resources.insert(root.server());
        let first = load_atlas_into(&mut other, ATLAS).unwrap();
        let first_image = other
            .resources
            .expect::<Assets<Atlas>>()
            .expect(first)
            .image;
        let first_clip = load_clip_into(&mut other, first, BITE).unwrap();
        for (i, (frames, detail)) in invalid_frames().into_iter().enumerate() {
            let png = format!("invalid-{i}.png");
            root.atlas(BAD, &png, &frames);
            assert!(matches!(l.atlas(BAD),Err(AssetError::Io{path,..}) if path==root.path(&png)));
            root.copy(PNG, &png);
            validation(l.atlas(BAD).unwrap_err(), root, BAD, detail);
            assert!(l.images().handle_by_path(&png).is_none());
            assert!(l.atlases().handle_by_path(BAD).is_none());
            assert_eq!(l.counts(), (0, 0, 0, 0));
        }
        let a = l.atlas(ATLAS).unwrap();
        assert_eq!(a, first);
        assert_eq!(l.atlases().expect(a).image, first_image);
        root.write(BITE, "broken(");
        assert!(matches!(l.clip(a, BITE), Err(AssetError::Ron { .. })));
        assert_eq!(l.counts(), (1, 1, 0, PIXELS));
        assert_eq!(l.atlases().handle_by_path(ATLAS), Some(a));
        assert_eq!(l.images().handle_by_path(PNG), Some(first_image));
        assert!(l.clips().handle_by_path(BITE).is_none());
        root.copy(BITE, BITE);
        let c = l.clip(a, BITE).unwrap();
        assert_eq!(c, first_clip);
        assert_eq!(l.clips().expect(c).atlas, Some(a));
    });
}
