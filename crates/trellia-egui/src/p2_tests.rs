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
