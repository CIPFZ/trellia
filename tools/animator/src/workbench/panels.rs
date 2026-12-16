//! 顶栏、只读目录、检查器和状态栏。
use super::*;
use egui::{Align, Button, Frame, Label, Layout, Panel, ScrollArea, vec2};

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(15.).strong());
}

impl Workbench {
    pub(super) fn layout(&mut self, ui: &mut Ui) {
        if !self.dialog
            && ui.ctx().current_pass_index() == 0
            && let Some(pos) = ui.input(|i| {
                i.pointer.interact_pos().filter(|_| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                })
            })
            && self.canvas.y_range().contains(pos.y)
        {
            let grip = ui.style().interaction.resize_grab_radius_side;
            for (id, x) in [
                ("directory", self.canvas.left()),
                ("inspector", self.canvas.right()),
            ] {
                if (pos.x - x).abs() <= grip {
                    ui.data_mut(|data| {
                        data.remove::<egui::containers::panel::PanelState>(Id::new(id))
                    });
                }
            }
        }
        let width = ui.available_width();
        let bar = Frame::NONE
            .fill(DARK)
            .inner_margin(egui::Margin::symmetric(14, 0));
        Panel::top("toolbar")
            .exact_size(48.)
            .resizable(false)
            .frame(bar)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(26., 32.), egui::Sense::hover());
                    super::canvas::layers(ui.painter(), rect.center(), 12.);
                    ui.label(RichText::new("Trellia Animator").size(17.).strong());
                    ui.separator();
                    if ui
                        .button("浏览目录")
                        .on_hover_text("输入路径  ·  Cmd / Ctrl + O")
                        .clicked()
                    {
                        self.prompt();
                    }
                    if let Some(doc) = &mut self.document {
                        ui.colored_label(MINT, doc.name());
                        doc.toolbar(ui);
                        if ui.button("关闭角色").clicked() {
                            self.close_document();
                            ui.ctx().request_repaint();
                        }
                    } else {
                        ui.label(RichText::new("只读").color(MINT));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .selectable_label(self.right && (!self.left || width >= 920.), "检查器")
                            .on_hover_text("显示或折叠右栏")
                            .clicked()
                        {
                            self.right = !(self.right && (!self.left || width >= 920.));
                            if width < 920. && self.right {
                                self.left = false;
                            }
                        }
                        if ui
                            .selectable_label(self.left, "目录")
                            .on_hover_text("显示或折叠左栏")
                            .clicked()
                        {
                            self.left = !self.left;
                            if width < 920. && self.left {
                                self.right = false;
                            }
                        }
                        ui.separator();
                        if ui
                            .button("复位")
                            .on_hover_text("画布回到原点并恢复 100%  ·  0")
                            .clicked()
                        {
                            self.view = View::default();
                        }
                        ui.toggle_value(&mut self.grid, "棋盘")
                            .on_hover_text("切换透明背景  ·  G");
                    });
                });
            });
        Panel::bottom("status")
            .exact_size(28.)
            .resizable(false)
            .frame(bar)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(doc) = &self.document {
                        ui.colored_label(
                            MINT,
                            if doc.preview.reviewing() {
                                "静默回看"
                            } else if doc.preview.playing() {
                                "播放中"
                            } else {
                                "已暂停"
                            },
                        );
                        if !doc.preview.reviewing()
                            && let Some(event) = doc.preview.last()
                        {
                            match event {
                                trellia_animation::Event::Marker(id) => {
                                    ui.colored_label(
                                        AMBER,
                                        doc.preview
                                            .index()
                                            .cues
                                            .iter()
                                            .find(|e| e.id == id)
                                            .map_or("标记", |e| &e.name),
                                    );
                                }
                                trellia_animation::Event::Complete => {
                                    ui.colored_label(AMBER, "完成");
                                }
                            }
                        }
                        ui.label(doc.fault.as_deref().unwrap_or("点击部件查看属性"));
                    } else {
                        ui.colored_label(AMBER, "目录浏览");
                        ui.separator();
                        ui.colored_label(
                            MUTED,
                            if self.root.is_some() {
                                "仅显示文件信息"
                            } else {
                                "未选择目录"
                            },
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.colored_label(
                            MUTED,
                            format!("DPI  {:.2}×", ui.ctx().pixels_per_point()),
                        );
                        ui.separator();
                        ui.label(format!("{:.1}%", self.view.zoom() * 100.));
                        ui.separator();
                        let [x, y] = self.view.offset();
                        ui.colored_label(MUTED, format!("X  {x:.0}    Y  {y:.0}"));
                    });
                });
            });
        if let Some(doc) = &mut self.document {
            let max = (ui.available_height() - 260.).clamp(110., 460.);
            Panel::bottom("timeline")
                .resizable(true)
                .default_size(194_f32.min(max))
                .size_range(100.0..=max)
                .frame(Frame::NONE.fill(PANEL).inner_margin(8))
                .show(ui, |ui| doc.timeline(ui));
        }
        let side = Frame::NONE.fill(PANEL).inner_margin(14);
        let right = self.right && (!self.left || width >= 920.);
        if self.left {
            let max = (width - 480. - if right { 240. } else { 0. }).clamp(196., 380.);
            Panel::left("directory")
                .resizable(true)
                .default_size(224.)
                .size_range(196.0..=max)
                .frame(side)
                .show(ui, |ui| self.directory(ui));
        }
        if right {
            let max = (ui.available_width() - 480.).clamp(228., 420.);
            Panel::right("inspector")
                .resizable(true)
                .default_size(272.)
                .size_range(228.0..=max)
                .frame(side)
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.inspect(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(DARK))
            .show(ui, |ui| self.paint_canvas(ui));
    }

    fn directory(&mut self, ui: &mut Ui) {
        if let Some(doc) = &mut self.document {
            return doc.hierarchy(ui);
        }
        ui.horizontal(|ui| {
            title(ui, "目录");
            ui.colored_label(MUTED, format!("{} 项", self.visible.len()));
        });
        ui.separator();
        let Some(root) = &self.root else {
            ui.add_space(10.);
            ui.colored_label(MUTED, "还没有打开目录");
            if ui
                .link("浏览当前文件夹")
                .on_hover_text("列出启动位置的文件和子目录")
                .clicked()
            {
                self.navigate(PathBuf::from("."));
            }
            return;
        };
        let mut next = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(root.parent().is_some(), Button::new("上级"))
                .on_hover_text("返回父目录")
                .clicked()
            {
                next = root.parent().map(PathBuf::from);
            }
            let name = root
                .file_name()
                .unwrap_or(root.as_os_str())
                .to_string_lossy();
            ui.add(Label::new(RichText::new(name).color(MINT)).truncate())
                .on_hover_text(root.display().to_string());
        });
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.search)
                    .id(Id::new("search"))
                    .hint_text("搜索文件名")
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text("筛选当前目录  ·  Cmd / Ctrl + F")
            .changed()
        {
            let query = self.search.to_lowercase();
            self.visible.clear();
            self.visible.extend(
                self.entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        entry
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&query)
                    })
                    .map(|(i, _)| i),
            );
        }
        if self.visible.is_empty() {
            ui.colored_label(MUTED, "没有匹配项");
        }
        ui.spacing_mut().item_spacing.y = 2.;
        ui.spacing_mut().button_padding.y = 4.;
        ScrollArea::vertical()
            .id_salt(root)
            .auto_shrink([false, false])
            .show_rows(ui, 27., self.visible.len(), |ui, rows| {
                for row in rows {
                    let index = self.visible[row];
                    let entry = &self.entries[index];
                    let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                    let selected = self.selected == Some(index);
                    let response = file_row(ui, &name, entry.directory, selected)
                        .on_hover_text(entry.path.display().to_string());
                    if response.clicked() {
                        self.selected = Some(index);
                    }
                    if (entry.directory
                        || entry
                            .path
                            .file_name()
                            .is_some_and(|v| v == character_player::MANIFEST))
                        && (response.double_clicked()
                            || (response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter))))
                    {
                        next = Some(entry.path.clone());
                    }
                }
            });
        if let Some(path) = next {
            self.navigate(path);
        }
    }

    fn inspect(&mut self, ui: &mut Ui) {
        if let Some(doc) = &mut self.document {
            return doc.inspect(ui);
        }
        title(ui, "检查器");
        ui.separator();
        ui.add_space(4.);
        ui.colored_label(MINT, "画布视图");
        let mut percent = self.view.zoom() * 100.;
        ui.horizontal(|ui| {
            ui.label("缩放");
            ui.spacing_mut().slider_width = (ui.available_width() - 74.).max(54.);
            if ui
                .add(
                    egui::Slider::new(&mut percent, 12.5..=800.)
                        .logarithmic(true)
                        .suffix("%"),
                )
                .on_hover_text("以画布中心缩放，可点击数值输入百分比")
                .changed()
            {
                self.view
                    .zoom_at([0.; 2], percent / (100. * self.view.zoom()));
            }
        });
        let [x, y] = self.view.offset();
        ui.label(format!("平移     X  {x:.0}      Y  {y:.0}"));
        ui.checkbox(&mut self.grid, "透明棋盘背景")
            .on_hover_text("切换画布背景  ·  G");
        ui.add_space(8.);
        ui.separator();
        ui.colored_label(MINT, "文件信息");
        if let Some(entry) = self.selected.map(|i| &self.entries[i]) {
            ui.add(Label::new(entry.path.display().to_string()).wrap());
            if entry.directory {
                if ui.button("进入目录").clicked() {
                    self.navigate(entry.path.clone());
                }
            } else {
                ui.label(format!("文件大小    {} 字节", entry.bytes));
            }
        } else {
            ui.colored_label(MUTED, "在目录中选择一项查看详情");
        }
        ui.add_space(8.);
        ui.separator();
        ui.label("画布操作");
        egui::Grid::new("shortcuts")
            .spacing(vec2(16., 9.))
            .show(ui, |ui| {
                for (action, key) in [
                    ("平移", "拖动 / 双指滑动"),
                    ("缩放", "捏合 / 滚轮 / + / −"),
                    ("复位", "0"),
                    ("切换棋盘", "G"),
                ] {
                    ui.colored_label(MUTED, action);
                    ui.label(key);
                    ui.end_row();
                }
            });
    }
}

