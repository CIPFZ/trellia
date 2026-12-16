//! D1 · 图集、片段身份与失败边界（UC-22、23、30～32）。
#![forbid(unsafe_code)]

#[path = "d1_assets/support.rs"]
mod support;

use support::*;
use trellia_assets::{AssetError, AssetServer, Assets, Handle, Image};
use trellia_core::World;
use trellia_gfx::{AnimationClip, Atlas, load_atlas_into, load_clip_into};

const PIXELS: usize = 128 * 192 * 4;
const NAMES: [&str; 3] = ["bite_0", "bite_1", "bite_0"];
const BAD: &str = "bad.atlas.ron";

fn check_original(l: &mut Loader, atlas: Handle<Atlas>, clip: Handle<AnimationClip>) {
    assert_eq!(l.clips().handle_by_path(BITE), Some(clip));
    assert_eq!(l.clip(atlas, BITE).unwrap(), clip);
    assert_eq!(l.names(atlas, clip), NAMES);
    assert_eq!(l.clips().expect(clip).atlas, Some(atlas));
    let frames = &l.clips().expect(clip).frames;
    assert!(frames.iter().map(|f| f.duration_ticks).eq([20, 10, 20]));
    assert_eq!(frames[1].event.as_deref(), Some("bite_hit"));
    assert_eq!(l.counts(), (1, 2, 1, PIXELS));
}

#[test]
fn same_atlas_reuses_clip_and_either_order_resolves_cold() {
    both(|_, l| {
        let a = l.atlas(ATLAS).unwrap();
        assert_eq!(l.atlas(ATLAS).unwrap(), a);
        assert_eq!(l.atlases().handle_by_path(ATLAS), Some(a));
        let b = l.variant(a, false);
        let first = l.clip(a, BITE).unwrap();
        assert_eq!(l.indices(first), [2, 3, 2]);
        check_original(l, a, first);
        assert_eq!(l.names(b, first), ["walk_1", "walk_0", "walk_1"]);
    });
    both(|_, l| {
        let a = l.atlas(ATLAS).unwrap();
        let b = l.variant(a, false);
        let first = l.clip(b, BITE).unwrap();
        assert_eq!(l.indices(first), [1, 0, 1]);
        check_original(l, b, first);
    });
}

// 记录真实返回值后检查原绑定。全部入口和顺序跑完再断言修复目标。
fn conflict(root: &Root, l: &mut Loader, first: Handle<Atlas>, other: Handle<Atlas>) -> bool {
    let cached = l.clip(first, BITE).unwrap();
    check_original(l, first, cached);
    let rejected = match l.clip(other, BITE) {
        Ok(h) => {
            eprintln!(
                "{BITE} first={first:?} other={other:?} cached={cached:?} returned={h:?} indices={:?} names={:?} counts={:?}",
                l.indices(h),
                l.names(other, h),
                l.counts()
            );
            false
        }
        Err(err) => {
            assert!(err.to_string().contains(&format!("{other:?}")), "{err}");
            validation(err, root, BITE, &format!("{first:?}"));
            true
        }
    };
    check_original(l, first, cached);
    rejected
}

#[test]
fn clip_rejects_reversed_atlas_in_both_orders() {
    let results = [false, true].map(|reverse| {
        both(|root, l| {
            let a = l.atlas(ATLAS).unwrap();
            let b = l.variant(a, false);
            if reverse {
                conflict(root, l, b, a)
            } else {
                conflict(root, l, a, b)
            }
        })
    });
    assert_eq!(results, [[true; 2]; 2]);
}

#[test]
fn missing_frame_cold_failure_does_not_bind_or_prevent_retry() {
    both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let missing = l.variant(a, true);
        validation(l.clip(missing, BITE).unwrap_err(), root, BITE, "bite_1");
        assert_eq!(l.counts(), (1, 2, 0, PIXELS));
        assert_eq!(l.clips().handle_by_path(BITE), None);
        let h = l.clip(a, BITE).unwrap();
        check_original(l, a, h);
    });
}

