//! D3 纹理上限、提交边界和失败诊断（UC-20、24、30～32）。
#![forbid(unsafe_code)]

#[path = "../src/paint.rs"]
mod paint;
#[path = "d3_textures/probe.rs"]
mod probe;

use probe::{Probe, add};
use trellia_assets::ImageIssue;
use trellia_assets::{AssetError, AssetServer, Assets, Image};
use trellia_core::App;
use trellia_egui::{TextureIssue, TextureLimits, TextureReason, TextureStage};

#[test]
fn raw_report_is_distinct_from_effective_limit_and_survives_relayout() {
    let mut p = Probe::default();
    for (report, effective) in [
        (None, 2048),
        (Some(4096), 4096),
        (None, 4096),
        (Some(2048), 2048),
        (None, 2048),
    ] {
        let t = p.run(None, &[], report, true);
        assert_eq!(t.limits, [(report, effective), (None, effective)]);
        assert!(t.issues.is_empty());
    }
    assert_eq!(
        Probe::default().run(None, &[], None, false).limits,
        [(None, 2048)]
    );
}

#[test]
fn both_axes_at_and_below_limits_submit_one_texture() {
    for side in [2048, 4096] {
        for n in [side - 1, side] {
            for (w, h) in [(n, 1), (1, n)] {
                let mut images = Assets::default();
                let key = add(&mut images, w, h);
                let mut p = Probe::default();
                let t = p.run(Some(&images), &[key], Some(side as usize), false);
                assert!(t.issues.is_empty());
                assert_eq!(p.cache.requested.len(), 1);
                let id = p.cache.requested[&key].texture.id();
                assert_eq!(t.requests, [(id, [w as usize, h as usize])]);
                assert_eq!(t.meshes, [(id, 4)]);
                assert_eq!(t.invalid_uv, 0);
            }
        }
    }
}

#[test]
fn shared_images_keep_batch_order_across_relayout_and_repeated_frames() {
    let mut images = Assets::default();
    let a = add(&mut images, 2, 1);
    let b = add(&mut images, 1, 2);
    let mut p = Probe::default();
    for frame in 0..3 {
        let t = p.run(
            Some(&images),
            &[a, a, b, a],
            (frame == 0).then_some(2048),
            true,
        );
        assert!(t.issues.is_empty());
        assert_eq!(t.limits.len(), 2);
        assert_eq!(p.cache.requested.len(), 2);
        let (x, y) = (
            p.cache.requested[&a].texture.id(),
            p.cache.requested[&b].texture.id(),
        );
        assert_ne!(x, y);
        assert_eq!(t.meshes, [(x, 8), (y, 4), (x, 4)]);
        if frame == 0 {
            assert_eq!(t.requests.len(), 2);
            assert!(t.requests.contains(&(x, [2, 1])));
            assert!(t.requests.contains(&(y, [1, 2])));
        } else {
            assert!(t.requests.is_empty());
        }
    }
}

#[test]
fn byte_count_overflow_is_exercised_without_allocating_pixels() {
    let bytes = |w: u32, h: u32| (w as usize).checked_mul(h as usize)?.checked_mul(4);
    assert_eq!(bytes(4096, 2768), Some(45_350_912));
    assert_eq!(bytes(0, 1), Some(0));
    assert_eq!(bytes(u32::MAX, u32::MAX), None);
    let side = 1_u32 << 31;
    assert_eq!(u128::from(side) * u128::from(side) * 4, 1_u128 << 64);
    assert_eq!(bytes(side, side), None);
    assert_eq!(
        (side as usize).wrapping_mul(side as usize).wrapping_mul(4),
        0
    );
}

#[test]
fn required_missing_or_undecodable_png_reports_path_before_native_startup() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let server = AssetServer::with_root(&root);
    let mut app = App::new();
    for (file, missing) in [
        ("demo/d3-missing.png", true),
        ("demo/walker.atlas.ron", false),
    ] {
        let err = server.load_image(file).err().unwrap();
        match &err {
            AssetError::Io { path, .. } if missing => assert_eq!(path, &root.join(file)),
            AssetError::Image { path, .. } if !missing => assert_eq!(path, &root.join(file)),
            _ => panic!("{err}"),
        }
        app.record_startup_error(err);
    }
    let error = trellia_egui::run(app, Default::default())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("启动失败")
            && error.contains("d3-missing.png")
            && error.contains("walker.atlas.ron"),
        "{error}"
    );
}

#[test]
fn discarding_pending_delta_leaves_a_cached_id_without_any_device() {
    let mut images = Assets::default();
    let key = add(&mut images, 4, 4);
    let mut p = Probe::default();
    let first = p.run(Some(&images), &[key], Some(2048), false);
    let id = p.cache.requested[&key].texture.id();
    assert_eq!(first.requests, [(id, [4, 4])]);
    // 探针清除了首帧增量，无 GL 消费者。第二帧仍引用该 ID，不能据此推断设备状态。
    let next = p.run(Some(&images), &[key], None, false);
    assert!(next.requests.is_empty());
    assert_eq!(next.meshes, [(id, 4)]);
    assert_eq!(p.cache.requested[&key].texture.id(), id);
}

