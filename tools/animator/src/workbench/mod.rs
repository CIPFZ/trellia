//! 只读目录、输入归属和单窗口布局。无游戏循环或设备初始化。
mod canvas;
mod character;
use character::Document;
mod panels;
mod resources;
mod timeline;
use egui::{self, Color32, Context, Event, Id, ImeEvent, Key, Rect, RichText, Ui};
use std::path::PathBuf;
use trellia_animator::{Entry, View};

const MINT: Color32 = Color32::from_rgb(116, 227, 188);
const AMBER: Color32 = Color32::from_rgb(244, 185, 100);
const PANEL: Color32 = Color32::from_rgb(36, 39, 45);
const DARK: Color32 = Color32::from_rgb(26, 29, 34);
const MUTED: Color32 = Color32::from_rgb(157, 166, 180);
const INK: Color32 = Color32::from_rgb(20, 47, 42);

pub(super) struct Workbench {
    pub(crate) document: Option<Document>,
    device: trellia_egui::CanvasDevice,
    retired: Option<Document>,
    loader: resources::Loader,
    context: Context,
    root: Option<PathBuf>,
    pub(super) entries: Vec<Entry>,
    pub(super) selected: Option<usize>,
    visible: Vec<usize>,
    search: String,
    pub(super) path: String,
    pub(super) dialog: bool,
    focus_path: bool,
    error: Option<String>,
    composing: bool,
    wheel_on_canvas: Option<bool>,
    left: bool,
    right: bool,
    pub(super) view: View,
    pub(super) grid: bool,
    pub(super) canvas: Rect,
    checker: egui::TextureHandle,
}

fn hidden(viewport: &egui::ViewportInfo) -> bool {
    viewport.minimized == Some(true) || viewport.occluded == Some(true)
}

impl Workbench {
    fn suspend(&mut self, ctx: &Context) {
        if let Some(doc) = &mut self.document {
            doc.suspend();
        }
        self.composing = false;
        self.wheel_on_canvas = None;
        ctx.stop_dragging();
    }