#[test]
fn cached_clip_rejects_atlas_missing_bite_1() {
    let results = both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let missing = l.variant(a, true);
        assert!(l.atlases().expect(missing).frame("bite_1").is_none());
        conflict(root, l, a, missing)
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn duplicate_frames_leave_no_new_image_or_mapping() {
    let results = both(|root, l| {
        root.atlas(BAD, PNG, &format!("{FRAME},{FRAME}"));
        assert_eq!(l.counts(), (0, 0, 0, 0));
        [0, 1].map(|_| {
            validation(l.atlas(BAD).unwrap_err(), root, BAD, "bite_0");
            assert_eq!(l.atlases().handle_by_path(BAD), None);
            let image = l.images().handle_by_path(PNG);
            eprintln!("{BAD} -> {PNG} image={image:?} counts={:?}", l.counts());
            (l.counts(), image)
        })
    });
    assert_eq!(results, [[((0, 0, 0, 0), None); 2]; 2]);
}

#[test]
fn identical_layout_is_not_the_same_atlas() {
    let results = both(|root, l| {
        root.copy(ATLAS, "other.atlas.ron");
        let a = l.atlas(ATLAS).unwrap();
        let b = l.atlas("other.atlas.ron").unwrap();
        assert_ne!(a, b);
        assert_eq!(l.atlases().expect(a).image, l.atlases().expect(b).image);
        conflict(root, l, a, b)
    });
    assert_eq!(results, [true; 2]);
}

fn invalid_handle(l: &Loader, valid: Handle<Atlas>) -> Handle<Atlas> {
    // 只通过公开 API 获得一个在被测表中越界的句柄。
    let mut foreign = Assets::<Atlas>::default();
    let copy = l.atlases().expect(valid).clone();
    foreign.add(copy.clone());
    let h = foreign.add(copy);
    assert!(l.atlases().get(h).is_none());
    h
}

#[test]
fn invalid_handle_on_cold_path_keeps_tables_available() {
    both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let bad = invalid_handle(l, a);
        validation(
            l.clip(bad, BITE).unwrap_err(),
            root,
            BITE,
            &format!("{bad:?}"),
        );
        assert_eq!(l.counts(), (1, 1, 0, PIXELS));
        assert_eq!(l.clips().handle_by_path(BITE), None);
        let h = l.clip(a, BITE).unwrap();
        assert_eq!(l.names(a, h), NAMES);
    });
}

#[test]
fn invalid_handle_on_warm_path_cannot_hit_cache() {
    let results = both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let bad = invalid_handle(l, a);
        let original = l.clip(a, BITE).unwrap();
        let rejected = match l.clip(bad, BITE) {
            Ok(h) => {
                eprintln!("invalid {bad:?} -> {h:?}");
                false
            }
            Err(err) => {
                validation(err, root, BITE, &format!("{bad:?}"));
                true
            }
        };
        assert_eq!(l.clip(a, BITE).unwrap(), original);
        assert_eq!(l.counts(), (1, 1, 1, PIXELS));
        rejected
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn separate_clip_paths_can_bind_independently_and_keys_are_literal() {
    both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let b = l.variant(a, false);
        let other = "demo/other.anim.ron";
        root.copy(BITE, other);
        let x = l.clip(a, BITE).unwrap();
        let y = l.clip(b, other).unwrap();
        assert_ne!(x, y);
        assert_eq!(l.names(a, x), NAMES);
        assert_eq!(l.names(b, y), NAMES);
        assert_eq!(l.indices(y), [1, 0, 1]);
        assert_eq!(l.clips().handle_by_path(BITE), Some(x));
        assert_eq!(l.clips().handle_by_path(other), Some(y));
        assert_eq!(
            l.clips().handle_by_path("./demo/walker_bite.anim.ron"),
            None
        );
        assert_eq!(l.counts(), (1, 2, 2, PIXELS));
    });
}

