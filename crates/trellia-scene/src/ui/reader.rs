//! 场景持有的一段正文与显示进度。仅消费当前 UI 的输入和展示时钟。
use super::{ParagraphStyle, focus, prepare_click, text};
use egui::{Event, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use std::{sync::Arc, time::Duration};

/// 正文展开方式，切换速度时保留当前进度。对应 UC-25、UC-83。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextSpeed {
    /// 当前页立即全显。
    #[default]
    Instant,
    /// 每秒展开的扩展字素数。0 等同立即全显。
    PerSecond(u32),
}

/// 宿主可从工具栏传入的单次动作。对应 UC-40、UC-41、UC-83。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextAction {
    /// 补全、下一页或确认读完，三者只做一次。
    Advance,
    /// 回看上一页，整页显示。位于第一页时无效。
    Previous,
    /// 按当前速度从头显示。
    Restart,
}

/// 当前遍的排版结果和阅读事件。对应 UC-25、UC-40、UC-41、UC-83。
#[must_use]
pub struct TextResponse {
    /// 正文点击区域。可以通过该响应主动请求键盘焦点。
    pub response: Response,
    /// 当前页码，从 1 开始。
    pub page: usize,
    /// 总页数，包括空行。空串占一页。
    pub pages: usize,
    /// 已显示的最后一个完整单元的 UTF-8 字节终点，未展开时为页首。
    pub shown_end: usize,
    /// 本页是否已完整显示。
    pub complete: bool,
    /// 末页全显后再次确认，仅在处理该动作的一遍为真。不会自动重启。
    pub finished: bool,
}

#[derive(PartialEq)]
struct Geometry {
    size: Vec2,
    ppp: f32,
    font: egui::FontId,
    spacing: f32,
}

/// 一段可点击、可聚焦的分页正文。每段文字持有一个实例，换段时重新创建。
/// 应用控制翻页按钮、字体安装和读完后的操作。对应 UC-25、UC-40、UC-41、UC-83。
pub struct TextReader {
    source: Arc<str>,
    geometry: Option<Geometry>,
    layout: text::Layout,
    page: usize,
    shown: u32,
    // 保留上一次实际阅读位置。反复缩放不能把重排后多露出的字误当作新的进度。
    anchor: usize,
    after_turn: bool,
    frame: Option<u64>,
    speed: TextSpeed,
    last_time: Option<Duration>,
    fraction: u64,
}

