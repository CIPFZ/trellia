//! 无需章节运行时的阅读指南。对应 UC-25、UC-40、UC-41、UC-60、UC-83。
#![forbid(unsafe_code)]

use hello_window::dialogue::FontSource;
use trellia::{
    egui::{self, Align2, Context, FontId, Id, Sense, Ui, UiBuilder, pos2, vec2},
    egui_backend::RepaintPolicy,
    prelude::*,
    ui::{ParagraphStyle, TextAction, TextReader, TextSpeed, Theme, primary, secondary},
};

const GUIDE: &str = concat!(
    "第一次打开这个面板，可以先试试按空格。正在展开的文字会立刻显示完整。再按一次，就能翻到下一页。用鼠标点正文也有同样的效果。\n\n",
    "想慢慢读？点“速度”，在每秒 18 字、每秒 36 字和整页显示之间切换。只想查阅某一段时，点“上一页”就能回看，已经读过的那一页会直接显示。\n\n",
    "试着把窗口拉窄，再点“字号”把文字放大到 125% 或 150%。看看右上角的页码，页数随版面改变，刚读到的字仍在当前页。再点一次，字号就回到 100%。\n\n",
    "读到中英文混排的句子时，可以留意数字和标点的位置。例如，“将行距设为 1.5 倍，保留 20% 的空白。”如果一整行都放不下一个很长的单词，面板会把它分成几行。\n\n",
    "只用键盘也能完成这些操作。按 Tab 移到下一个按钮，按 Shift + Tab 返回，按回车执行。焦点在正文或翻页按钮上时，空格和回车的作用相同。\n\n",
    "读完最后一页，点“从头读”可以再次练习。关掉这个窗口，阅读位置、速度和字号都会恢复默认值。",
);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let font = std::env::var_os("TRELLIA_UI_FONT")
        .map(std::path::PathBuf::from)
        .or_else(|| FontSource::system().map(|source| source.path))
        .ok_or("未找到中文字体，请将 TRELLIA_UI_FONT 设为中文字体文件路径")?;
    let cfg = trellia::RunConfig {
        title: "Trellia · 中文阅读".into(),
        initial_window_px: (820, 640),
        font_path: Some(font),
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(cfg.logical_size))
        .insert_resource(RepaintPolicy::WhenFrozen)
        .add_plugin(ScenePlugin::new(Guide::default()));
    trellia::run_egui(app, cfg)?;
    Ok(())
}

struct Guide {
    reader: TextReader,
    zoom: u32,
    speed: TextSpeed,
    page: usize,
    pages: usize,
    complete: bool,
    restart: bool,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            reader: TextReader::new(GUIDE),
            zoom: 100,
            speed: TextSpeed::PerSecond(18),
            page: 1,
            pages: 0,
            complete: false,
            restart: false,
        }
    }
}

impl Guide {
    fn show(&mut self, ctx: &Context) {
        let theme = Theme::light();
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0., theme.background);
        let compact = screen.width() < 500. || screen.height() < 420.;
        let margin = if compact { 8. } else { 32. };
        let size = screen.shrink(margin).size().min(vec2(740., 660.));
        let card = egui::Rect::from_center_size(screen.center(), size);
        egui::Area::new(Id::new("reading-guide"))
            .fixed_pos(card.min)
            .sense(Sense::hover())
            .default_size(size)
            .show(ctx, |ui| {
                theme.scaled(if compact { 0.85 } else { 1. }).apply(ui);
                ui.set_min_size(size);
                ui.painter()
                    .rect_filled(card, if compact { 14. } else { 24. }, theme.surface);
                let pad = if compact { 12. } else { 34. };
                let content = card.shrink(pad);
                let title = content.top() + if compact { 14. } else { 18. };
                let line = title + if compact { 22. } else { 34. };
                let tools = content.bottom() - if compact { 80. } else { 40. };
                let body_top = line + if compact { 14. } else { 25. };
                let body = egui::Rect::from_min_max(
                    pos2(content.left(), body_top),
                    pos2(content.right(), tools - if compact { 12. } else { 27. }),
                );
                let action = self.toolbar(ui, content, tools, compact);
                let mut panel = ui.new_child(UiBuilder::new().max_rect(body));
                let style = ParagraphStyle {
                    family: egui::FontFamily::Proportional,
                    size: 20. * self.zoom as f32 / 100.,
                    spacing: 1.5,
                    color: theme.text,
                };
                let r = self
                    .reader
                    .show(&mut panel, body.size(), &style, self.speed, action);
                if r.response.clicked() {
                    r.response.request_focus();
                }
                if (self.page, self.pages, self.complete) != (r.page, r.pages, r.complete)
                    || r.finished
                {
                    ui.ctx().request_repaint();
                }
                self.page = r.page;
                self.pages = r.pages;
                self.complete = r.complete;
                if ctx.current_pass_index() == 0 {
                    self.restart = r.finished;
                }
                let painter = ui.painter();
                painter.text(
                    pos2(content.left(), title),
                    Align2::LEFT_CENTER,
                    "阅读指南",
                    FontId::proportional(if compact { 19. } else { 27. }),
                    theme.accent,
                );
                painter.text(
                    pos2(content.right(), title),
                    Align2::RIGHT_CENTER,
                    format!("{} / {}", r.page, r.pages),
                    FontId::proportional(16.),
                    theme.muted,
                );
                let rail = egui::Rect::from_min_size(
                    pos2(content.left(), line),
                    vec2(content.width(), 4.),
                );
                painter.rect_filled(rail, 2., theme.control);
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        rail.min,
                        vec2(rail.width() * r.page as f32 / r.pages as f32, 4.),
                    ),
                    2.,
                    theme.accent,
                );
            });
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        rect: egui::Rect,
        y: f32,
        compact: bool,
    ) -> Option<TextAction> {
        let first = ui.ctx().current_pass_index() == 0;
        let mut action = self.restart.then_some(TextAction::Restart);
        let mut row = |top: f32| {
            let width = if compact {
                (rect.width() - 8.) / 2.
            } else {
                (rect.width() / 4. - 10.).min(116.)
            };
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(
                        pos2(rect.left(), top),
                        vec2(rect.width(), ui.spacing().interact_size.y),
                    ))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row.spacing_mut().interact_size.x = width;
            row.spacing_mut().button_padding.x = 4.;
            row.spacing_mut().item_spacing.x = 8.;
            row
        };
        let mut bar = row(y);
        let label = match self.speed {
            TextSpeed::PerSecond(rate) => format!("速度 {rate} 字/秒"),
            TextSpeed::Instant => "速度 全显".into(),
        };
        if secondary(&mut bar, &label).clicked() && first {
            self.speed = match self.speed {
                TextSpeed::PerSecond(18) => TextSpeed::PerSecond(36),
                TextSpeed::PerSecond(_) => TextSpeed::Instant,
                TextSpeed::Instant => TextSpeed::PerSecond(18),
            };
            bar.ctx().request_repaint();
        }
        if secondary(&mut bar, &format!("字号 {}%", self.zoom)).clicked() && first {
            self.zoom = if self.zoom >= 150 {
                100
            } else {
                self.zoom + 25
            };
            bar.ctx().request_repaint();
        }
        if compact {
            bar = row(y + 44.);
        } else {
            bar.add_space(
                (bar.available_size_before_wrap().x - 2. * bar.spacing().interact_size.x - 8.)
                    .max(0.),
            );
        }
        if bar
            .add_enabled_ui(self.page > 1, |ui| secondary(ui, "上一页"))
            .inner
            .clicked()
        {
            action = Some(TextAction::Previous);
        }
        let label = if !self.complete {
            "补全本页"
        } else if self.page == self.pages {
            "从头读"
        } else {
            "下一页"
        };
        let next = primary(&mut bar, label);
        if self.pages == 0 {
            next.request_focus();
        }
        if next.clicked() {
            action = Some(if self.complete && self.page == self.pages {
                TextAction::Restart
            } else {
                TextAction::Advance
            });
        }
        action
    }
}

