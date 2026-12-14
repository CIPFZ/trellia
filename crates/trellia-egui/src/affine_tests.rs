//! UC-20、21、24、32。检查实际提交给 egui 的形状，不依赖设备。
use crate::paint::{Mapper, TextureCache, paint, to_color32};
use crate::{TextureDiagnostics, TextureLimits};
use egui::{Shape, TextureId, epaint::ClippedShape, pos2};
use trellia_assets::{Assets, Handle, Image};
use trellia_core::Vec2;
use trellia_gfx::{AffineQuad, Color, DrawList, Layer, Rect, Viewport};

fn image() -> Image {
    Image {
        width: 8,
        height: 4,
        rgba: vec![255; 128],
    }
}
fn src() -> Rect {
    Rect::from_min_size(Vec2::new(2., 1.), Vec2::new(4., 2.))
}
fn quad() -> AffineQuad {
    AffineQuad {
        origin: Vec2::new(100., 60.),
        u: Vec2::new(8., 3.),
        v: Vec2::new(-6., 4.),
    }
}
fn submit(list: &mut DrawList, k: Handle<Image>, r: Rect, q: AffineQuad) {
    list.affine(Layer::WORLD, 0., k, r, q, Color::rgba(0.25, 0.5, 0.75, 0.5));
}
#[derive(Default)]
struct Fixture {
    ctx: egui::Context,
    cache: TextureCache,
    diagnostics: TextureDiagnostics,
    images: Assets<Image>,
}
impl Fixture {
    fn render(&mut self, list: &mut DrawList, side: usize) -> (Vec<ClippedShape>, usize, usize) {
        let mut warnings = 0;
        let mut out = self.ctx.run_ui(Default::default(), |ui| {
            let limits = TextureLimits {
                reported_max_side: Some(side),
                effective_max_side: side,
            };
            let cmds = list.sorted();
            warnings += self.diagnostics.update(self.cache.prepare(
                &self.ctx,
                cmds,
                Some(&self.images),
                limits,
            ));
            let mut viewport = Viewport::new(Vec2::splat(256.));
            viewport.offset_px = Vec2::new(6., 10.);
            viewport.scale = 3.;
            let map = Mapper {
                viewport,
                pixels_per_point: 2.,
            };
            let clip = map.rect(viewport.logical_rect());
            let errors = paint(&ui.painter().with_clip_rect(clip), cmds, map, &self.cache);
            warnings += self.diagnostics.update_draw(errors);
        });
        let writes = out
            .textures_delta
            .set
            .keys()
            .filter(|id| **id != TextureId::default())
            .count();
        out.textures_delta.clear();
        (out.shapes, warnings, writes)
    }
}
fn mesh(s: &ClippedShape) -> &egui::Mesh {
    let Shape::Mesh(m) = &s.shape else {
        panic!("{s:?}")
    };
    assert!(m.is_valid());
    assert!(
        m.vertices
            .iter()
            .all(|v| v.pos.is_finite() && v.uv.is_finite())
    );
    m
}
#[test]
fn affine_only_mirrors_keep_uv_corners_and_winding() {
    let mut f = Fixture::default();
    let k = f.images.add(image());
    let mut list = DrawList::default();
    let variants = [
        quad(),
        AffineQuad {
            u: -quad().u,
            ..quad()
        },
        AffineQuad {
            v: -quad().v,
            ..quad()
        },
    ];
    for q in variants {
        submit(&mut list, k, src(), q)
    }
    let (out, w, r) = f.render(&mut list, 8);
    assert_eq!((out.len(), w, r), (1, 0, 1));
    assert_eq!(
        out[0].clip_rect,
        egui::Rect::from_min_max(pos2(3., 5.), pos2(387., 389.))
    );
    let m = mesh(&out[0]);
    assert_eq!(m.texture_id, f.cache.requested[&k].texture.id());
    assert_eq!(
        m.indices,
        [0, 1, 2, 2, 1, 3, 4, 6, 5, 5, 6, 7, 8, 10, 9, 9, 10, 11]
    );
    assert_eq!(m.vertices.len(), 12);
    for (vs, q) in m.vertices.as_chunks::<4>().0.iter().zip(variants) {
        for ((v, p), uv) in vs.iter().zip(q.corners()).zip([
            pos2(0.25, 0.25),
            pos2(0.75, 0.25),
            pos2(0.25, 0.75),
            pos2(0.75, 0.75),
        ]) {
            assert_eq!(v.pos, pos2(3. + p.x * 1.5, 5. + p.y * 1.5));
            assert_eq!(v.uv, uv);
            assert_eq!(v.color, to_color32(Color::rgba(0.25, 0.5, 0.75, 0.5)));
        }
    }
    let (held, w, r) = f.render(&mut list, 8);
    assert_eq!((held, w, r), (out, 0, 0));
}
#[test]
fn same_texture_mixes_but_never_crosses_a_boundary() {
    let mut f = Fixture::default();
    let a = f.images.add(image());
    let b = f.images.add(image());
    let mut list = DrawList::default();
    list.sprite(Layer::WORLD, 0., a, src(), src()).flip_x(true);
    for k in [a, b, a] {
        submit(&mut list, k, src(), quad())
    }
    list.rect(Layer::WORLD, src(), Color::BLACK);
    submit(&mut list, a, src(), quad());
    list.circle(Layer::WORLD, Vec2::ONE, 1., Color::WHITE);
    submit(&mut list, a, src(), quad());
    list.text(Layer::WORLD, Vec2::ZERO, "hi", 12., Color::WHITE);
    submit(&mut list, a, src(), quad());
    let (out, w, r) = f.render(&mut list, 8);
    assert_eq!((out.len(), w, r), (9, 0, 2));
    assert_eq!(mesh(&out[0]).indices, [0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7]);
    for (i, k) in [(0, a), (1, b), (2, a), (4, a), (6, a), (8, a)] {
        assert_eq!(mesh(&out[i]).texture_id, f.cache.requested[&k].texture.id())
    }
    assert!(matches!(out[3].shape, Shape::Rect(_)));
    assert!(matches!(out[5].shape, Shape::Circle(_)));
    assert!(matches!(out[7].shape, Shape::Text(_)));
}
#[test]
fn bad_regions_are_local_and_diagnostics_reset() {
    let mut f = Fixture::default();
    let k = f.images.add(image());
    let mut list = DrawList::default();
    for bad in [
        Rect::default(),
        src().translate(Vec2::new(-3., 0.)),
        src().translate(Vec2::new(0., 2.)),
        Rect {
            min: src().max,
            max: src().min,
        },
        Rect {
            min: Vec2::splat(f32::NAN),
            ..src()
        },
        Rect {
            max: Vec2::splat(f32::INFINITY),
            ..src()
        },
    ] {
        list.clear();
        for r in [src(), bad, src()] {
            submit(&mut list, k, r, quad())
        }
        for i in 0..2 {
            let (out, w, _) = f.render(&mut list, 8);
            assert_eq!((out.len(), w), (5, usize::from(i == 0)));
            assert_eq!(mesh(&out[0]), mesh(&out[4]));
            let error = mesh(&out[1]);
            assert_eq!(error.texture_id, TextureId::default());
            assert_eq!(error.vertices[3].pos, pos2(156., 105.5));
            assert!(
                matches!(out[2].shape, Shape::LineSegment { .. })
                    && matches!(out[3].shape, Shape::LineSegment { .. })
            );
            assert!(f.diagnostics.get(k).is_none());
        }
        list.clear();
        submit(&mut list, k, src(), quad());
        assert_eq!(f.render(&mut list, 8).0.len(), 1);
    }
}
#[test]
fn invalid_geometry_is_skipped_but_subpixel_quads_survive() {
    let mut f = Fixture::default();
    let k = f.images.add(image());
    let mut l = DrawList::default();
    for u in [
        Vec2::ZERO,
        quad().v * 2.,
        Vec2::splat(f32::NAN),
        Vec2::splat(f32::INFINITY),
        Vec2::splat(f32::MAX),
        Vec2::splat(1e28),
    ] {
        submit(&mut l, k, src(), AffineQuad { u, ..quad() });
    }
    l.affine(Layer::WORLD, f32::NAN, k, src(), quad(), Color::WHITE);
    l.affine(
        Layer::WORLD,
        0.,
        k,
        src(),
        quad(),
        Color::WHITE.with_alpha(f32::INFINITY),
    );
    submit(
        &mut l,
        k,
        src(),
        AffineQuad {
            origin: Vec2::ZERO,
            u: Vec2::X * 1e-22,
            v: Vec2::Y * 1e-22,
        },
    );
    let (out, w, _) = f.render(&mut l, 8);
    assert_eq!(out.len(), 1);
    assert_eq!(mesh(&out[0]).vertices.len(), 4);
    assert!(w >= 6);
    assert_eq!(f.render(&mut l, 8).1, 0);
}
#[test]
fn missing_oversize_corrupt_and_recovered_texture() {
    let mut f = Fixture::default();
    let mut l = DrawList::default();
    let k = Assets::default().add(image());
    submit(&mut l, k, src(), quad());
    assert_eq!(f.render(&mut l, 8).0.len(), 3);
    assert!(f.diagnostics.get(k).is_some());
    assert_eq!(f.images.add(image()), k);
    let (first, w, r) = f.render(&mut l, 8);
    assert_eq!((first.len(), w, r), (1, 0, 1));
    for side in [4, 8] {
        if side == 8 {
            f.images.get_mut(k).unwrap().rgba.pop();
        }
        for i in 0..2 {
            let (out, w, r) = f.render(&mut l, side);
            assert_eq!((out.len(), w, r), (3, usize::from(i == 0), 0));
            assert_eq!(mesh(&out[0]).texture_id, TextureId::default());
        }
        if side == 8 {
            f.images.get_mut(k).unwrap().rgba.push(255);
        }
        let (out, w, r) = f.render(&mut l, 8);
        assert_eq!((&out, w, r), (&first, 0, 0));
        assert!(f.diagnostics.get(k).is_none());
    }
}

