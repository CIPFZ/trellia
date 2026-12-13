//! `DrawList` → egui Painter（SPEC.md 11.2，ADR-005）。

use crate::{TextureIssue, TextureLimits, TextureStage};
use std::collections::HashMap;

use egui::{Color32, Mesh, Painter, Pos2, Stroke, StrokeKind, TextureHandle};
use trellia_assets::{Assets, Handle, Image};
use trellia_gfx::{Color, DrawCmd, DrawKind, Rect, TextAlign, Viewport};

/// 线性 `Color` → egui 显示用 sRGB `Color32`（ADR-004）。
pub(crate) fn to_color32(c: Color) -> Color32 {
    Color32::from(egui::Rgba::from_rgba_unmultiplied(c.r, c.g, c.b, c.a))
}

/// 逻辑坐标 → egui 点。
#[derive(Clone, Copy)]
pub(crate) struct Mapper {
    pub viewport: Viewport,
    pub pixels_per_point: f32,
}

impl Mapper {
    pub fn pos(&self, p: trellia_core::Vec2) -> Pos2 {
        let px = self.viewport.logical_to_px(p) / self.pixels_per_point;
        Pos2::new(px.x, px.y)
    }

    pub fn rect(&self, r: Rect) -> egui::Rect {
        egui::Rect::from_min_max(self.pos(r.min), self.pos(r.max))
    }

    /// 逻辑长度 → egui 点。
    pub fn size(&self, l: f32) -> f32 {
        l * self.viewport.scale / self.pixels_per_point
    }
}

type Key = Handle<Image>;

pub(crate) struct Requested {
    pub texture: TextureHandle,
    // 后端独占此句柄，尺寸只随整张纹理的重新请求而更新。
    size: [usize; 2],
    checked_pass: u64,
}

/// 句柄仅代表 egui 接受了请求。只有通过本遍检查的条目才能绘制。
#[derive(Default)]
pub(crate) struct TextureCache {
    pub requested: HashMap<Key, Requested>,
    pass: u64,
}

impl TextureCache {
    fn binding(&self, key: Key) -> Option<&Requested> {
        self.requested
            .get(&key)
            .filter(|tex| tex.checked_pass == self.pass)
    }

    pub fn prepare(
        &mut self,
        ctx: &egui::Context,
        cmds: &[DrawCmd],
        images: Option<&Assets<Image>>,
        limits: TextureLimits,
    ) -> HashMap<Key, TextureIssue> {
        use std::collections::hash_map::Entry;
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            self.requested.clear();
        }
        let mut issues = HashMap::new();
        let mut previous = None;
        for cmd in cmds {
            let DrawKind::Sprite { image: key, .. } = cmd.kind else {
                continue;
            };
            if previous == Some(key) {
                continue;
            }
            previous = Some(key);
            let entry = self.requested.entry(key);
            if matches!(&entry, Entry::Occupied(e) if e.get().checked_pass == self.pass)
                || issues.contains_key(&key)
            {
                continue;
            }
            let img = match limits.check(images, key) {
                Ok(img) => img,
                Err(mut issue) => {
                    issue.stage = TextureStage::Submission;
                    issues.insert(key, issue);
                    continue;
                }
            };
            let size = [img.width as usize, img.height as usize];
            if let Entry::Occupied(mut current) = entry {
                if current.get().size == size {
                    current.get_mut().checked_pass = self.pass;
                    continue;
                }
                current.remove();
            }
            let color = egui::ColorImage::from_rgba_unmultiplied(size, &img.rgba);
            let texture =
                ctx.load_texture(format!("{key:?}"), color, egui::TextureOptions::NEAREST);
            self.requested.insert(
                key,
                Requested {
                    texture,
                    size,
                    checked_pass: self.pass,
                },
            );
        }
        issues
    }
}