#[test]
fn absent_handle_can_be_registered_and_retried_on_the_next_frame() {
    let mut images = Assets::default();
    let key = add(&mut Assets::default(), 1, 1);
    let mut p = Probe::default();
    let empty = p.run(Some(&images), &[key], Some(2048), false);
    assert!(empty.requests.is_empty() && empty.meshes.is_empty() && p.cache.requested.is_empty());
    let registered = add(&mut images, 2, 2);
    assert_eq!(registered, key);
    let retry = p.run(Some(&images), &[registered], None, false);
    assert_eq!(
        retry.requests,
        [(p.cache.requested[&key].texture.id(), [2, 2])]
    );
    assert_eq!(retry.meshes, [(p.cache.requested[&key].texture.id(), 4)]);
}

fn rejected(
    images: Option<&Assets<Image>>,
    key: probe::Key,
    limit: Option<usize>,
    reason: TextureReason,
) -> bool {
    let mut p = Probe::default();
    let t = p.run(images, &[key], limit, false);
    let issue = &t.issues[&key];
    assert_eq!(issue.stage, TextureStage::Submission);
    assert_eq!(issue.reason, reason);
    assert_eq!(issue.handle, Some(key));
    assert_eq!(issue.limits.reported_max_side, limit);
    t.requests.is_empty()
        && p.cache.requested.is_empty()
        && t.meshes.is_empty()
        && t.placeholders == 1
}