#[test]
fn independent_worlds_keep_their_own_indices_despite_equal_handle_numbers() {
    let roots = [Root::new(), Root::new()];
    // 两个根下路径完全相同，第二份 RON 的帧顺序反转。
    let text = std::fs::read_to_string(roots[1].path(ATLAS)).unwrap();
    let frames = text
        .lines()
        .filter(|s| s.contains("(name:"))
        .rev()
        .collect::<Vec<_>>();
    roots[1].atlas(ATLAS, PNG, &frames.join("\n"));
    let mut worlds = roots.each_ref().map(|r| {
        let mut w = World::new();
        w.resources.insert(r.server());
        w
    });
    let [left, right] = &mut worlds;
    let a = load_atlas_into(left, ATLAS).unwrap();
    let b = load_atlas_into(right, ATLAS).unwrap();
    let x = load_clip_into(left, a, BITE).unwrap();
    assert!(!right.resources.contains::<Assets<AnimationClip>>());
    let y = load_clip_into(right, b, BITE).unwrap();
    assert_eq!((a, x), (b, y));
    for (w, atlas, clip, indices) in [(left, a, x, [2, 3, 2]), (right, b, y, [1, 0, 1])] {
        let clips = w.resources.expect::<Assets<AnimationClip>>();
        let atlases = w.resources.expect::<Assets<Atlas>>();
        assert_eq!(clips.handle_by_path(BITE), Some(clip));
        assert_eq!(clips.expect(clip).atlas, Some(atlas));
        assert_eq!(atlases.handle_by_path(ATLAS), Some(atlas));
        assert!(
            clips
                .expect(clip)
                .frames
                .iter()
                .map(|f| f.atlas_frame)
                .eq(indices)
        );
        assert!(
            indices
                .iter()
                .map(|&i| atlases.expect(atlas).frames[i].name.as_str())
                .eq(NAMES)
        );
    }
    // 同类型同槽外来句柄无法被识别，查到的是接收方的值。
    assert_eq!(
        worlds[1]
            .resources
            .expect::<Assets<Atlas>>()
            .expect(a)
            .frame("bite_0"),
        Some(1)
    );
    let image = worlds[0]
        .resources
        .expect::<Assets<Image>>()
        .handle_by_path(PNG)
        .unwrap();
    worlds[1]
        .resources
        .expect_mut::<Assets<Image>>()
        .get_mut(image)
        .unwrap()
        .rgba[0] ^= 1;
    let pixels = worlds.each_ref().map(|w| {
        w.resources
            .expect::<Assets<Image>>()
            .iter()
            .next()
            .unwrap()
            .1
            .rgba[0]
    });
    assert_ne!(pixels[0], pixels[1]);
}

#[test]
fn helper_restores_initially_absent_tables_on_error() {
    let root = Root::new();
    let mut w = World::new();
    let mut other = World::new();
    other.resources.insert(root.server());
    let h = load_atlas_into(&mut other, ATLAS).unwrap();
    assert!(matches!(
        load_clip_into(&mut w, h, BITE),
        Err(AssetError::RootNotFound(_))
    ));
    w.resources.insert(root.server());
    validation(
        load_clip_into(&mut w, h, BITE).unwrap_err(),
        &root,
        BITE,
        "图集句柄无效",
    );
    assert!(w.resources.expect::<Assets<Atlas>>().is_empty());
    assert!(w.resources.expect::<Assets<AnimationClip>>().is_empty());
    assert!(matches!(
        load_atlas_into(&mut w, BAD),
        Err(AssetError::Io { .. })
    ));
    assert!(w.resources.expect::<Assets<Image>>().is_empty());
    assert!(w.resources.expect::<Assets<Atlas>>().is_empty());
    assert_eq!(
        w.resources.expect::<AssetServer>().root(),
        root.server().root()
    );
}

