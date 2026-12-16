//! 画面和拾取共用最终层序。状态只属于本次打开的资源组。
use super::*;
use character_player::{Package, draw::Drawing, format::Manifest};
use egui::{Pos2, Stroke};
use trellia_animation::{Part, Pose, Vec2};
use trellia_animator::preview::Preview;
use trellia_egui::{Canvas, CanvasDevice};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Joint(u32),
    Slot(u32),
}

struct Picture {
    view: View,
    rect: Rect,
    clip: Rect,
    parts: Vec<Part>,
    mirror: bool,
}
impl Picture {
    fn hit(&self, p: Pos2) -> Option<(u32, u32)> {
        if !self.clip.contains(p) {
            return None;
        }
        let point = Vec2::from(self.view.local((p - self.rect.center()).into()));
        self.parts
            .iter()
            .rev()
            .find(|v| v.opacity > 0. && v.pick(point).is_some())
            .map(|v| (v.slot, v.attachment))
    }
}
pub(crate) struct Document {
    pub(crate) canvas: Canvas,
    pub(crate) fault: Option<String>,
    drawing: Drawing,
    pub(super) timeline: super::timeline::Timeline,
    pub(crate) preview: Preview,
    #[cfg(test)]
    pub(crate) ruler: Rect,
    selected: Option<Selection>,
    order: bool,
    search: String,
    joints: bool,
    fit: bool,
    picture: Option<Picture>,
    pressed: Option<((u32, u32), Pos2)>,
}
impl Document {
    pub(super) fn new(pkg: Package, index: Manifest) -> Result<Self, String> {
        let preview = Preview::new(&pkg, index).map_err(|e| e.to_string())?;
        let drawing = Drawing::new(pkg.pictures, &pkg.attachments);
        Ok(Self {
            preview,
            #[cfg(test)]
            ruler: Rect::NOTHING,
            drawing,
            timeline: Default::default(),
            canvas: Canvas::default(),
            fault: None,
            selected: None,
            order: false,
            search: String::new(),
            joints: true,
            fit: true,
            picture: None,
            pressed: None,
        })
    }
    pub(crate) fn pose(&self) -> &Pose {
        self.preview.pose()
    }
    pub(super) fn name(&self) -> &str {
        &self.preview.index().character.name
    }
    #[cfg(test)]
    pub(super) fn selected_slot(&self) -> Option<u32> {
        match self.selected {
            Some(Selection::Slot(id)) => Some(id),
            _ => None,
        }
    }
    pub(super) fn cancel(&mut self) {
        self.pressed = None;
    }
    // 只读取上一张已显示的画面，不能用本帧推进后的附件重新裁决点击。
    pub(super) fn gestures(&mut self, ctx: &Context, view: View, active: bool) {
        if !active
            || !self
                .picture
                .as_ref()
                .is_some_and(|p| p.view == view && p.mirror == self.preview.mirrored())
        {
            self.cancel();
            return;
        }
        ctx.input(|input| {
            for ev in &input.events {
                let Some(last) = &self.picture else { break };
                match *ev {
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        ..
                    } => {
                        if pressed {
                            self.pressed = last.hit(pos).map(|hit| (hit, pos));
                        } else if let Some((hit, at)) = self.pressed.take()
                            && pos.distance(at) < 5.
                            && last.hit(pos) == Some(hit)
                        {
                            self.selected = Some(Selection::Slot(hit.0));
                            self.clicked();
                        }
                    }
                    Event::PointerMoved(pos)
                        if self.pressed.is_some_and(|(_, at)| {
                            pos.distance(at) >= 5. || !last.clip.contains(pos)
                        }) =>
                    {
                        self.cancel()
                    }
                    Event::PointerGone
                    | Event::WindowFocused(false)
                    | Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        ..
                    } => self.cancel(),
                    _ => {}
                }
            }
        });
    }
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        if ui.button("适配").clicked() {
            self.fit = true;
        }
        if self.preview.status().is_none()
            && ui
                .selectable_label(self.preview.mirrored(), "镜像")
                .clicked()
        {
            let idx = self
                .preview
                .index()
                .clips
                .iter()
                .position(|c| c.id == self.preview.clip().id)
                .unwrap_or_default();
            if let Err(e) =
                self.preview
                    .sample(idx, self.preview.position(), !self.preview.mirrored())
            {
                self.fault = Some(e.to_string());
            }
            self.cancel();
            self.fit = true;
        }
        ui.toggle_value(&mut self.joints, "关节");
    }
    pub(super) fn hierarchy(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.order, false, "层级");
            ui.selectable_value(&mut self.order, true, "绘制顺序");
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("查找关节或插槽")
                .id(Id::new("search")),
        );
        ui.separator();
        let index = self.preview.index();
        let slots = self.preview.pose().slots();
        let filter = self.search.to_lowercase();
        let show_slot = |ui: &mut Ui,
                         selected: &mut Option<Selection>,
                         state: &trellia_animation::SlotState| {
            if let Some(s) = index.slots.iter().find(|s| s.id == state.id)
                && s.name.to_lowercase().contains(&filter)
            {
                let label = if !state.visible {
                    "隐藏".to_string()
                } else {
                    state.attachment.map_or("空".into(), |v| format!("#{v}"))
                };
                let item = Some(Selection::Slot(s.id));
                if ui
                    .selectable_label(*selected == item, format!("  ◇  {}   {label}", s.name))
                    .clicked()
                {
                    *selected = item;
                }
            }
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.order {
                ui.colored_label(MUTED, "最前层在上");
                for s in slots.iter().rev() {
                    show_slot(ui, &mut self.selected, s);
                }
            } else {
                for j in &index.joints {
                    let mut depth = 0;
                    let mut parent = j.parent;
                    while let Some(p) = parent
                        && depth < 6
                    {
                        depth += 1;
                        parent = index
                            .joints
                            .iter()
                            .find(|j| j.id == p)
                            .and_then(|j| j.parent);
                    }
                    ui.horizontal_top(|ui| {
                        ui.add_space(9. * depth as f32);
                        ui.vertical(|ui| {
                            if j.name.to_lowercase().contains(&filter) {
                                let item = Some(Selection::Joint(j.id));
                                if ui
                                    .selectable_label(
                                        self.selected == item,
                                        format!("○  {}", j.name),
                                    )
                                    .clicked()
                                {
                                    self.selected = item;
                                }
                            }
                            for s in index.slots.iter().filter(|s| s.joint == j.id) {
                                if let Some(v) = slots.iter().find(|v| v.id == s.id) {
                                    show_slot(ui, &mut self.selected, v);
                                }
                            }
                        });
                    });
                }
            }
        });
    }
    pub(super) fn inspect(&mut self, ui: &mut Ui) {
        let index = self.preview.index();
        ui.colored_label(MINT, self.name());
        ui.label(format!(
            "{}   第 {:.2} 格",
            if self.preview.status().is_some() {
                "试演"
            } else {
                &self.preview.clip().name
            },
            self.preview
                .status()
                .map_or(u64::from(self.preview.position()), |s| s.time) as f64
                / 120.,
        ));
        ui.separator();
        let joint = match self.selected {
            Some(Selection::Joint(id)) => id,
            Some(Selection::Slot(id)) => {
                let Some(s) = index.slots.iter().find(|s| s.id == id) else {
                    return;
                };
                ui.heading(format!("{}  #{}", s.name, id));
                ui.label(format!(
                    "附件来源  {}",
                    self.preview
                        .source(trellia_animation::Property::Attachment(id))
                ));
                if let Some(st) = self.pose().slots().iter().find(|v| v.id == id) {
                    ui.label(format!(
                        "{}  ·  透明度 {:.0}%",
                        if st.visible { "可见" } else { "隐藏" },
                        st.opacity * 100.
                    ));
                    if let Some(a) = s.attachments.iter().find(|a| Some(a.id) == st.attachment) {
                        ui.label(format!("附件 #{}   锚点 {:?}", a.id, a.anchor));
                        if let Some(img) = index.images.iter().find(|i| i.id == a.image) {
                            ui.label(&img.path);
                            ui.label(format!("{} × {} px", img.size.0, img.size.1));
                        }
                    }
                }
                s.joint
            }
            None => {
                ui.colored_label(MUTED, "点击角色部件或从左栏选择关节");
                return;
            }
        };
        let mut path = vec![];
        let mut next = Some(joint);
        while let Some(j) = index.joints.iter().find(|j| Some(j.id) == next) {
            path.push(j.name.as_str());
            next = j.parent;
        }
        path.reverse();
        ui.separator();
        ui.colored_label(MINT, path.join("  ›  "));
        ui.label(format!(
            "旋转来源  {}",
            self.preview
                .source(trellia_animation::Property::Rotation(joint))
        ));
        ui.label(format!(
            "平移来源  {}",
            self.preview
                .source(trellia_animation::Property::Translation(joint))
        ));
        if let Some(t) = self.pose().local(joint) {
            ui.label(format!(
                "关节 #{joint}\n位置  {:.2}, {:.2}\n旋转  {:.2}°\n缩放  {:.2}, {:.2}",
                t.translation.x,
                t.translation.y,
                t.rotation.to_degrees(),
                t.scale.x,
                t.scale.y
            ));
        }
    }
    pub(super) fn adapt(&mut self, view: &mut View, rect: Rect) {
        if !self.fit || rect.width() < 32. || rect.height() < 32. {
            return;
        }
        let mut bounds = Rect::NOTHING;
        for part in self.pose().parts().iter().filter(|p| p.opacity > 0.) {
            for v in corners(part) {
                bounds.extend_with(Pos2::new(v.x, v.y));
            }
        }
        if bounds.is_finite() && bounds.is_positive() {
            *view = View::default();
            view.zoom_at(
                [0.; 2],
                0.85 * (rect.width() / bounds.width()).min(rect.height() / bounds.height()),
            );
            view.pan((-bounds.center().to_vec2() * view.zoom()).into());
        }
        self.fit = false;
    }
    pub(super) fn prepare(&mut self, ui: &Ui, device: &CanvasDevice) -> Result<(), String> {
        let limits = device.limits(ui.ctx()).map_err(|e| format!("{e:?}"))?;
        self.canvas
            .prepare(ui.ctx(), limits, self.drawing.resources())
            .map_err(|e| format!("{e:?}"))?;
        let mut p = ui.painter_at(Rect::NOTHING);
        p.set_invisible();
        self.canvas
            .paint(
                &p,
                limits,
                Pos2::ZERO,
                1.,
                self.drawing.frame(self.preview.pose()),
            )
            .map_err(|e| format!("{e:?}"))
    }
    pub(super) fn render(
        &mut self,
        p: &egui::Painter,
        device: &CanvasDevice,
        view: View,
        rect: Rect,
        interactive: bool,
    ) {
        let origin = rect.center() + egui::Vec2::from(view.offset());
        let zoom = view.zoom();
        let result = device.limits(p.ctx()).and_then(|limits| {
            self.canvas
                .prepare(p.ctx(), limits, self.drawing.resources())?;
            self.canvas.paint(
                p,
                limits,
                origin,
                zoom,
                self.drawing.frame(self.preview.pose()),
            )
        });
        if let Err(e) = result {
            self.fault = Some(format!("画布不可用 · {e:?}"));
            self.picture = None;
            self.cancel();
            return;
        }
        let xy = |v: Vec2| origin + egui::vec2(v.x, v.y) * zoom;
        let clip = p.clip_rect().intersect(rect.shrink(5.));
        let mirror = self.preview.mirrored();
        let valid = self.picture.as_ref().is_some_and(|last| {
            last.clip == clip && last.view == view && last.rect == rect && last.mirror == mirror
        });
        if !interactive || !valid {
            self.cancel();
        }
        if self.joints {
            for j in &self.preview.index().joints {
                if let Some(m) = self.pose().joint(j.id) {
                    let pos = xy(m.translation);
                    if let Some(parent) = j.parent.and_then(|id| self.pose().joint(id)) {
                        p.line_segment([xy(parent.translation), pos], Stroke::new(1.5, MINT));
                    }
                    p.circle_filled(
                        pos,
                        4.,
                        if self.selected == Some(Selection::Joint(j.id)) {
                            AMBER
                        } else {
                            MINT
                        },
                    );
                    p.circle_stroke(pos, 4., Stroke::new(1., DARK));
                }
            }
        }
        if let Some(Selection::Slot(id)) = self.selected
            && let Some(part) = self.pose().parts().iter().find(|v| v.slot == id)
        {
            p.add(egui::Shape::closed_line(
                corners(part).map(xy).to_vec(),
                Stroke::new(1.5, AMBER),
            ));
        }
        let mut parts = self.picture.take().map(|v| v.parts).unwrap_or_default();
        parts.clear();
        parts.extend_from_slice(self.pose().parts());
        self.picture = Some(Picture {
            view,
            rect,
            clip,
            parts,
            mirror,
        });
    }
}
fn corners(p: &Part) -> [Vec2; 4] {
    [
        p.origin,
        p.origin + p.u,
        p.origin + p.u + p.v,
        p.origin + p.v,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_uses_visible_order_and_clip() {
        let (p, i) = character_player::inspect(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"),
            &Default::default(),
        )
        .unwrap();
        let d = Document::new(p, i).unwrap();
        let body = d.pose().parts()[0];
        let mut top = body;
        top.slot = 88;
        let rect = Rect::from_center_size(Pos2::ZERO, egui::vec2(500., 500.));
        let mut picture = Picture {
            view: View::default(),
            rect,
            clip: rect,
            parts: vec![body, top],
            mirror: false,
        };
        assert_eq!(picture.hit(Pos2::ZERO), Some((88, 1)));
        picture.parts[1].opacity = 0.;
        assert_eq!(picture.hit(Pos2::ZERO), Some((1, 1)));
        picture.clip = Rect::NOTHING;
        assert_eq!(picture.hit(Pos2::ZERO), None);
    }
}
