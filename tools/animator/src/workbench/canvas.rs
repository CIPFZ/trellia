//! 单张重复纹理覆盖可见区域，平移和缩放均使用逻辑点。
use super::*;
use egui::{Align2, FontId, Painter, PointerButton, Pos2, Sense, Stroke, Vec2, vec2};

pub(super) fn layers(painter: &Painter, center: Pos2, r: f32) {
    for (dy, color) in [
        (0.45, Color32::from_rgb(50, 126, 112)),
        (0., Color32::from_rgb(70, 180, 150)),
        (-0.45, MINT),
    ] {
        let c = center + vec2(0., r * dy);
        let points =
            [(-1., 0.), (0., -0.48), (1., 0.), (0., 0.48)].map(|(x, y)| c + r * vec2(x, y));
        painter.add(egui::Shape::convex_polygon(
            points.to_vec(),
            color,
            Stroke::new(1., DARK),
        ));
    }
}

impl Workbench {
    // 先按上次可见画布捕获触控板序列，再交给滚动区，避免一份增量被两边使用。
    pub(super) fn route_wheel(&mut self, mut pointer: Option<Pos2>, raw: &mut egui::RawInput) {
        use egui::{MouseWheelUnit, TouchPhase};
        raw.events.retain(|event| {
            match event {
                Event::PointerMoved(p) => pointer = Some(*p),
                Event::PointerGone => pointer = None,
                Event::MouseWheel {
                    unit,
                    delta,
                    phase,
                    modifiers,
                } => {
                    let inside = pointer.is_some_and(|p| self.canvas.contains(p));
                    if *phase == TouchPhase::Start {
                        self.wheel_on_canvas = Some(inside);
                    }
                    let captured = self.wheel_on_canvas.unwrap_or(inside);
                    if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                        self.wheel_on_canvas = None;
                    }
                    if captured {
                        if *phase != TouchPhase::Cancel {
                            if *unit == MouseWheelUnit::Point
                                && !modifiers.ctrl
                                && !modifiers.command
                            {
                                self.view.pan((*delta).into());
                            } else {
                                let anchor =
                                    pointer.unwrap_or(self.canvas.center()) - self.canvas.center();
                                let rate = if *unit == MouseWheelUnit::Point {
                                    0.01
                                } else {
                                    0.15
                                };
                                self.view.zoom_at(anchor.into(), (delta.y * rate).exp());
                            }
                        }
                        return false;
                    }
                }
                _ => {}
            }
            true
        });
    }

    pub(super) fn paint_canvas(&mut self, ui: &mut Ui) {
        // 背景覆盖全幅，拖动热区给左右分隔条留出抓取宽度。
        let (id, rect) = ui.allocate_space(ui.available_size());
        let grip = ui.style().interaction.resize_grab_radius_side;
        let response = ui.interact(rect.shrink2(vec2(grip, 0.)), id, Sense::drag());
        self.canvas = rect;
        let center = rect.center();
        if !self.dialog && ui.ctx().current_pass_index() == 0 && ui.input(|i| i.focused) {
            if response.dragged_by(PointerButton::Middle)
                || response.dragged_by(PointerButton::Primary)
            {
                self.view.pan(response.drag_delta().into());
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if response.hovered()
                && let Some(p) = response.hover_pos()
            {
                ui.input(|i| {
                    self.view.zoom_at((p - center).into(), i.zoom_delta());
                });
            }
        }
        if let Some(doc) = &mut self.document {
            doc.adapt(&mut self.view, rect);
        }
        let p = ui.painter_at(rect);
        let origin = center + Vec2::from(self.view.offset());
        if self.grid {
            let period = 32. * self.view.zoom();
            let start = (rect.min - origin) / period;
            let uv = Rect::from_min_size(
                egui::pos2(start.x.rem_euclid(1.), start.y.rem_euclid(1.)),
                rect.size() / period,
            );
            p.image(self.checker.id(), rect, uv, Color32::WHITE);
        }
        if let Some(doc) = &mut self.document {
            let active =
                !self.dialog && ui.input(|i| i.focused) && !egui::Popup::is_any_open(ui.ctx());
            doc.render(&p, &self.device, self.view, rect, active);
            return;
        }
        if self.view == View::default() && self.root.is_none() {
            layers(&p, center - vec2(0., 68.), 34.);
            p.text(
                center - vec2(0., 6.),
                Align2::CENTER_CENTER,
                "选择作品目录",
                FontId::proportional(23.),
                Color32::WHITE,
            );
            p.text(
                center + vec2(0., 28.),
                Align2::CENTER_CENTER,
                "拖入文件夹，或输入路径浏览素材",
                FontId::proportional(14.),
                MUTED,
            );
            if ui
                .put(
                    Rect::from_center_size(center + vec2(0., 80.), vec2(136., 36.)),
                    primary("浏览目录"),
                )
                .clicked()
            {
                self.prompt();
            }
        } else {
            for axis in [Vec2::X, Vec2::Y] {
                p.line_segment(
                    [origin - axis * 13., origin + axis * 13.],
                    Stroke::new(1., MINT),
                );
            }
            p.circle_stroke(origin, 5., Stroke::new(1., MINT));
            p.text(
                rect.center_bottom() - vec2(0., 24.),
                Align2::CENTER_BOTTOM,
                "空画布  ·  当前仅浏览文件信息",
                FontId::proportional(14.),
                MUTED,
            );
        }
    }
}