#[test]
fn reject_excess_width() {
    let results = [2048, 4096].map(|side| {
        let mut images = Assets::default();
        let key = add(&mut images, side + 1, 1);
        rejected(
            Some(&images),
            key,
            Some(side as usize),
            TextureReason::Invalid(ImageIssue::SideLimit {
                max_side: side as usize,
            }),
        )
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn reject_excess_height() {
    let results = [2048, 4096].map(|side| {
        let mut images = Assets::default();
        let key = add(&mut images, 1, side + 1);
        rejected(
            Some(&images),
            key,
            Some(side as usize),
            TextureReason::Invalid(ImageIssue::SideLimit {
                max_side: side as usize,
            }),
        )
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn unknown_then_known_must_not_poison_cache() {
    let mut images = Assets::default();
    let key = add(&mut images, 2049, 1);
    let mut p = Probe::default();
    let first = p.run(Some(&images), &[key], None, false);
    let clean = p.cache.requested.is_empty();
    let next = p.run(Some(&images), &[key], Some(4096), false);
    assert!(
        clean
            && first.issues[&key].limits.reported_max_side.is_none()
            && first.placeholders == 1
            && first.requests.is_empty()
            && first.meshes.is_empty()
    );
    assert_eq!(
        next.requests,
        [(p.cache.requested[&key].texture.id(), [2049, 1])]
    );
    assert_eq!(next.meshes, [(p.cache.requested[&key].texture.id(), 4)]);
}

#[test]
fn reject_zero_sides() {
    let results = [(0, 1), (1, 0), (0, 0)].map(|(w, h)| {
        let mut images = Assets::default();
        let key = add(&mut images, w, h);
        rejected(
            Some(&images),
            key,
            Some(2048),
            TextureReason::Invalid(ImageIssue::ZeroSide),
        )
    });
    assert_eq!(results, [true; 3]);
}

#[test]
fn reject_malformed_rgba_and_retry() {
    let results = [3, 5].map(|len| {
        let mut images = Assets::default();
        let key = images.add(Image {
            width: 1,
            height: 1,
            rgba: vec![0; len],
        });
        let mut p = Probe::default();
        let bad = p.run(Some(&images), &[key], Some(2048), false);
        let clean =
            p.cache.requested.is_empty() && bad.requests.is_empty() && bad.meshes.is_empty();
        images.get_mut(key).unwrap().rgba = vec![255; 4];
        let ok = p.run(Some(&images), &[key], None, false);
        assert_eq!(
            ok.requests,
            [(p.cache.requested[&key].texture.id(), [1, 1])]
        );
        assert_eq!(ok.meshes, [(p.cache.requested[&key].texture.id(), 4)]);
        clean
            && bad.placeholders == 1
            && bad.issues[&key].reason
                == TextureReason::Invalid(ImageIssue::RgbaLength {
                    expected: 4,
                    actual: len,
                })
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn report_missing_table() {
    let key = add(&mut Assets::default(), 1, 1);
    assert!(rejected(None, key, Some(2048), TextureReason::MissingTable));
}

#[test]
fn report_missing_handle() {
    let key = add(&mut Assets::default(), 1, 1);
    assert!(rejected(
        Some(&Assets::default()),
        key,
        Some(2048),
        TextureReason::MissingImage
    ));
}

#[test]
fn isolate_invalid_images_in_mixed_frames() {
    let mut images = Assets::default();
    let a = add(&mut images, 1, 1);
    let bad = add(&mut images, 2049, 1);
    let b = add(&mut images, 1, 2);
    let mut p = Probe::default();
    let results = [Some(2048), None].map(|limit| {
        let t = p.run(Some(&images), &[a, bad, bad, b, a], limit, true);
        let (Some(x), Some(y)) = (p.cache.requested.get(&a), p.cache.requested.get(&b)) else {
            return false;
        };
        t.issues.len() == 1
            && t.issues[&bad].reason
                == TextureReason::Invalid(ImageIssue::SideLimit { max_side: 2048 })
            && t.order
                == [
                    Some(x.texture.id()),
                    None,
                    None,
                    Some(y.texture.id()),
                    Some(x.texture.id()),
                ]
            && t.limits.len() == 2
            && !p.cache.requested.contains_key(&bad)
            && t.requests.len() == if limit.is_some() { 2 } else { 0 }
            && t.meshes
                == [
                    (x.texture.id(), 4),
                    (y.texture.id(), 4),
                    (x.texture.id(), 4),
                ]
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn stricter_report_must_not_draw_an_incompatible_cached_texture() {
    let mut images = Assets::default();
    let key = add(&mut images, 4096, 1);
    let mut p = Probe::default();
    let first = p.run(Some(&images), &[key], Some(4096), false);
    assert_eq!(first.requests.len(), 1);
    let next = p.run(Some(&images), &[key], Some(2048), true);
    assert!(
        next.issues.len() == 1
            && next.placeholders == 1
            && next.issues[&key].reason
                == TextureReason::Invalid(ImageIssue::SideLimit { max_side: 2048 })
            && next.requests.is_empty()
            && next.meshes.is_empty()
    );
}

#[test]
fn cached_texture_cannot_silently_mask_a_missing_source() {
    let mut images = Assets::default();
    let key = add(&mut images, 2, 1);
    let empty = Assets::default();
    let results = [None, Some(&empty)].map(|source| {
        let mut p = Probe::default();
        let first = p.run(Some(&images), &[key], Some(2048), false);
        assert_eq!(first.requests.len(), 1);
        let next = p.run(source, &[key, key], None, true);
        next.issues.len() == 1
            && next.placeholders == 2
            && next.requests.is_empty()
            && next.meshes.is_empty()
            && next.issues[&key].reason
                == if source.is_none() {
                    TextureReason::MissingTable
                } else {
                    TextureReason::MissingImage
                }
    });
    assert_eq!(results, [true; 2]);
}

#[test]
fn d4_same_handle_new_size_and_then_invalid_rgba() {
    let mut images = Assets::default();
    let key = add(&mut images, 4096, 1);
    let mut p = Probe::default();
    p.run(Some(&images), &[key], Some(4096), false);
    let old = p.cache.requested[&key].texture.id();
    let img = images.get_mut(key).unwrap();
    img.width = 8;
    img.rgba.truncate(32);
    let changed = p.run(Some(&images), &[key, key], Some(2048), false);
    let id = p.cache.requested[&key].texture.id();
    eprintln!(
        "old={old:?} new={id:?} size={:?}",
        p.cache.requested[&key].texture.size()
    );
    images.get_mut(key).unwrap().rgba.pop();
    let invalid = p.run(Some(&images), &[key, key], None, false);
    assert_ne!(old, id);
    assert_eq!(
        invalid.issues[&key].reason,
        TextureReason::Invalid(ImageIssue::RgbaLength {
            expected: 32,
            actual: 31
        })
    );
    assert_eq!(invalid.placeholders, 2);
    assert_eq!(changed.requests, [(id, [8, 1])]);
    assert_eq!(changed.meshes, [(id, 8)]);
    assert!(invalid.requests.is_empty() && invalid.meshes.is_empty());
}

#[test]
fn d4_valid_first_mixed_commands_follow_current_limit() {
    let mut images = Assets::default();
    let keys = [1, 2, 3, 1024, 2048, 4096, 4096].map(|width| add(&mut images, width, 1));
    let mut p = Probe::default();
    let rows = [2048, 4096, 2048].map(|side| {
        let t = p.run(Some(&images), &keys, Some(side), false);
        assert_eq!(t.placeholders, if side == 2048 { 2 } else { 0 });
        (t.requests.len(), t.meshes.len(), t.issues.len())
    });
    assert_eq!(rows, [(5, 5, 2), (2, 7, 0), (0, 5, 2)]);
}