/// 按排序后的顺序绘制全部命令。连续的同纹理精灵合并为一个 Mesh。
pub(crate) fn paint(painter: &Painter, cmds: &[DrawCmd], map: Mapper, textures: &TextureCache) {
    let mut batch: Option<Mesh> = None;
    let flush = |batch: &mut Option<Mesh>| {
        if let Some(mesh) = batch.take() {
            painter.add(egui::Shape::mesh(mesh));
        }
    };
    for cmd in cmds {
        match &cmd.kind {
            DrawKind::Sprite {
                image,
                src_px,
                dst,
                tint,
                flip_x,
            } => {
                let Some(binding) = textures.binding(*image) else {
                    flush(&mut batch);
                    let r = map.rect(*dst);
                    painter.rect_filled(r, 0.0, Color32::from_rgb(224, 32, 160));
                    let stroke = Stroke::new(1.5, Color32::BLACK);
                    painter.line_segment([r.left_top(), r.right_bottom()], stroke);
                    painter.line_segment([r.left_bottom(), r.right_top()], stroke);
                    continue;
                };
                let id = binding.texture.id();
                if batch.as_ref().is_some_and(|m| m.texture_id != id) {
                    flush(&mut batch);
                }
                let mesh = batch.get_or_insert_with(|| Mesh::with_texture(id));
                let [w, h] = binding.size;
                let (w, h) = (w as f32, h as f32);
                let (mut u0, mut u1) = (src_px.min.x / w, src_px.max.x / w);
                if *flip_x {
                    std::mem::swap(&mut u0, &mut u1);
                }
                let uv = egui::Rect::from_min_max(
                    Pos2::new(u0, src_px.min.y / h),
                    Pos2::new(u1, src_px.max.y / h),
                );
                mesh.add_rect_with_uv(map.rect(*dst), uv, to_color32(*tint));
            }
            DrawKind::Rect {
                rect,
                color,
                stroke,
            } => {
                flush(&mut batch);
                let r = map.rect(*rect);
                match stroke {
                    None => {
                        painter.rect_filled(r, 0.0, to_color32(*color));
                    }
                    Some(w) => {
                        painter.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(map.size(*w), to_color32(*color)),
                            StrokeKind::Inside,
                        );
                    }
                }
            }
            DrawKind::Circle {
                center,
                radius,
                color,
                stroke,
            } => {
                flush(&mut batch);
                let (c, r) = (map.pos(*center), map.size(*radius));
                match stroke {
                    None => {
                        painter.circle_filled(c, r, to_color32(*color));
                    }
                    Some(w) => {
                        painter.circle_stroke(c, r, Stroke::new(map.size(*w), to_color32(*color)));
                    }
                }
            }
            DrawKind::Text {
                pos,
                text,
                size,
                color,
                align,
            } => {
                flush(&mut batch);
                let anchor = match align {
                    TextAlign::Left => egui::Align2::LEFT_TOP,
                    TextAlign::Center => egui::Align2::CENTER_TOP,
                    TextAlign::Right => egui::Align2::RIGHT_TOP,
                };
                painter.text(
                    map.pos(*pos),
                    anchor,
                    text,
                    egui::FontId::proportional(map.size(*size).max(1.0)),
                    to_color32(*color),
                );
            }
        }
    }
    flush(&mut batch);
}

#[cfg(test)]
mod tests {
    use super::*;
    use trellia_core::Vec2;

    #[test]
    fn mapper_applies_letterbox_and_dpi() {
        let mut viewport = Viewport::new(Vec2::new(1280.0, 720.0));
        viewport.window_size_px = Vec2::new(1920.0, 720.0);
        viewport.scale = 1.0;
        viewport.offset_px = Vec2::new(320.0, 0.0);
        let map = Mapper {
            viewport,
            pixels_per_point: 2.0,
        };
        assert_eq!(map.pos(Vec2::new(0.0, 100.0)), Pos2::new(160.0, 50.0));
        assert!((map.size(10.0) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn color_roundtrip_white_and_black() {
        assert_eq!(to_color32(Color::WHITE), Color32::WHITE);
        assert_eq!(to_color32(Color::BLACK), Color32::BLACK);
        assert_eq!(
            to_color32(Color::from_hex(0x80_4020)),
            Color32::from_rgb(0x80, 0x40, 0x20)
        );
    }
}
