//! D5 生命周期对照，仅观察 CPU 与 egui 增量（UC-22、24、30～32）。
#![forbid(unsafe_code)]
#[path = "../src/paint.rs"]
mod paint;
#[path = "d3_textures/probe.rs"]
mod probe;

use probe::{Probe, add};
use trellia_assets::{Assets, ImageIssue};
use trellia_core::Vec2;
use trellia_egui::{TextureIssue, TextureLimits, TextureReason, TextureStage};
use trellia_gfx::{DrawList, Layer, Rect};

#[test]
fn fixed_groups_stay_resident_across_twenty_switches_blank_and_reentry() {
    let mut images = Assets::default();
    let keys = [2, 1, 2, 3, 1024, 2048, 4096, 4096].map(|w| add(&mut images, w, 1));
    let mut p = Probe::default();
    let mut requests = 0;
    let bytes: usize = images.iter().map(|(_, i)| i.rgba.len()).sum();
    for round in 0..=20 {
        for (limit, group) in [
            (2048, &keys[..1]),
            (4096, &keys[1..]),
            (2048, &keys[..1]),
            (2048, &[][..]),
        ] {
            let t = p.run(Some(&images), group, Some(limit), true);
            assert_eq!(t.limits.len(), 2);
            assert_eq!(t.meshes.len(), group.len());
            assert!(t.issues.is_empty());
            requests += t.requests.len();
            if round > 0 {
                assert!(t.requests.is_empty());
            }
        }
        assert_eq!((images.len(), p.cache.requested.len(), requests), (8, 8, 8));
        assert_eq!(
            images.iter().map(|(_, i)| i.rgba.len()).sum::<usize>(),
            bytes
        );
        assert_eq!(
            p.cache
                .requested
                .values()
                .map(|x| x.texture.byte_size())
                .sum::<usize>(),
            bytes
        );
    }
    assert!(
        p.run(Some(&images), &keys, Some(4096), true)
            .requests
            .is_empty()
    );
}

#[test]
fn fresh_context_reissues_pixels_and_hot_empty_buffer_is_not_residency() {
    let mut images = Assets::default();
    let keys = [1, 2, 3, 4, 5, 6, 7, 4096].map(|w| add(&mut images, w, 1));
    let mut hot = Probe::default();
    let first = hot.run(Some(&images), &keys, Some(4096), true);
    assert_eq!(first.requests.len(), 8);
    let mut cold = Probe::default();
    let again = cold.run(Some(&images), &keys, Some(4096), true);
    assert_eq!((again.requests.len(), again.meshes.len()), (8, 8));
    let k = keys[0];
    let id = hot.cache.requested[&k].texture.id();
    let original = std::mem::take(&mut images.get_mut(k).unwrap().rgba);
    for p in [&mut hot, &mut Probe::default()] {
        let invalid = p.run(Some(&images), &[k], Some(2048), true);
        assert_eq!(
            invalid.issues[&k].reason,
            TextureReason::Invalid(ImageIssue::RgbaLength {
                expected: 4,
                actual: 0
            })
        );
        assert_eq!(
            (
                invalid.requests.len(),
                invalid.meshes.len(),
                invalid.placeholders
            ),
            (0, 0, 1)
        );
    }
    images.get_mut(k).unwrap().rgba = original;
    let repaired = hot.run(Some(&images), &[k], Some(2048), true);
    assert_eq!(repaired.meshes, [(id, 4)]);
    assert!(repaired.requests.is_empty());
}

#[test]
fn new_anonymous_handles_grow_until_last_texture_handle_drops() {
    let ctx = egui::Context::default();
    let mut cache = paint::TextureCache::default();
    let mut images = Assets::default();
    let limits = TextureLimits {
        reported_max_side: None,
        effective_max_side: 2048,
    };
    let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
    for n in 1..=20 {
        let key = add(&mut images, 2, 1);
        assert_eq!(images.path_by_handle(key), None);
        let mut list = DrawList::default();
        list.sprite(Layer::WORLD, 0., key, rect, rect);
        let commands = list.sorted();
        let mut out = ctx.run_ui(Default::default(), |_| {
            assert!(
                cache
                    .prepare(&ctx, commands, Some(&images), limits)
                    .is_empty()
            );
            assert!(cache.prepare(&ctx, &[], Some(&images), limits).is_empty());
        });
        let id = cache.requested[&key].texture.id();
        assert_eq!(out.textures_delta.set[&id].len(), 1);
        assert!(out.textures_delta.free.is_empty());
        out.textures_delta.clear();
        assert_eq!((images.len(), cache.requested.len()), (n, n));
    }
    let keep = cache.requested.values().next().unwrap().texture.clone();
    let manager = ctx.tex_manager();
    drop(cache);
    let mut freed = manager.write().take_delta();
    assert_eq!(freed.free.len(), 19);
    assert!(manager.read().meta(keep.id()).is_some());
    freed.clear();
    drop(keep);
    let mut last = manager.write().take_delta();
    assert_eq!(last.free.len(), 1);
    last.clear();
    assert_eq!(images.iter().map(|(_, i)| i.rgba.len()).sum::<usize>(), 160);
}