impl Scene for Guide {
    fn name(&self) -> &'static str {
        "ReadingGuide"
    }
    fn freezes_simulation(&self) -> bool {
        true
    }
    fn ui(&mut self, _world: &mut World, ctx: &Context) {
        self.show(ctx);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_keeps_text_and_tools_in_view_and_advances_once() {
        for (w, h, zoom) in [
            (820., 640., 100),
            (420., 480., 125),
            (320., 360., 150),
            (240., 320., 150),
        ] {
            let ctx = Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut guide = Guide {
                zoom,
                ..Guide::default()
            };
            let frame = |guide: &mut Guide, events| {
                ctx.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        guide.show(ui.ctx());
                        ui.ctx().request_discard("repeat");
                    },
                )
                .textures_delta
                .clear();
            };
            for _ in 0..3 {
                frame(&mut guide, vec![]);
            }
            let rects = ctx.interactive_rects_last_pass();
            assert!(rects.len() >= 4, "{rects:?}");
            assert!(
                rects.iter().all(|r| screen.contains_rect(*r)),
                "{screen:?} {rects:?}"
            );
            assert!(guide.pages > 1);
            let enter = || {
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                        physical_key: None,
                    })
                    .to_vec()
            };
            frame(&mut guide, enter());
            assert!(guide.complete);
            assert_eq!(guide.page, 1);
            frame(&mut guide, enter());
            assert_eq!(guide.page, 2);
        }
    }
}

#[cfg(test)]
#[test]
fn fallback_ink_fits_first_and_last_line_at_each_zoom() {
    let Some(source) = FontSource::system() else {
        return;
    };
    let ctx = Context::default();
    let font = std::fs::read(source.path).unwrap();
    ctx.set_fonts(trellia::egui_backend::font_definitions(font));
    let mut failures = Vec::new();
    for zoom in [20., 25., 30.] {
        for spacing in [1., 1.5] {
            let mut reader = TextReader::new("试着把窗口拉窄\n以 150% 显示\n阅读指南");
            let style = ParagraphStyle {
                family: egui::FontFamily::Proportional,
                size: zoom,
                spacing,
                color: egui::Color32::WHITE,
            };
            let mut body = egui::Rect::NOTHING;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let l = trellia::ui::text::measure(
                    ui.ctx(),
                    &style,
                    "试着把窗口拉窄\n以 150% 显示\n阅读指南",
                    360.,
                    f32::INFINITY,
                );
                let h = l.lines.iter().map(|l| l.pitch).sum();
                let r = reader.show(ui, vec2(360., h), &style, TextSpeed::Instant, None);
                assert_eq!(r.pages, 1);
                r.response.request_focus();
                body = r.response.rect;
            });
            let mut count = 0;
            for shape in &output.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    count += 1;
                    let ink = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    if !body.intersect(shape.clip_rect).contains_rect(ink) {
                        failures.push((zoom, spacing, body, ink));
                    }
                }
            }
            assert_eq!(count, 3);
            output.textures_delta.clear();
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
