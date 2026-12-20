//! 单行实测与安全字形网格。
use egui::{
    self, Color32, FontFamily, FontId, Galley,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use std::sync::Arc;

use super::layout::{self, Layout, Measure, Metrics, SafeEnd};

/// 一种排版样式。 对应 UC-25、UC-83。
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphStyle {
    /// 字体族。
    pub family: FontFamily,
    /// 字号（UI 点）。
    pub size: f32,
    /// 行距倍数。
    pub spacing: f32,
    /// 颜色。
    pub color: Color32,
}

impl ParagraphStyle {
    pub(in crate::ui) fn font(&self) -> FontId {
        FontId::new(self.size, self.family.clone())
    }
}

/// 不折行、左对齐、不保留行尾空白的单行排版任务。 对应 UC-25、UC-83。
#[must_use]
pub fn line_job(text: &str, style: &ParagraphStyle) -> LayoutJob {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat::simple(style.font(), style.color),
    );
    job.wrap = TextWrapping::no_max_width();
    job.break_on_newline = false;
    job
}

/// 同一上下文、字体与缩放下的实测。 对应 UC-25、UC-83。
pub struct EguiMeasure<'a> {
    ctx: &'a egui::Context,
    style: &'a ParagraphStyle,
}

impl<'a> EguiMeasure<'a> {
    /// 在当前 UI 遍使用上下文中的字体。 对应 UC-25、UC-83。
    #[must_use]
    pub fn new(ctx: &'a egui::Context, style: &'a ParagraphStyle) -> Self {
        Self { ctx, style }
    }

    /// 单行行高（不含行距）。 对应 UC-25、UC-83。
    #[must_use]
    pub fn line_height(&self) -> f32 {
        self.galley("国").size().y
    }

    /// 行距：行高乘倍数，取整到点。 对应 UC-25、UC-83。
    #[must_use]
    pub fn pitch(&self) -> f32 {
        (self.line_height() * self.style.spacing).round()
    }

    /// 同一行实测所用的不折行排版结果。 对应 UC-25、UC-83。
    #[must_use]
    pub fn galley(&self, text: &str) -> Arc<Galley> {
        self.ctx
            .fonts_mut(|f| f.layout_job(line_job(text, self.style)))
    }
}

fn same_glyph(a: &egui::epaint::text::Glyph, b: &egui::epaint::text::Glyph) -> bool {
    a.chr == b.chr
        && (a.pos.x - b.pos.x).abs() < 1e-3
        && (a.advance_width - b.advance_width).abs() < 1e-3
        && a.uv_rect == b.uv_rect
}

impl Measure for EguiMeasure<'_> {
    fn line(&mut self, text: &str) -> Metrics {
        let g = self.galley(text);
        // 空行没有字形，行高取同字号的基准行；有字形时取各字体实际行高的最大值。
        let height = g
            .rows
            .first()
            .map_or(0.0, |r| r.row.height())
            .max(self.line_height());
        // 回退字面的墨迹可能超出主字面行盒。只在原行距本身容不下墨迹时增加行高。
        Metrics {
            width: g.size().x.max(g.mesh_bounds.width()),
            pitch: (height * self.style.spacing)
                .round()
                .max(g.mesh_bounds.height()),
        }
    }

    fn safe_ends(&mut self, text: &str, ends: &[usize]) -> Vec<SafeEnd> {
        let full = self.galley(text);
        let Some(row) = full.rows.first() else {
            return Vec::new();
        };
        let glyphs = &row.row.glyphs;
        // egui 将相邻字形的位置分别对齐到物理像素，但步进值仍为浮点。
        // 两次取整相差至多一个像素，不应把普通汉字误判成跨字素的组合。
        let rounding = 1.0 / self.ctx.pixels_per_point() + 1e-3;
        let mut out = Vec::with_capacity(ends.len());
        for (i, &end) in ends.iter().enumerate() {
            let graphemes = i as u32 + 1;
            if end == text.len() {
                out.push(SafeEnd {
                    byte: end,
                    glyphs: glyphs.len(),
                    graphemes,
                });
                break;
            }
            // 前缀单独成排后与整行开头逐字形一致，才能只画整行的前 n 个字形。
            let prefix = self.galley(&text[..end]);
            let pg = prefix.rows.first().map_or(&[][..], |r| &r.row.glyphs[..]);
            let n = pg.len();
            let same = n <= glyphs.len() && pg.iter().zip(glyphs).all(|(a, b)| same_glyph(a, b));
            // 其余字形不得回退画进前缀的范围（例如定位到前一字上方的组合符号）。
            let end_x = pg.last().map_or(0.0, |g| g.max_x());
            let clean = same
                && glyphs[n..]
                    .iter()
                    .all(|g| g.uv_rect.is_nothing() || g.pos.x + rounding >= end_x);
            if clean {
                out.push(SafeEnd {
                    byte: end,
                    glyphs: n,
                    graphemes,
                });
            }
        }
        out
    }
}

/// 复制当帧整行 Galley，网格截断到前 `glyphs` 个字形的首个顶点。不裁剪越框部分。 对应 UC-25、UC-83。
#[must_use]
pub fn truncated(full: &Arc<Galley>, glyphs: usize) -> Arc<Galley> {
    let mut g = (**full).clone();
    let (mut vertices, mut indices) = (0, 0);
    for placed in &mut g.rows {
        let row = Arc::make_mut(&mut placed.row);
        let cut = row
            .glyphs
            .get(glyphs)
            .map_or(row.visuals.mesh.vertices.len(), |gl| {
                gl.first_vertex as usize
            });
        let mesh = &mut row.visuals.mesh;
        mesh.vertices.truncate(cut);
        let kept: Vec<u32> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|&i| (i as usize) < cut))
            .flatten()
            .copied()
            .collect();
        mesh.indices = kept;
        row.visuals.glyph_vertex_range.end = row.visuals.glyph_vertex_range.end.min(cut);
        row.visuals.mesh_bounds = mesh.calc_bounds();
        row.glyphs.truncate(glyphs);
        vertices += mesh.vertices.len();
        indices += mesh.indices.len();
    }
    g.num_vertices = vertices;
    g.num_indices = indices;
    Arc::new(g)
}

/// 以实测字体排版一段正文。 对应 UC-25、UC-83。
#[must_use]
pub fn measure(
    ctx: &egui::Context,
    style: &ParagraphStyle,
    text: &str,
    width: f32,
    height: f32,
) -> Layout {
    layout::layout(text, width, height, &mut EguiMeasure::new(ctx, style))
}