// 使用同一个可聚焦按钮承载图标和名称，避免用字体中的特殊符号区分类型。
fn file_row(ui: &mut Ui, name: &str, directory: bool, selected: bool) -> egui::Response {
    let id = Id::new("entry-icon");
    let icon = egui::Atom::custom(id, vec2(16., 16.));
    let row = Button::selectable(selected, (icon, name, egui::Atom::grow()))
        .truncate()
        .min_size(vec2(ui.available_width(), 27.))
        .atom_ui(ui);
    if let Some(rect) = row.rect(id) {
        let p = ui.painter();
        let at = |x, y| rect.min + vec2(x, y);
        if directory {
            p.rect_filled(Rect::from_min_max(at(1., 2.), at(8., 6.)), 1., AMBER);
            p.rect_filled(Rect::from_min_max(at(1., 4.), at(15., 14.)), 2., AMBER);
            p.line_segment([at(2., 6.), at(14., 6.)], egui::Stroke::new(1., INK));
        } else {
            let line = egui::Stroke::new(1.2, if selected { MINT } else { MUTED });
            p.rect_stroke(
                rect.shrink2(vec2(2.5, 1.)),
                1.,
                line,
                egui::StrokeKind::Inside,
            );
            for y in [6., 9.] {
                p.line_segment([at(5., y), at(11., y)], line);
            }
        }
        if selected {
            let marker = Rect::from_min_size(
                row.rect.left_top() + vec2(0., 4.),
                vec2(3., row.rect.height() - 8.),
            );
            p.rect_filled(marker, 1., MINT);
        }
    }
    row.response
}
