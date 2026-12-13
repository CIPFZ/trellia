//! UC-21、24、25、27、32。校验提交给 Painter 的实际形状及跨遍所有权。
use crate::paint::{Mapper, TextureCache, paint};
use crate::{Assets, Image, TextureLimits};
use egui::{Color32, Mesh, Pos2, Shape, TextureId, epaint::ClippedShape};
use trellia_core::Vec2;
use trellia_gfx::{Color, DrawList, Layer, Rect, Viewport};

type Key = trellia_assets::Handle<Image>;

fn image(w: u32) -> Image {
    Image {
        width: w,
        height: 2,
        rgba: vec![255; w as usize * 8],
    }
}

fn render(
    ctx: &egui::Context,
    cache: &mut TextureCache,
    images: &Assets<Image>,
    list: &mut DrawList,
    side: usize,
) -> (Vec<ClippedShape>, usize, usize) {
    let mut errors = 0;
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let limits = TextureLimits {
            reported_max_side: Some(side),
            effective_max_side: side,
        };
        let cmds = list.sorted();
        errors = cache.prepare(ctx, cmds, Some(images), limits).len();
        let mut viewport = Viewport::new(Vec2::splat(256.));
        viewport.offset_px = Vec2::new(6., 10.);
        viewport.scale = 3.;
        let map = Mapper {
            viewport,
            pixels_per_point: 2.,
        };
        let clip = egui::Rect::from_min_max(Pos2::new(2., 4.), Pos2::new(99., 101.));
        paint(&ui.painter().with_clip_rect(clip), cmds, map, cache);
    });
    let requests = out
        .textures_delta
        .set
        .keys()
        .filter(|id| **id != TextureId::default())
        .count();
    out.textures_delta.clear();
    (out.shapes, errors, requests)
}

fn sprite(list: &mut DrawList, key: Key) {
    let src = Rect::from_min_size(Vec2::new(1., 0.), Vec2::new(2., 1.));
    let dst = Rect::from_min_size(Vec2::new(2., 4.), Vec2::new(8., 6.));
    list.sprite(Layer(0), 0., key, src, dst)
        .flip_x(true)
        .tint(Color::rgba(0.25, 0.5, 0.75, 0.5));
}
fn expected(id: TextureId, count: usize) -> Mesh {
    let mut m = Mesh::with_texture(id);
    for _ in 0..count {
        m.add_rect_with_uv(
            egui::Rect::from_min_max(Pos2::new(6., 11.), Pos2::new(18., 20.)),
            egui::Rect::from_min_max(Pos2::new(0.75, 0.), Pos2::new(0.25, 0.5)),
            Color32::from(egui::Rgba::from_rgba_unmultiplied(0.25, 0.5, 0.75, 0.5)),
        );
    }
    m
}
fn check(s: &ClippedShape, id: TextureId, count: usize) {
    assert_eq!(
        s.clip_rect,
        egui::Rect::from_min_max(Pos2::new(2., 4.), Pos2::new(99., 101.))
    );
    let Shape::Mesh(m) = &s.shape else {
        panic!("expected mesh")
    };
    assert!(m.is_valid());
    assert_eq!(**m, expected(id, count));
}

#[test]
fn e4_empty_single_and_alternating_runs_match_every_vertex_and_index() {
    let ctx = egui::Context::default();
    let mut cache = TextureCache::default();
    let mut images = Assets::default();
    let keys = [images.add(image(4)), images.add(image(4))];
    let mut list = DrawList::default();
    assert!(render(&ctx, &mut cache, &images, &mut list, 4).0.is_empty());
    sprite(&mut list, keys[0]);
    let (first, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 4);
    assert_eq!((first.len(), errors, writes), (1, 0, 1));
    let id = cache.requested[&keys[0]].texture.id();
    for run in [1_usize, 2, 3, 64, 65, 512, 513, 1000] {
        list.clear();
        for i in 0..1000 {
            sprite(&mut list, keys[i / run % 2]);
        }
        let (out, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 4);
        assert_eq!(
            (out.len(), errors, writes),
            (1000_usize.div_ceil(run), 0, usize::from(run == 1))
        );
        for (i, s) in out.iter().enumerate() {
            check(
                s,
                cache.requested[&keys[i % 2]].texture.id(),
                run.min(1000 - i * run),
            );
        }
        check(&first[0], id, 1);
    }
}

#[test]
fn e4_rect_circle_text_and_invalid_image_each_break_a_run() {
    let ctx = egui::Context::default();
    let mut cache = TextureCache::default();
    let mut images = Assets::default();
    let ok = images.add(image(4));
    let mut invalid = image(4);
    invalid.rgba.pop();
    let bad = images.add(invalid);
    let mut list = DrawList::default();
    for n in 1..=5 {
        for _ in 0..n {
            sprite(&mut list, ok);
        }
        match n {
            1 => list.rect(
                Layer(0),
                Rect::from_min_size(Vec2::ZERO, Vec2::splat(4.)),
                Color::WHITE,
            ),
            2 => list.circle(Layer(0), Vec2::ONE, 2., Color::BLACK),
            3 => list.text(Layer(0), Vec2::ONE, "E4", 12., Color::WHITE),
            4 => sprite(&mut list, bad),
            _ => {}
        }
    }
    let (held, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 4);
    assert_eq!((held.len(), errors, writes), (11, 1, 1));
    for (n, i) in [0, 2, 4, 6, 10].into_iter().enumerate() {
        check(&held[i], cache.requested[&ok].texture.id(), n + 1);
    }
    assert!(matches!(held[1].shape, Shape::Rect(_)));
    assert!(matches!(held[3].shape, Shape::Circle(_)));
    assert!(matches!(held[5].shape, Shape::Text(_)));
    assert!(matches!(&held[7].shape,Shape::Rect(r) if r.fill==Color32::from_rgb(224,32,160)));
    assert!(matches!(held[8].shape, Shape::LineSegment { .. }));
    assert!(matches!(held[9].shape, Shape::LineSegment { .. }));
    let (again, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 4);
    assert_eq!((errors, writes), (1, 0));
    assert_eq!(held, again);
}