#[test]
fn repeated_window_layout_keeps_one_tick_and_clips_at_both_dpi_scales() {
    use crate::{EguiApp, RodioBackend};
    use trellia_core::{App, Stage, Time};
    use trellia_gfx::GfxPlugin;
    for dpi in [1., 2.] {
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        let mut images = Assets::default();
        let img = images.add(image());
        let mut app = App::new();
        app.add_plugin(GfxPlugin::new(Vec2::splat(128.)))
            .insert_resource(images)
            .insert_resource(img)
            .add_system(Stage::Render, |world| {
                let k = *world.resources.expect::<Handle<Image>>();
                submit(world.resources.expect_mut::<DrawList>(), k, src(), quad());
            });
        let mut backend = EguiApp::with_audio(app, String::new(), RodioBackend::silent());
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_max(pos2(0., 0.), pos2(320., 256.))),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(dpi);
        let mut out = ctx.run_ui(raw, |ui| {
            let first = ctx.current_pass_index() == 0;
            assert_eq!(backend.run_pass(ui, Time::FIXED_DT), first.then_some(false));
            if first {
                ctx.request_discard("再次布局");
            }
        });
        let requests = out
            .textures_delta
            .set
            .keys()
            .filter(|id| **id != TextureId::default())
            .count();
        out.textures_delta.clear();
        assert_eq!(requests, 1);
        assert_eq!(out.platform_output.num_completed_passes, 2);
        assert_eq!(backend.app.world().resources.expect::<Time>().fixed_tick, 1);
        let sprite = out.shapes.last().unwrap();
        assert_eq!(
            sprite.clip_rect,
            egui::Rect::from_min_max(pos2(32., 0.), pos2(288., 256.))
        );
        assert_eq!(mesh(sprite).vertices[3].pos, pos2(236., 134.));
    }
}

#[test]
fn more_than_two_bindings_and_size_changes_recheck_each_pass() {
    let mut f = Fixture::default();
    let [a, b, c] = std::array::from_fn(|_| f.images.add(image()));
    let mut l = DrawList::default();
    for k in [a, b, c, a, c, b] {
        submit(&mut l, k, src(), quad());
    }
    let (first, w, r) = f.render(&mut l, 16);
    assert_eq!((first.len(), w, r), (6, 0, 3));
    assert_eq!(f.render(&mut l, 16).0, first);
    let img = f.images.get_mut(a).unwrap();
    img.width = 16;
    img.rgba.resize(256, 128);
    let (next, w, r) = f.render(&mut l, 16);
    assert_eq!((next.len(), w, r), (6, 0, 1));
    for i in [0, 3] {
        assert_ne!(mesh(&first[i]).texture_id, mesh(&next[i]).texture_id);
        assert_eq!(mesh(&next[i]).vertices[0].uv, pos2(0.125, 0.25));
    }
    assert_eq!(f.render(&mut l, 8).1, 1);
    assert_eq!(f.render(&mut l, 16).0, next);
}
