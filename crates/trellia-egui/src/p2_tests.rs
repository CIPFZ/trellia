//! UC-21、24、30～32。读取 egui 的实际增量与网格。
use crate::{
    TextureLimits,
    paint::{Mapper, TextureCache, paint},
};
use egui::{Color32, Shape, TextureId};
use trellia_assets::{Assets, Handle, Image};
use trellia_core::Vec2;
use trellia_gfx::{AffineQuad, Color, DrawList, Layer, Rect, Viewport};

type Key = Handle<Image>;
const LIMIT: TextureLimits = TextureLimits {
    reported_max_side: Some(2048),
    effective_max_side: 2048,
};

fn solid(c: Color32, n: u32) -> Image {
    Image {
        width: n,
        height: 1,
        rgba: c.to_array().repeat(n as usize),
    }
}
#[derive(Default)]
struct Window {
    ctx: egui::Context,
    cache: TextureCache,
}
#[derive(Default)]
struct Frame {
    set: Vec<(TextureId, Color32)>,
    free: Vec<TextureId>,
    meshes: Vec<egui::Mesh>,
}
impl Window {
    fn show(&mut self, table: Option<&Assets<Image>>, keys: &[Key]) -> Frame {
        let mut list = DrawList::default();
        let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        for &k in keys {
            list.sprite(Layer::WORLD, 0., k, r, r);
            list.affine(
                Layer::WORLD,
                0.,
                k,
                r,
                AffineQuad {
                    origin: Vec2::splat(5.),
                    u: Vec2::new(6., 2.),
                    v: Vec2::new(-2., 4.),
                },
                Color::WHITE,
            );
        }
        let cmds = list.sorted();
        let mut out = self.ctx.run_ui(Default::default(), |ui| {
            assert!(self.cache.prepare(ui.ctx(), cmds, table, LIMIT).is_empty());
            let map = Mapper {
                viewport: Viewport::new(Vec2::splat(128.)),
                pixels_per_point: 1.,
            };
            assert!(paint(ui.painter(), cmds, map, &self.cache).is_empty());
        });
        let mut f = Frame::default();
        for (&id, deltas) in &out.textures_delta.set {
            if id != TextureId::default() {
                for d in deltas {
                    let egui::ImageData::Color(p) = &d.image;
                    f.set.push((id, p.pixels[0]));
                }
            }
        }
        f.free.extend(out.textures_delta.free.iter().copied());
        out.textures_delta.clear();
        for s in out.shapes {
            if let Shape::Mesh(m) = s.shape {
                f.meshes.push((*m).clone());
            }
        }
        f
    }
}

#[test]
fn live_backend_distinguishes_same_number_in_two_tables() {
    for width in [1, 2] {
        let mut w = Window::default();
        let mut a = Assets::default();
        let mut b = Assets::default();
        let h = a.add_with_path("p", solid(Color32::RED, 1));
        let k = b.add_with_path("p", solid(Color32::BLUE, width));
        assert_eq!(h, k);
        let first = w.show(Some(&a), &[h]);
        let next = w.show(Some(&b), &[k]);
        let id = next.meshes[0].texture_id;
        assert_eq!(next.set, [(id, Color32::BLUE)]);
        assert_ne!(first.meshes[0].texture_id, id);
        assert_eq!(next.meshes[0].vertices[1].uv.x, 1. / width as f32);
    }
}

