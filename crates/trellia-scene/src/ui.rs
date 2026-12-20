//! 可在 [`Scene::ui`](crate::Scene::ui) 或 [`UiHooks`](crate::UiHooks) 里组合的局部皮肤与控件。
//! 对应 UC-40、UC-41、UC-60、UC-61。调用方持有值与对话框，不更改模拟或全局样式。
//!
//! ```
//! use trellia_scene::{egui, ui};
//!
//! fn preferences(panel: &mut egui::Ui, enabled: &mut bool, level: &mut f32) {
//!     panel.scope(|panel| {
//!         ui::Theme::light().scaled(1.25).apply(panel);
//!         ui::toggle(panel, enabled, "Sound");
//!         panel.add_enabled_ui(*enabled, |panel| ui::slider(panel, level, 0.0..=1.0));
//!     });
//! }
//! ```

mod confirm;
mod reader;
pub mod text;
pub use confirm::ConfirmDialog;
pub use reader::{TextAction, TextReader, TextResponse, TextSpeed};
pub use text::ParagraphStyle;

use egui::{
    Button, Color32, Event, Key, Rect, Response, Sense, Stroke, TextStyle, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use std::ops::RangeInclusive;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// 一组可单独改色的局部样式。尺寸使用 egui 逻辑点。对应 UC-25、UC-60、UC-61。
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// 画布底色。
    pub background: Color32,
    /// 面板和对话框底色。
    pub surface: Color32,
    /// 次按钮底色。
    pub control: Color32,
    /// 控件及分组描边。
    pub border: Color32,
    /// 正文。
    pub text: Color32,
    /// 辅助文字。
    pub muted: Color32,
    /// 主按钮、焦点和选中状态。
    pub accent: Color32,
    /// 主按钮文字。
    pub on_accent: Color32,
    dark: bool,
    scale: f32,
}

impl Theme {
    /// 深蓝底和薄荷色强调。对应 UC-60、UC-61。
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            background: rgb(0x101821),
            surface: rgb(0x1a2734),
            control: rgb(0x263849),
            border: rgb(0x405366),
            text: rgb(0xeff6fc),
            muted: rgb(0xb3c4d5),
            accent: rgb(0x71e5c5),
            on_accent: rgb(0x092d2a),
            dark: true,
            scale: 1.0,
        }
    }

    /// 雾白底和墨绿色强调。对应 UC-60、UC-61。
    #[must_use]
    pub const fn light() -> Self {
        Self {
            background: rgb(0xeef3f5),
            surface: Color32::WHITE,
            control: rgb(0xeff4f6),
            border: rgb(0xc5d2dc),
            text: rgb(0x182c3b),
            muted: rgb(0x50657a),
            accent: rgb(0x006e60),
            on_accent: Color32::WHITE,
            dark: false,
            scale: 1.0,
        }
    }

    /// 设置绝对倍率，限制在 0.75 到 2 倍，非有限值回到 1 倍。对应 UC-25、UC-60。
    #[must_use]
    pub fn scaled(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() {
            scale.clamp(0.75, 2.0)
        } else {
            1.0
        };
        self
    }

    /// 仅修改传入的 Ui 及后续子控件。用 `ui.scope` 限定生效范围。对应 UC-25、UC-60。
    pub fn apply(&self, ui: &mut Ui) {
        let s = self.scale;
        let style = ui.style_mut();
        for (name, size) in [
            (TextStyle::Small, 13.),
            (TextStyle::Body, 16.),
            (TextStyle::Button, 16.),
            (TextStyle::Heading, 24.),
            (TextStyle::Monospace, 15.),
        ] {
            if let Some(font) = style.text_styles.get_mut(&name) {
                font.size = size * s;
            }
        }
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = vec2(10., 10.) * s;
        style.spacing.interact_size = vec2(44., 40.) * s;
        style.spacing.button_padding = vec2(16., 7.) * s;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.slider_rail_height = 6. * s;
        let v = &mut style.visuals;
        v.dark_mode = self.dark;
        v.panel_fill = self.background;
        v.window_fill = self.surface;
        v.window_stroke = Stroke::new(1., self.border);
        v.weak_text_color = Some(self.muted);
        v.widgets.noninteractive.bg_stroke = v.window_stroke;
        v.widgets.noninteractive.fg_stroke.color = self.text;
        v.selection.bg_fill = self.accent;
        v.selection.stroke = Stroke::new(1., self.on_accent);
        v.slider_trailing_fill = true;
        v.extreme_bg_color = self.border;
        let w = &mut v.widgets;
        for (part, tint) in [
            (&mut w.inactive, 0.),
            (&mut w.hovered, 0.10),
            (&mut w.active, 0.18),
        ] {
            part.weak_bg_fill = self.control.lerp_to_gamma(self.accent, tint);
            part.bg_fill = if tint > 0. { self.accent } else { self.border };
            part.fg_stroke = Stroke::new(1.5, self.text);
            part.bg_stroke = Stroke::new(1., if tint > 0. { self.accent } else { self.border });
            part.corner_radius = (9. * s).into();
            part.expansion = 0.;
        }
    }
}