#[test]
fn e4_limit_drop_isolates_old_binding_then_recovers_without_reupload() {
    let ctx = egui::Context::default();
    let mut cache = TextureCache::default();
    let mut images = Assets::default();
    let a = images.add(image(4));
    let b = images.add(image(8));
    let mut list = DrawList::default();
    for k in [a, a, b, a, a] {
        sprite(&mut list, k);
    }
    let (held, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 8);
    assert_eq!((held.len(), errors, writes), (3, 0, 2));
    let (small, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 4);
    assert_eq!((small.len(), errors, writes), (5, 1, 0));
    assert!(matches!(&small[1].shape, Shape::Rect(r) if r.fill == Color32::from_rgb(224,32,160)));
    assert!(matches!(small[2].shape, Shape::LineSegment { .. }));
    assert!(matches!(small[3].shape, Shape::LineSegment { .. }));
    for i in [0, 4] {
        check(&small[i], cache.requested[&a].texture.id(), 2);
    }
    let (again, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 8);
    assert_eq!((errors, writes), (0, 0));
    assert_eq!(held, again);
    *images.get_mut(b).unwrap() = image(4);
    let (changed, errors, writes) = render(&ctx, &mut cache, &images, &mut list, 8);
    assert_eq!((errors, writes), (0, 1));
    assert_ne!(held[1], changed[1]);
    check(&changed[1], cache.requested[&b].texture.id(), 1);
}

#[test]
fn e4_reselection_changes_only_next_outer_frame_and_preserves_prior_meshes() {
    use crate::{App, EguiApp, RodioBackend, TexturePreflight};
    use trellia_core::{Stage, Time};
    use trellia_gfx::GfxPlugin;
    for passes in [1_usize, 2, 4] {
        let mut app = App::new();
        let mut images = Assets::default();
        let keys = [images.add(image(4)), images.add(image(4))];
        app.add_plugin(GfxPlugin::new(Vec2::splat(256.)))
            .insert_resource(keys)
            .insert_resource(images)
            .insert_resource(0_usize)
            .insert_resource(TexturePreflight(|w, _| {
                *w.resources.expect_mut::<usize>() += 1;
                Ok(())
            }))
            .add_system(Stage::Render, |w| {
                let i = *w.resources.expect::<usize>() - 1;
                let key = w.resources.expect::<[Key; 2]>()[i];
                for _ in 0..3 {
                    sprite(w.resources.expect_mut::<DrawList>(), key);
                }
            });
        let mut b = EguiApp::with_audio(app, String::new(), RodioBackend::silent());
        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.max_passes = passes.try_into().unwrap());
        ctx.add_plugin(trellia_scene::EguiInput::default());
        let mut history = Vec::new();
        for frame in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let pass = ctx.current_pass_index();
                assert_eq!(b.run_pass(ui, Time::FIXED_DT), (pass == 0).then_some(false));
                let layer = ui.painter().layer_id();
                let shapes = ctx.graphics(|g| {
                    g.get(layer)
                        .unwrap()
                        .all_entries()
                        .cloned()
                        .collect::<Vec<_>>()
                });
                if pass > 0 {
                    assert_eq!(history.last(), Some(&shapes));
                }
                history.push(shapes);
                if frame == 0 && pass == 0 {
                    TexturePreflight::request(b.app.world_mut());
                }
                if pass + 1 < passes {
                    ctx.request_discard("E4");
                }
            });
            let requests = out
                .textures_delta
                .set
                .keys()
                .filter(|id| **id != TextureId::default())
                .count();
            out.textures_delta.clear();
            assert_eq!(requests, usize::from(frame < 2));
            assert_eq!(out.platform_output.num_completed_passes, passes);
            assert_eq!(
                b.app.world().resources.expect::<Time>().fixed_tick,
                frame + 1
            );
            assert_eq!(
                *b.app.world().resources.expect::<usize>(),
                if frame == 0 { 1 } else { 2 }
            );
        }
        for (i, shapes) in history.iter().enumerate() {
            let Shape::Mesh(m) = &shapes.last().unwrap().shape else {
                panic!("mesh")
            };
            let k = keys[usize::from(i >= passes)];
            assert_eq!(m.texture_id, b.textures.requested[&k].texture.id());
            assert_eq!((m.vertices.len(), m.indices.len()), (12, 18));
        }
        assert_ne!(history[0], history[passes]);
        assert_eq!(history[passes], history[passes * 2]);
    }
}
