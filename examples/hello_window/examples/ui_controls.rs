//! 通用 UI 的两种用法：实时偏好面板、带确认框的缩放工具栏。对应 UC-25、UC-40、UC-41、UC-60、UC-61。
//! `cargo run -p hello_window --example ui_controls`。所有设置都仅在当前窗口生效。

#![forbid(unsafe_code)]

use hello_window::dialogue::FontSource;
use trellia::{
    egui::{self, Align, Align2, Color32, Context, Frame, Id, Layout, RichText, Sense, Ui},
    prelude::*,
    ui::{ConfirmDialog, Theme, primary, secondary, slider, toggle},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let font_path = std::env::var_os("TRELLIA_UI_FONT")
        .map(std::path::PathBuf::from)
        .or_else(|| FontSource::system().map(|source| source.path))
        .ok_or("未找到中文字体，请将 TRELLIA_UI_FONT 设为中文字体文件路径")?;
    let cfg = trellia::RunConfig {
        title: "Trellia · 通用控件".into(),
        initial_window_px: (760, 620),
        font_path: Some(font_path),
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(cfg.logical_size))
        .add_plugin(ScenePlugin::new(Controls {
            settings: Settings::default(),
            reset: ConfirmDialog::new("reset"),
        }));
    trellia::run_egui(app, cfg)?;
    Ok(())
}

struct Controls {
    settings: Settings,
    reset: ConfirmDialog,
}

struct Settings {
    dark: bool,
    tint: f32,
    zoom: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            tint: 0.,
            zoom: 100,
        }
    }
}

impl Settings {
    fn theme(&self) -> Theme {
        let (mut t, violet) = if self.dark {
            (Theme::dark(), Color32::from_rgb(208, 178, 255))
        } else {
            (Theme::light(), Color32::from_rgb(99, 65, 172))
        };
        t.accent = t.accent.lerp_to_gamma(violet, self.tint);
        t.scaled(self.zoom as f32 / 100.)
    }

    fn preferences(&mut self, ui: &mut Ui, t: Theme) {
        ui.horizontal_wrapped(|ui| {
            toggle(ui, &mut self.dark, "深色模式");
            if ui.available_size_before_wrap().x < ui.spacing().interact_size.y * 4. {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for fill in [t.accent, t.text, t.muted, t.border, t.control] {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(ui.spacing().interact_size.y * 0.55),
                        Sense::hover(),
                    );
                    ui.painter()
                        .circle_filled(rect.center(), rect.width() / 2., fill);
                }
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("强调色");
            if ui.available_size_before_wrap().x < ui.spacing().interact_size.y * 2. {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let c = t.accent;
                ui.monospace(
                    RichText::new(format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())).color(c),
                );
            });
        });
        slider(ui, &mut self.tint, 0.0..=1.0);
        ui.horizontal(|ui| {
            ui.weak("薄荷");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak("紫藤");
            });
        });
    }
}

impl Controls {
    fn toolbar(&mut self, ui: &mut Ui) {
        let zoom = &mut self.settings.zoom;
        let compact = ui.available_width() < ui.spacing().interact_size.y * 4.;
        if compact {
            ui.weak(format!("界面缩放 · {zoom}%"));
        } else {
            ui.weak("界面缩放");
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(*zoom > 75, |ui| secondary(ui, "−"))
                .inner
                .clicked()
            {
                *zoom -= 25;
            }
            if !compact {
                ui.label(format!("{zoom}%"));
            }
            if ui
                .add_enabled_ui(*zoom < 150, |ui| secondary(ui, "+"))
                .inner
                .clicked()
            {
                *zoom += 25;
            }
            if ui.available_size_before_wrap().x < ui.spacing().interact_size.y * 2.5 {
                ui.end_row();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let reset = primary(ui, "恢复默认");
                if reset.clicked() {
                    self.reset.open(&reset);
                }
            });
        });
    }
}

impl Scene for Controls {
    fn name(&self) -> &'static str {
        "Controls"
    }

    fn ui(&mut self, _world: &mut World, ctx: &Context) {
        let t = self.settings.theme();
        let scale = self.settings.zoom as f32 / 100.;
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0., t.background);
        let pad = (30. * scale).min(screen.width() * 0.06);
        let width = (500. * scale).min(screen.width() - 2. * pad - 28.).max(1.);
        egui::Area::new(Id::new("preferences"))
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .sense(Sense::hover())
            .show(ctx, |ui| {
                t.apply(ui);
                Frame::window(ui.style())
                    .corner_radius(22. * scale)
                    .inner_margin(pad)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.set_max_height(screen.height());
                        egui::ScrollArea::vertical()
                            .max_height((screen.height() - 2. * pad - 28.).max(1.))
                            .min_scrolled_height(1.)
                            .show(ui, |ui| {
                                ui.add_space(5.);
                                ui.horizontal_wrapped(|ui| {
                                    ui.heading("界面偏好");
                                    if ui.available_size_before_wrap().x < 80. * scale {
                                        return;
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new("TRELLIA  UI")
                                                .small()
                                                .strong()
                                                .color(t.accent),
                                        );
                                    });
                                });
                                ui.add_space(6. * scale);
                                self.settings.preferences(ui, t);
                                ui.separator();
                                self.toolbar(ui);
                                ui.add_space(5.);
                            });
                    });
            });
        if self.reset.show(
            ctx,
            &t,
            "恢复默认设置？",
            "将切回深色模式、薄荷色和 100% 缩放。",
            "取消",
            "恢复",
        ) == Some(true)
        {
            self.settings = Settings::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_fits_initial_window_and_narrow_viewports_scroll_to_focused_controls() {
        let mut app = App::new();
        for (w, h, zoom) in [
            (760., 620., 100),
            (420., 568., 125),
            (320., 440., 125),
            (240., 340., 150),
        ] {
            let ctx = Context::default();
            let mut controls = Controls {
                settings: Settings {
                    zoom,
                    ..Default::default()
                },
                reset: ConfirmDialog::new("test"),
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut frame = |controls: &mut Controls, events| {
                ctx.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| controls.ui(app.world_mut(), ui.ctx()),
                )
                .textures_delta
                .clear();
            };
            for _ in 0..3 {
                frame(&mut controls, vec![]);
            }
            let rect = ctx.memory(|m| m.area_rect(Id::new("preferences")).unwrap());
            assert!(screen.contains_rect(rect), "{rect:?} in {screen:?}");
            if w >= 420. {
                assert_eq!(ctx.interactive_rects_last_pass().len(), 5);
            }
            let tap = |key| {
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        pressed,
                        physical_key: None,
                        modifiers: egui::Modifiers::NONE,
                        repeat: false,
                    })
                    .into()
            };
            for _ in 0..if zoom == 150 { 4 } else { 5 } {
                frame(&mut controls, tap(egui::Key::Tab));
                for _ in 0..24 {
                    frame(&mut controls, vec![]);
                }
                let focused = ctx.memory(|m| m.focused()).unwrap();
                let control = ctx.read_response(focused).unwrap();
                assert!(
                    screen.contains_rect(control.rect),
                    "{:?} in {screen:?}",
                    control.rect
                );
                assert!(
                    control.interact_rect.height() >= 0.9 * control.rect.height(),
                    "{:?}",
                    control.interact_rect
                );
            }
            frame(&mut controls, tap(egui::Key::Enter));
            assert!(controls.reset.is_open());
        }
    }
}