#[test]
fn corrected_clip_retries_after_parse_empty_duration_and_name_errors() {
    both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        root.write(BITE, "invalid(");
        assert!(matches!(l.clip(a,BITE),Err(AssetError::Ron{path,..}) if path==root.path(BITE)));
        for (frames, detail) in [
            ("", "帧列表为空"),
            (r#"(frame:"bite_0",ticks:0)"#, "ticks"),
            (r#"(frame:"absent",ticks:1)"#, "absent"),
        ] {
            root.write(
                BITE,
                &format!(r#"AnimationClip(name:"bad",looping:true,frames:[{frames}])"#),
            );
            validation(l.clip(a, BITE).unwrap_err(), root, BITE, detail);
            assert_eq!(l.counts(), (1, 1, 0, PIXELS));
            assert!(l.clips().handle_by_path(BITE).is_none());
        }
        root.copy(BITE, BITE);
        let h = l.clip(a, BITE).unwrap();
        assert_eq!(l.indices(h), [2, 3, 2]);
        assert_eq!(l.clip(a, BITE).unwrap(), h);
    });
}

#[test]
fn atlas_io_parse_decode_failures_do_not_register_and_allow_retry() {
    both(|root, l| {
        let image = "repair.png";
        let check = |l: &Loader| {
            assert_eq!(l.counts(), (0, 0, 0, 0));
            assert!(l.atlases().handle_by_path(BAD).is_none());
            assert!(l.images().handle_by_path(image).is_none());
        };
        assert!(matches!(l.atlas(BAD),Err(AssetError::Io{path,..}) if path==root.path(BAD)));
        check(l);
        root.write(BAD, "broken(");
        assert!(matches!(l.atlas(BAD),Err(AssetError::Ron{path,..}) if path==root.path(BAD)));
        check(l);
        root.atlas(BAD, image, FRAME);
        assert!(matches!(l.atlas(BAD),Err(AssetError::Io{path,..}) if path==root.path(image)));
        check(l);
        root.write(image, "invalid PNG");
        assert!(matches!(l.atlas(BAD),Err(AssetError::Image{path,..}) if path==root.path(image)));
        check(l);
        root.copy(SMALL, image);
        let a = l.atlas(BAD).unwrap();
        assert_eq!(l.atlas(BAD).unwrap(), a);
        assert_eq!(
            l.images().handle_by_path(image),
            Some(l.atlases().expect(a).image)
        );
        assert_eq!(l.counts(), (1, 1, 0, 256));
    });
}

fn invalid_frames() -> [(String, &'static str); 4] {
    [
        (format!("{FRAME},{FRAME}"), "bite_0"),
        (String::new(), "帧列表为空"),
        (FRAME.replace("w:8", "w:0"), "尺寸为 0"),
        (FRAME.replace("x:0", "x:4294967295"), "超出图像"),
    ]
}

#[test]
fn failed_sibling_keeps_shared_image_atlas_and_clip_then_retries() {
    both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let c = l.clip(a, BITE).unwrap();
        let img = l.atlases().expect(a).image;
        let bytes = l.images().expect(img).rgba.clone();
        let ptr = l.images().expect(img).rgba.as_ptr();
        std::fs::remove_file(root.path(PNG)).unwrap();
        for (frames, detail) in invalid_frames() {
            root.atlas(BAD, PNG, &frames);
            validation(l.atlas(BAD).unwrap_err(), root, BAD, detail);
            assert_eq!(l.counts(), (1, 1, 1, PIXELS));
            assert_eq!(l.atlases().handle_by_path(BAD), None);
            assert_eq!(l.atlases().handle_by_path(ATLAS), Some(a));
            assert_eq!(l.images().handle_by_path(PNG), Some(img));
            assert_eq!(l.images().expect(img).rgba, bytes);
            assert_eq!(l.images().expect(img).rgba.as_ptr(), ptr);
            assert_eq!(l.clip(a, BITE).unwrap(), c);
            assert_eq!(l.names(a, c), NAMES);
        }
        root.atlas(BAD, PNG, FRAME);
        let b = l.atlas(BAD).unwrap();
        assert_ne!(a, b);
        assert_eq!(l.atlases().expect(b).image, img);
        assert_eq!(l.counts(), (1, 2, 1, PIXELS));
    });
}

