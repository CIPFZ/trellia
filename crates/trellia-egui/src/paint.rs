//! `DrawList` → egui Painter（SPEC.md 11.2，ADR-005）。

use crate::{TextureIssue, TextureLimits, TextureStage};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use egui::{Color32, Mesh, Painter, Pos2, Stroke, StrokeKind, TextureHandle};
use trellia_assets::{Assets, Handle, Image, ImageVersion};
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
    version: ImageVersion,
    // 后端独占此句柄，尺寸只随整张纹理的重新请求而更新。
    size: [usize; 2],
    checked_pass: u64,
}

/// 句柄仅代表 egui 接受了请求。只有通过本遍检查的条目才能绘制。
#[derive(Default)]
pub(crate) struct TextureCache {
    pub requested: HashMap<Key, Requested>,
    pass: u64,
    pub uploaded: u64,
    epoch: Option<ImageVersion>,
    // 本遍最先通过验证的两个绑定。仅读 ID 和尺寸，不持有额外纹理。
    ready: [Option<(Key, Binding)>; 2],
}

#[derive(Clone, Copy)]
struct Binding {
    id: egui::TextureId,
    size: [usize; 2],
}

impl Requested {
    fn binding(&self) -> Binding {
        Binding {
            id: self.texture.id(),
            size: self.size,
        }
    }
}

impl TextureCache {
    fn binding(&self, key: Key) -> Option<Binding> {
        for &(k, b) in self.ready.iter().flatten() {
            if k == key {
                return Some(b);
            }
        }
        self.requested
            .get(&key)
            .filter(|tex| tex.checked_pass == self.pass)
            .map(Requested::binding)
    }

    pub fn prepare(
        &mut self,
        ctx: &egui::Context,
        cmds: &[DrawCmd],
        images: Option<&Assets<Image>>,
        limits: TextureLimits,
    ) -> HashMap<Key, TextureIssue> {
        self.prepare_keys(
            ctx,
            cmds.iter().filter_map(|cmd| match cmd.kind {
                DrawKind::Sprite { image, .. } | DrawKind::Affine { image, .. } => Some(image),
                _ => None,
            }),
            images,
            limits,
        )
    }

    pub(crate) fn prepare_keys(
        &mut self,
        ctx: &egui::Context,
        keys: impl Iterator<Item = Key>,
        images: Option<&Assets<Image>>,
        limits: TextureLimits,
    ) -> HashMap<Key, TextureIssue> {
        // 只在换表或显式发布时扫描缓存。隐藏的有效绑定继续保留。
        let epoch = images.filter(|t| !t.is_empty()).map(Assets::image_epoch);
        if self.epoch.as_ref() != epoch {
            self.requested.retain(|&key, old| {
                images.and_then(|t| t.image_version(key)) == Some(&old.version)
            });
            if self.requested.is_empty() {
                self.requested.shrink_to_fit();
            }
            self.epoch = epoch.cloned();
        }
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            self.requested.clear();
        }
        self.ready = [None; 2];
        let mut slots = self.ready.iter_mut();
        let mut issues = HashMap::new();
        let mut recent = [None; 2];
        for key in keys {
            if recent.contains(&Some(key)) {
                continue;
            }
            recent = [Some(key), recent[0]];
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
                    if let Some(slot) = slots.next() {
                        *slot = Some((key, current.get().binding()));
                    }
                    continue;
                }
                current.remove();
            }
            let Some(version) = images.and_then(|table| table.image_version(key)) else {
                unreachable!("本遍已校验同一张只读图片表");
            };
            self.uploaded = self.uploaded.saturating_add(img.rgba.len() as u64);
            let color = egui::ColorImage::from_rgba_unmultiplied(size, &img.rgba);
            let texture =
                ctx.load_texture(format!("{key:?}"), color, egui::TextureOptions::NEAREST);
            self.requested.insert(
                key,
                Requested {
                    texture,
                    version: version.clone(),
                    size,
                    checked_pass: self.pass,
                },
            );
        }
        issues
    }
}