impl TextReader {
    /// 从原文开头开始，首次调用 [`Self::show`] 时排版。对应 UC-25、UC-83。
    #[must_use]
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        Self {
            source: text.into(),
            geometry: None,
            layout: text::Layout::default(),
            page: 0,
            shown: 0,
            anchor: 0,
            after_turn: false,
            frame: None,
            speed: TextSpeed::Instant,
            last_time: None,
            fraction: 0,
        }
    }

    fn total(&self) -> u32 {
        self.layout.pages[self.page].graphemes
    }

    fn remember(&mut self) {
        self.anchor = self.layout.shown_end(self.page, self.shown);
        self.after_turn = self.page > 0 && self.shown == 0;
    }

    fn reflow(&mut self, ui: &Ui, size: Vec2, style: &ParagraphStyle) {
        let geometry = Geometry {
            size,
            ppp: ui.ctx().pixels_per_point(),
            font: style.font(),
            spacing: style.spacing,
        };
        if self.geometry.as_ref() == Some(&geometry) {
            return;
        }
        self.layout = text::measure(ui.ctx(), style, &self.source, size.x, size.y);
        (self.page, self.shown) = self.layout.locate_position(self.anchor, self.after_turn);
        self.geometry = Some(geometry);
    }

    fn act(&mut self, action: TextAction) -> bool {
        match action {
            TextAction::Restart => {
                self.page = 0;
                self.shown = 0;
            }
            TextAction::Previous if self.page == 0 => return false,
            TextAction::Previous => {
                self.page -= 1;
                self.shown = self.total();
            }
            TextAction::Advance if self.shown < self.total() => self.shown = self.total(),
            TextAction::Advance if self.page + 1 < self.layout.pages.len() => {
                self.page += 1;
                self.shown = 0;
            }
            TextAction::Advance => return true,
        }
        false
    }

    fn update(
        &mut self,
        ui: &Ui,
        speed: TextSpeed,
        action: Option<TextAction>,
        active: bool,
    ) -> bool {
        let now = ui.input(|i| Duration::try_from_secs_f64(i.time).ok());
        let elapsed = now
            .zip(self.last_time)
            .map_or(Duration::ZERO, |(now, last)| now.saturating_sub(last));
        self.last_time = now.filter(|_| active);
        let changed = self.speed != speed;
        self.speed = speed;
        let reset = changed || action.is_some() || self.frame.is_none();
        let finished = action.is_some_and(|a| self.act(a));
        if reset {
            self.fraction = 0;
        }
        if let TextSpeed::PerSecond(rate @ 1..) = speed {
            if active && !reset && self.shown < self.total() {
                let units = elapsed.as_nanos() * u128::from(rate) + u128::from(self.fraction);
                self.fraction = (units % 1_000_000_000) as u64;
                let added =
                    (units / 1_000_000_000).min(u128::from(self.total() - self.shown)) as u32;
                if added > 0 {
                    self.shown += added;
                    self.remember();
                }
            }
        } else {
            self.shown = self.total();
        }
        if reset {
            self.remember();
        }
        finished
    }

    /// 分配 `size` 逻辑点，在该矩形内自动换行分页并绘制。字号和行距应为正有限值。
    /// 聚焦后 Enter 或空格与点击正文等效。外部动作优先，同一外帧最多生效一次。
    /// 先处理动作，再计时。失焦或禁用时暂停。对应 UC-25、UC-40、UC-41、UC-83、UC-87。
    pub fn show(
        &mut self,
        ui: &mut Ui,
        size: Vec2,
        style: &ParagraphStyle,
        speed: TextSpeed,
        action: Option<TextAction>,
    ) -> TextResponse {
        let size = size.max(Vec2::splat(1.));
        self.reflow(ui, size, style);
        prepare_click(ui);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let frame = ui.ctx().cumulative_frame_nr();
        let active = ui.is_enabled()
            && ui.input(|i| i.focused && !i.events.contains(&Event::WindowFocused(false)));
        let mut finished = false;
        if self.frame != Some(frame) {
            let action = if active {
                action.or_else(|| response.clicked().then_some(TextAction::Advance))
            } else {
                None
            };
            finished = self.update(ui, speed, action, active);
            self.frame = Some(frame);
        } else if matches!(self.speed, TextSpeed::Instant | TextSpeed::PerSecond(0)) {
            self.shown = self.total();
        }
        let complete = self.shown == self.total();
        if complete {
            // 静止等待可以持续任意时长。重排后若本页多出文字，从新帧开始计时。
            self.last_time = None;
            self.fraction = 0;
        }
        if let TextSpeed::PerSecond(rate @ 1..) = self.speed
            && !complete
            && active
        {
            let nanos = (1_000_000_000 - self.fraction).div_ceil(rate.into());
            ui.ctx().request_repaint_after(Duration::from_nanos(nanos));
        }
        focus(ui, &response);
        let painter = ui.painter_at(rect);
        let measure = text::EguiMeasure::new(ui.ctx(), style);
        let mut at = rect.min;
        for (idx, glyphs, whole) in self.layout.visible_lines(self.page, self.shown) {
            let line = &self.layout.lines[idx];
            if glyphs != 0 && !line.range.is_empty() {
                let full = measure.galley(&self.source[line.range.clone()]);
                // egui 回退字面的墨迹可以从负坐标开始。用整行字墨在行距内
                // 校正行盒位置，保持逐字期间基线稳定，不放宽面板裁剪或覆盖焦点环。
                let ink = full.mesh_bounds;
                let mut origin = at;
                if ink.is_finite() {
                    let leading = (line.pitch - full.size().y) * 0.5;
                    origin.y += leading.max(-ink.top()).min(line.pitch - ink.bottom());
                    origin.x += 0.0_f32.min(rect.width() - ink.right()).max(-ink.left());
                }
                painter.galley(
                    origin,
                    if whole {
                        full
                    } else {
                        text::truncated(&full, glyphs)
                    },
                    style.color,
                );
            }
            at.y += line.pitch;
        }
        let shown_end = self.layout.shown_end(self.page, self.shown);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                &self.source[self.layout.pages[self.page].source.start..shown_end],
            )
        });
        TextResponse {
            response,
            page: self.page + 1,
            pages: self.layout.pages.len(),
            shown_end,
            complete,
            finished,
        }
    }
}