// egui 将按键重复也解释为点击。只过滤当前控件已获得焦点时的激活键，保留其他快捷键。
fn prepare_click(ui: &Ui) {
    let id = ui.next_auto_id();
    if ui.memory(|m| m.has_focus(id)) {
        ui.input_mut(|input| {
            let focused = input.focused;
            input.events.retain(|event| match event {
                Event::Key {
                    key: Key::Enter | Key::Space,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => focused && !repeat && !modifiers.any(),
                _ => true,
            });
        });
    }
}

fn focus(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let v = ui.visuals();
        ui.painter().rect_stroke(
            response.rect.expand(3.),
            v.widgets.active.corner_radius,
            Stroke::new(2., v.selection.bg_fill),
            egui::StrokeKind::Inside,
        );
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    }
}

/// 主操作按钮。用 `ui.add_enabled_ui` 控制可用性。对应 UC-40、UC-41、UC-60。
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    prepare_click(ui);
    let response = ui.add(
        Button::new(text)
            .selected(true)
            .stroke(Stroke::NONE)
            .wrap()
            .min_size(ui.spacing().interact_size),
    );
    focus(ui, &response);
    response
}

/// 次操作按钮。支持与主按钮相同的键盘导航。对应 UC-40、UC-41、UC-60。
pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    prepare_click(ui);
    let response = ui.add(
        Button::new(text)
            .wrap()
            .min_size(ui.spacing().interact_size),
    );
    focus(ui, &response);
    response
}

/// 带可点击标签的开关。值变化时返回的 `Response::changed()` 为真。对应 UC-41、UC-52、UC-60。
pub fn toggle(ui: &mut Ui, value: &mut bool, text: &str) -> Response {
    prepare_click(ui);
    let h = ui.spacing().interact_size.y;
    let gap = if text.is_empty() {
        0.
    } else {
        ui.spacing().item_spacing.x
    };
    let width = h * 1.15;
    let label = ui.painter().layout(
        text.into(),
        TextStyle::Button.resolve(ui.style()),
        ui.visuals().text_color(),
        (ui.available_width() - width - gap).max(1.),
    );
    let mut response = ui.allocate_response(
        vec2(width + gap + label.size().x, h.max(label.size().y)),
        Sense::click(),
    );
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, text));
    let v = ui.visuals();
    let x = response.rect.left();
    let y = response.rect.center().y;
    let rail = Rect::from_center_size(pos2(x + width * 0.5, y), vec2(width, h * 0.65));
    let (fill, dot) = if *value {
        (v.selection.bg_fill, v.selection.stroke.color)
    } else {
        (v.weak_text_color(), v.window_fill)
    };
    let r = rail.height() / 2.;
    let center = pos2(
        if *value {
            rail.right() - r
        } else {
            rail.left() + r
        },
        y,
    );
    let painter = ui.painter();
    painter.rect_filled(rail, r, fill);
    painter.circle_filled(
        center,
        r * if response.hovered() { 0.85 } else { 0.72 },
        dot,
    );
    painter.galley(
        pos2(rail.right() + gap, y - label.size().y / 2.),
        label,
        v.text_color(),
    );
    focus(ui, &response);
    response
}

/// 填满可用宽度的水平滑杆，支持左右方向键。值与范围应为有限数。对应 UC-52、UC-71。
pub fn slider(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>) -> Response {
    let width = ui.available_width();
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().slider_width = width;
            ui.add(egui::Slider::new(value, range).show_value(false))
        })
        .inner;
    focus(ui, &response);
    response
}