pub(crate) type DrawError = (u32, Key, &'static str);

// 限制点坐标，给后端的差值、平方长度和裁剪运算保留余量。
fn safe(p: Pos2) -> bool {
    p.x.abs() <= 1e15 && p.y.abs() <= 1e15
}

fn append_quad(mesh: &mut Mesh, points: [Pos2; 4], uv: egui::Rect, color: Color32, mirrored: bool) {
    let i = mesh.vertices.len() as u32;
    let [a, b] = if mirrored {
        [i + 2, i + 1]
    } else {
        [i + 1, i + 2]
    };
    mesh.indices.extend_from_slice(&[i, a, b, b, a, i + 3]);
    let coords = [
        uv.left_top(),
        uv.right_top(),
        uv.left_bottom(),
        uv.right_bottom(),
    ];
    mesh.vertices
        .extend_from_slice(&std::array::from_fn::<_, 4, _>(|j| egui::epaint::Vertex {
            pos: points[j],
            uv: coords[j],
            color,
        }));
}

enum Target {
    Sprite(egui::Rect),
    Affine([Pos2; 4], bool),
}

#[cold]
fn placeholder(painter: &Painter, target: Target) {
    let color = Color32::from_rgb(224, 32, 160);
    let points = match target {
        Target::Sprite(r) => {
            painter.rect_filled(r, 0.0, color);
            [
                r.left_top(),
                r.right_top(),
                r.left_bottom(),
                r.right_bottom(),
            ]
        }
        Target::Affine(points, mirrored) => {
            let mut mesh = Mesh::default();
            let white = egui::epaint::WHITE_UV;
            append_quad(
                &mut mesh,
                points,
                egui::Rect::from_min_max(white, white),
                color,
                mirrored,
            );
            painter.add(egui::Shape::mesh(mesh));
            points
        }
    };
    let stroke = Stroke::new(1.5, Color32::BLACK);
    painter.line_segment([points[0], points[3]], stroke);
    painter.line_segment([points[2], points[1]], stroke);
}

fn valid_source(src: Rect, [w, h]: [usize; 2]) -> bool {
    src.min.x >= 0.
        && src.min.y >= 0.
        && src.max.x <= w as f32
        && src.max.y <= h as f32
        && src.min.x < src.max.x
        && src.min.y < src.max.y
}

fn flush(painter: &Painter, batch: &mut Option<Mesh>) {
    if let Some(mesh) = batch.take() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

impl Binding {
    fn mesh<'a>(&self, painter: &Painter, batch: &'a mut Option<Mesh>) -> &'a mut Mesh {
        let id = self.id;
        if batch
            .as_ref()
            .is_some_and(|m| m.texture_id != id || m.vertices.len() > u32::MAX as usize - 3)
        {
            flush(painter, batch);
        }
        batch.get_or_insert_with(|| Mesh::with_texture(id))
    }

    fn uv(&self, src: Rect) -> egui::Rect {
        let [w, h] = self.size.map(|x| x as f32);
        egui::Rect::from_min_max(
            Pos2::new(src.min.x / w, src.min.y / h),
            Pos2::new(src.max.x / w, src.max.y / h),
        )
    }
}

/// 按排序后的顺序绘制。相邻同纹理图片共享 Mesh，命令问题独立于整图诊断。
pub(crate) fn paint(
    painter: &Painter,
    cmds: &[DrawCmd],
    map: Mapper,
    textures: &TextureCache,
) -> Vec<DrawError> {
    let mut errors = Vec::new();
    let mut batch: Option<Mesh> = None;
    for cmd in cmds {
        match &cmd.kind {
            DrawKind::Sprite {
                image,
                src_px,
                dst,
                tint,
                flip_x,
            } => {
                let r = map.rect(*dst);
                if !safe(r.min) || !safe(r.max) || !cmd.sort_y.is_finite() {
                    errors.push((cmd.seq, *image, "目标矩形或排序键"));
                    continue;
                }
                // 旧 Sprite 允许越界采样，沿用边缘钳制（D4）。
                let binding = textures.binding(*image);
                if let Some(b) =
                    binding.filter(|_| src_px.min.is_finite() && src_px.max.is_finite())
                {
                    let mut uv = b.uv(*src_px);
                    if *flip_x {
                        std::mem::swap(&mut uv.min.x, &mut uv.max.x);
                    }
                    b.mesh(painter, &mut batch)
                        .add_rect_with_uv(r, uv, to_color32(*tint));
                } else {
                    flush(painter, &mut batch);
                    if binding.is_some() {
                        errors.push((cmd.seq, *image, "源矩形非有限"));
                    }
                    placeholder(painter, Target::Sprite(r));
                }
            }
            DrawKind::Affine {
                image,
                src_px,
                quad,
                tint,
            } => {
                let points = quad.corners().map(|p| map.pos(p));
                if !cmd.sort_y.is_finite() || !points.iter().copied().all(safe) {
                    errors.push((cmd.seq, *image, "仿射顶点或排序键"));
                    continue;
                }
                let Some(tint) = tint.color() else {
                    errors.push((cmd.seq, *image, "仿射着色"));
                    continue;
                };
                // f64 避免极小边向量的乘积下溢。无面积阈值。
                let det = quad.u.as_dvec2().perp_dot(quad.v.as_dvec2());
                if det == 0. {
                    continue;
                }
                let binding = textures.binding(*image);
                if let Some(b) = binding.filter(|b| valid_source(*src_px, b.size)) {
                    append_quad(
                        b.mesh(painter, &mut batch),
                        points,
                        b.uv(*src_px),
                        to_color32(tint),
                        det < 0.,
                    );
                } else {
                    flush(painter, &mut batch);
                    if binding.is_some() {
                        errors.push((cmd.seq, *image, "源矩形非正、非有限或越界"));
                    }
                    placeholder(painter, Target::Affine(points, det < 0.));
                }
            }
            DrawKind::Rect {
                rect,
                color,
                stroke,
            } => {
                flush(painter, &mut batch);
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
                flush(painter, &mut batch);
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
                flush(painter, &mut batch);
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
    flush(painter, &mut batch);
    errors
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