#[test]
fn validation_failures_at_distinct_paths_do_not_accumulate_pixels() {
    let results = both(|root, l| {
        let a = l.atlas(ATLAS).unwrap();
        let original = l.atlases().expect(a).image;
        let mut retained = Vec::new();
        for (i, (frames, detail)) in invalid_frames().into_iter().enumerate() {
            let image = format!("new-{i}.png");
            let atlas = format!("new-{i}.atlas.ron");
            root.copy(PNG, &image);
            root.atlas(&atlas, &image, &frames);
            for _ in 0..2 {
                validation(l.atlas(&atlas).unwrap_err(), root, &atlas, detail);
                assert!(l.atlases().handle_by_path(&atlas).is_none());
                assert_eq!(l.atlases().expect(a).image, original);
                assert_eq!(l.images().handle_by_path(PNG), Some(original));
                let mapped = l.images().handle_by_path(&image);
                eprintln!("{image} {mapped:?} counts={:?}", l.counts());
                retained.push((l.counts(), mapped));
            }
        }
        retained
    });
    assert_eq!(
        results,
        [
            vec![((1, 1, 0, PIXELS), None); 8],
            vec![((1, 1, 0, PIXELS), None); 8]
        ]
    );
}

#[test]
fn retry_after_validation_rereads_the_corrected_file() {
    let results = both(|root, l| {
        root.atlas(BAD, PNG, "");
        validation(l.atlas(BAD).unwrap_err(), root, BAD, "帧列表为空");
        root.copy(SMALL, PNG);
        root.atlas(BAD, PNG, FRAME);
        let expected = root.server().load_image(PNG).unwrap();
        assert_eq!((expected.width, expected.height), (8, 8));
        let h = l.atlas(BAD).unwrap();
        assert_eq!(l.atlas(BAD).unwrap(), h);
        let img = l.atlases().expect(h).image;
        assert_eq!(l.images().handle_by_path(PNG), Some(img));
        let loaded = l.images().expect(img);
        (
            loaded.width,
            loaded.height,
            loaded.rgba.len(),
            loaded.rgba == expected.rgba,
        )
    });
    assert_eq!(results, [(8, 8, 256, true); 2]);
}

#[test]
fn corrected_metadata_reuses_one_image_and_successful_hits_need_no_files() {
    both(|root, l| {
        root.atlas(BAD, PNG, "");
        validation(l.atlas(BAD).unwrap_err(), root, BAD, "帧列表为空");
        root.copy(ATLAS, BAD);
        let atlas = l.atlas(BAD).unwrap();
        let clip = l.clip(atlas, BITE).unwrap();
        let image = l.atlases().expect(atlas).image;
        for path in [BAD, PNG, BITE] {
            std::fs::remove_file(root.path(path)).unwrap();
        }
        assert_eq!(l.atlas(BAD).unwrap(), atlas);
        assert_eq!(l.clip(atlas, BITE).unwrap(), clip);
        assert_eq!(l.names(atlas, clip), NAMES);
        assert_eq!(l.images().handle_by_path(PNG), Some(image));
        assert_eq!(l.counts(), (1, 1, 1, PIXELS));
    });
}

#[test]
fn manual_path_entry_needs_explicit_binding() {
    let root = Root::new();
    let mut w = World::new();
    w.resources.insert(root.server());
    let a = load_atlas_into(&mut w, ATLAS).unwrap();
    let mut clips = Assets::default();
    let manual = AnimationClip {
        atlas: None,
        name: "manual".into(),
        looping: false,
        frames: vec![trellia_gfx::AnimationFrame {
            atlas_frame: 0,
            duration_ticks: 1,
            event: None,
        }],
    };
    let anonymous = clips.add(manual.clone());
    assert!(clips.handle_by_path(BITE).is_none());
    let named = clips.add_with_path(BITE, manual);
    assert_ne!(anonymous, named);
    w.resources.insert(clips);
    let result = load_clip_into(&mut w, a, BITE);
    let clips = w.resources.expect::<Assets<AnimationClip>>();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips.handle_by_path(BITE), Some(named));
    assert_eq!(clips.expect(named), clips.expect(anonymous));
    validation(result.unwrap_err(), &root, BITE, "绑定");
}

#[path = "d1_assets/d2.rs"]
mod d2;

#[path = "d1_assets/temp_roots.rs"]
mod temp_roots;