#[test]
fn red_blue_red_checks_pixels_geometry_order_and_unrelated_bindings() {
    let mut w = Window::default();
    let mut a = Assets::default();
    let x = a.add_with_path("x", solid(Color32::RED, 1));
    let y = a.add(solid(Color32::GREEN, 1));
    let first = w.show(Some(&a), &[x, y, x]);
    let mut old = first.meshes[0].texture_id;
    assert!(first.set.contains(&(old, Color32::RED)));
    assert_eq!(a.add_with_path("x", solid(Color32::BLUE, 1)), x);
    assert!(w.show(Some(&a), &[x, y, x]).set.is_empty());
    for color in [Color32::BLUE, Color32::RED] {
        let mut corrupt = solid(color, 1);
        corrupt.rgba.clear();
        assert!(
            a.replace_images(vec![(x, solid(color, 1)), (y, corrupt)], 2048)
                .is_err()
        );
        let unchanged = w.show(Some(&a), &[x, y, x]);
        assert!(unchanged.set.is_empty() && unchanged.free.is_empty());
        assert_eq!(unchanged.meshes[0].texture_id, old);
        a.replace_images(vec![(x, solid(color, 1))], 2048).unwrap();
        let next = w.show(Some(&a), &[x, y, x]);
        let new = next.meshes[0].texture_id;
        assert_ne!(new, old);
        assert_eq!(next.set, [(new, color)]);
        assert_eq!(next.free, [old]);
        let mut expected = first.meshes.clone();
        expected[0].texture_id = new;
        expected[2].texture_id = new;
        assert_eq!(next.meshes, expected);
        assert!(w.show(Some(&a), &[x, y, x]).set.is_empty());
        old = new;
    }
}

#[test]
fn last_owner_drops_even_invisible_textures_on_next_pass() {
    let mut w = Window::default();
    let mut a = Assets::default();
    let h = a.add(solid(Color32::RED, 1));
    let first = w.show(Some(&a), &[h, h]);
    let id = first.meshes[0].texture_id;
    assert_eq!(first.set, [(id, Color32::RED)]);
    for _ in 0..20 {
        assert!(w.show(Some(&a), &[]).free.is_empty());
    }
    let second = w.show(Some(&a), &[h]);
    assert!(second.set.is_empty());
    assert_eq!(second.meshes[0].texture_id, id);
    drop(a);
    assert_eq!(w.show(None, &[]).free, [id]);
    assert!(w.cache.requested.is_empty());
    assert!(w.ctx.tex_manager().read().meta(id).is_none());
}

#[test]
fn hidden_replacement_drops_only_old_binding_after_last_texture_reference() {
    let mut w = Window::default();
    let mut a = Assets::default();
    let x = a.add(solid(Color32::RED, 1));
    let y = a.add(solid(Color32::GREEN, 1));
    let first = w.show(Some(&a), &[x, y]);
    let held = w.cache.requested[&x].texture.clone();
    let old = held.id();
    a.replace_images(vec![(x, solid(Color32::BLUE, 1))], 2048)
        .unwrap();
    let single = w.show(Some(&a), &[y]);
    assert_eq!(single.meshes[0], first.meshes[1]);
    assert!(single.set.is_empty() && single.free.is_empty());
    assert_eq!(w.cache.requested.len(), 1);
    assert_eq!(
        w.ctx.tex_manager().read().meta(old).unwrap().retain_count,
        1
    );
    let next = w.show(Some(&a), &[x]);
    assert_eq!(next.set, [(next.meshes[0].texture_id, Color32::BLUE)]);
    assert_ne!(next.meshes[0].texture_id, old);
    assert_eq!(first.meshes[0].texture_id, old);
    drop(held);
    assert_eq!(w.show(Some(&a), &[]).free, [old]);
}

#[test]
fn repeated_group_close_reclaims_all_paths_pixels_and_bindings() {
    let mut w = Window::default();
    for i in 1..=100 {
        let mut a = Assets::default();
        let keys: Vec<_> = (0..i)
            .map(|j| a.add_with_path(&format!("{i}/{j}"), solid(Color32::RED, 1)))
            .collect();
        let f = w.show(Some(&a), &keys);
        assert_eq!(f.set.len(), i);
        drop(a);
        assert_eq!(w.show(None, &[]).free.len(), i);
        assert_eq!(w.ctx.tex_manager().read().num_allocated(), 1);
        assert!(w.cache.requested.is_empty());
    }
}
