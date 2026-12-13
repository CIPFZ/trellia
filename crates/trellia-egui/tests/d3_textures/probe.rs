//! 只观察现有 CPU 路径。绝不把增量送入驱动。

use std::collections::HashMap;
use trellia_egui::{TextureIssue, TextureLimits};

use egui::TextureId;
use trellia_assets::{Assets, Handle, Image};
use trellia_core::Vec2;
use trellia_gfx::{DrawList, Layer, Rect, Viewport};

use super::paint;

pub type Key = Handle<Image>;

#[derive(Default)]
pub struct Probe {
    ctx: egui::Context,
    pub cache: paint::TextureCache,
    reported: Option<usize>,
}

#[derive(Default, Debug)]
pub struct Trace {
    pub limits: Vec<(Option<usize>, usize)>,
    pub issues: HashMap<Key, TextureIssue>,
    pub placeholders: usize,
    pub lines: usize,
    pub order: Vec<Option<TextureId>>,
    pub requests: Vec<(TextureId, [usize; 2])>,
    // 最后一遍 UI 的网格，按绘制顺序记录纹理和顶点数。
    pub meshes: Vec<(TextureId, usize)>,
    pub invalid_uv: usize,
}

pub fn add(images: &mut Assets<Image>, width: u32, height: u32) -> Key {
    // 夹具只创建小图。溢出算例单独使用元数据。
    assert!(u64::from(width) * u64::from(height) <= 8192);
    images.add(Image {
        width,
        height,
        rgba: vec![255; (width * height * 4) as usize],
    })
}

impl Probe {
    pub fn run(
        &mut self,
        images: Option<&Assets<Image>>,
        keys: &[Key],
        limit: Option<usize>,
        relayout: bool,
    ) -> Trace {
        let mut list = DrawList::default();
        for (i, &key) in keys.iter().enumerate() {
            let src = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
            let dst = Rect::from_min_size(Vec2::new(8.0 * i as f32, 0.0), Vec2::splat(8.0));
            list.sprite(Layer::WORLD, 0.0, key, src, dst);
        }
        let cmds = list.sorted();
        let mut t = Trace::default();
        let raw = egui::RawInput {
            max_texture_side: limit,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            t.limits
                .push(ctx.input(|i| (i.raw.max_texture_side, i.max_texture_side)));
            let (raw, effective) = *t.limits.last().unwrap();
            self.reported = raw.or(self.reported);
            let limits = TextureLimits {
                reported_max_side: self.reported,
                effective_max_side: effective,
            };
            t.issues = self.cache.prepare(ctx, cmds, images, limits);
            let map = paint::Mapper {
                viewport: Viewport::new(Vec2::splat(128.0)),
                pixels_per_point: 1.0,
            };
            paint::paint(ui.painter(), cmds, map, &self.cache);
            if relayout && ctx.current_pass_index() == 0 {
                ctx.request_discard("D3");
            }
        });
        // 字体纹理使用默认 ID。按实际增量条数计数，不能把缓存大小当请求次数。
        for (&id, deltas) in &out.textures_delta.set {
            if id != TextureId::default() {
                t.requests
                    .extend(deltas.iter().map(|d| (id, d.image.size())));
            }
        }
        out.textures_delta.clear();
        for shape in out.shapes {
            match shape.shape {
                egui::Shape::Mesh(mesh) => {
                    t.meshes.push((mesh.texture_id, mesh.vertices.len()));
                    t.order.push(Some(mesh.texture_id));
                    t.invalid_uv += mesh.vertices.iter().filter(|v| !v.uv.is_finite()).count();
                }
                // egui Debug 也可能产生诊断背景框，只计实际占位色。
                egui::Shape::Rect(r) if r.fill == egui::Color32::from_rgb(224, 32, 160) => {
                    assert_eq!(r.rect.size(), egui::vec2(8., 8.));
                    t.placeholders += 1;
                    t.order.push(None);
                }
                egui::Shape::LineSegment { .. } => t.lines += 1,
                _ => {}
            }
        }
        assert_eq!(t.invalid_uv, 0);
        assert_eq!(t.lines, t.placeholders * 2);
        t
    }
}