    pub(super) fn new(ctx: &Context) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8., 7.);
            s.spacing.button_padding = egui::vec2(10., 6.);
            s.spacing.interact_size.y = 26.;
            s.visuals.panel_fill = PANEL;
            s.visuals.window_fill = PANEL;
            s.visuals.extreme_bg_color = DARK;
            s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(52, 57, 65);
            s.visuals.widgets.inactive.weak_bg_fill = s.visuals.widgets.inactive.bg_fill;
            s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(214, 220, 228);
            s.visuals.selection.bg_fill = Color32::from_rgb(40, 83, 73);
            s.visuals.selection.stroke.color = MINT;
            s.visuals.hyperlink_color = MINT;
            s.text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
            s.text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
        });
        let a = Color32::from_rgb(29, 32, 37);
        let b = Color32::from_rgb(33, 36, 41);
        let checker = ctx.load_texture(
            "透明背景",
            egui::ColorImage::new([2, 2], vec![a, b, b, a]),
            egui::TextureOptions::NEAREST_REPEAT,
        );
        Self {
            document: None,
            retired: None,
            loader: Default::default(),
            context: ctx.clone(),
            device: Default::default(),
            root: None,
            entries: vec![],
            selected: None,
            visible: vec![],
            search: String::new(),
            path: String::new(),
            dialog: false,
            focus_path: false,
            error: None,
            composing: false,
            wheel_on_canvas: None,
            left: true,
            right: true,
            view: View::default(),
            grid: true,
            canvas: Rect::NOTHING,
            checker,
        }
    }

    pub(super) fn open(&mut self, path: PathBuf) -> std::io::Result<()> {
        let path = path.canonicalize()?;
        let dir = if path.is_dir() {
            &path
        } else {
            path.parent()
                .ok_or_else(|| std::io::Error::other("无父目录"))?
        };
        let entries = trellia_animator::list(dir)?;
        let selected = if dir == path {
            None
        } else {
            Some(
                entries
                    .iter()
                    .position(|e| e.path == path)
                    .ok_or_else(|| std::io::Error::other("请选择目录或普通文件"))?,
            )
        };
        self.root = Some(dir.to_owned());
        self.selected = selected;
        self.visible = (0..entries.len()).collect();
        self.entries = entries;
        if self.document.is_none() {
            self.view = View::default();
        }
        self.search.clear();
        self.wheel_on_canvas = None;
        self.error = None;
        self.dialog = false;
        self.left = true;
        Ok(())
    }

    pub(super) fn navigate(&mut self, path: PathBuf) {
        let role = path
            .file_name()
            .is_some_and(|v| v == character_player::MANIFEST)
            || path.join(character_player::MANIFEST).is_file();
        let result = if role {
            if self.document.is_some() {
                Err("请先关闭当前角色再打开其他目录".to_string())
            } else {
                self.loader.enqueue(path.clone());
                self.context.request_repaint();
                self.dialog = false;
                self.error = None;
                Ok(())
            }
        } else {
            self.open(path.clone()).map_err(|e| e.to_string())
        };
        if let Err(e) = result {
            self.path = path.to_string_lossy().into_owned();
            self.error = Some(format!("无法浏览该路径 · {e}"));
            self.dialog = true;
            self.focus_path = true;
        }
    }

    pub(super) fn prompt(&mut self) {
        self.path = self
            .root
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.error = None;
        self.dialog = true;
        self.focus_path = true;
    }

    // egui 的焦点处理先于控件。组字期间先把候选确认、取消键留给输入法。
    pub(super) fn filter_input(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        self.device.observe(raw);
        // eframe 隐藏时可能只调用 raw_input_hook 和 logic，并把原始输入累积到恢复帧。
        // 在此处废弃未交付的用户操作，保留 viewport 的关闭请求等宿主事件。
        if hidden(raw.viewport()) {
            self.suspend(ctx);
            raw.events.clear();
            raw.dropped_files.clear();
            raw.hovered_files.clear();
            return;
        }
        if !raw.focused {
            if let Some(d) = &mut self.document {
                d.cancel();
            }
            self.composing = false;
            self.wheel_on_canvas = None;
            return;
        }
        if !self.dialog {
            self.route_wheel(ctx.pointer_hover_pos(), raw);
        } else {
            self.wheel_on_canvas = None;
        }
        let mut ime = self.composing;
        for event in &raw.events {
            if let Event::Ime(action) = event {
                ime = true;
                self.composing =
                    matches!(action, ImeEvent::Preedit { text, .. } if !text.is_empty());
            }
        }
        if ime {
            raw.events.retain(|event| {
                !matches!(
                    event,
                    Event::Key {
                        key: Key::Enter | Key::Escape,
                        pressed: true,
                        ..
                    }
                )
            });
        }
    }

    // 在 egui 消耗事件之前判定键盘归属。提交候选的同一批也归输入法。
    fn input(&mut self, ctx: &Context) -> bool {
        if ctx.current_pass_index() != 0 {
            return true;
        }
        if !ctx.input(|i| i.focused) {
            self.composing = false;
            ctx.stop_dragging();
            return true;
        }
        let ime =
            self.composing || ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Ime(_))));
        if ime {
            return true;
        }
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
        {
            self.navigate(path);
            return true;
        }
        if self.dialog {
            return false;
        }
        if ctx.text_edit_focused() || ctx.memory(|m| m.has_focus(Id::new("search"))) {
            return true;
        }
        let command = ctx.input(|i| i.modifiers.command);
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        if command && pressed(Key::O) {
            self.prompt();
        } else if command && pressed(Key::F) {
            self.left = true;
            ctx.memory_mut(|m| m.request_focus(Id::new("search")));
        } else if ctx.input(|i| i.modifiers.shift_only())
            && (pressed(Key::Plus) || pressed(Key::Equals))
        {
            self.view.zoom_at([0.; 2], 1.25);
        } else if ctx.input(|i| i.modifiers.is_none()) {
            if let Some(doc) = &mut self.document {
                if pressed(Key::Space) {
                    doc.toggle();
                }
                if pressed(Key::ArrowLeft) || pressed(Key::ArrowRight) {
                    doc.step(pressed(Key::ArrowRight));
                }
            }
            if pressed(Key::G) {
                self.grid = !self.grid;
            }
            if pressed(Key::Num0) {
                self.view = View::default();
            }
            if pressed(Key::Plus) || pressed(Key::Equals) {
                self.view.zoom_at([0.; 2], 1.25);
            }
            if pressed(Key::Minus) {
                self.view.zoom_at([0.; 2], 0.8);
            }
        }
        false
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // 隐藏时即使进入 UI 或重排也不运行定位、播放、布局或周期重绘。
        if ctx.input(|i| hidden(i.viewport())) {
            self.suspend(&ctx);
            return;
        }
        self.resources(ui);
        let block = self.input(&ctx);
        if ctx.current_pass_index() == 0
            && let Some(doc) = &mut self.document
        {
            let active = !block && !self.dialog && !egui::Popup::is_any_open(&ctx);
            doc.gestures(&ctx, self.view, active);
            doc.tick(&ctx);
        }
        self.layout(ui);
        if self.dialog {
            let modal = egui::Modal::new(Id::new("path-dialog"))
                .frame(
                    egui::Frame::popup(&ctx.global_style())
                        .inner_margin(20)
                        .corner_radius(10.),
                )
                .show(&ctx, |ui| {
                    ui.set_width(460.);
                    ui.spacing_mut().item_spacing.y = 12.;
                    ui.heading("浏览目录");
                    ui.label("输入目录或文件路径，也可以将它拖入工作台。");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .margin(8)
                            .desired_width(f32::INFINITY),
                    );
                    if std::mem::take(&mut self.focus_path) {
                        field.request_focus();
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(AMBER, error);
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            self.dialog = false;
                        }
                        ui.add_enabled(!self.path.is_empty(), primary("浏览"))
                            .clicked()
                            || enter
                    })
                    .inner
                });
            if !block {
                if modal.inner {
                    self.navigate(PathBuf::from(&self.path));
                } else if modal.should_close() {
                    self.dialog = false;
                }
            }
            if !self.dialog {
                self.composing = false;
                ctx.request_repaint();
            }
        }
    }
}

fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).strong().color(INK)).fill(MINT)
}
