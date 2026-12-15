//! 时间轴使用整数演出时刻。仅在可见区换算为界面点。
use super::character::Document;
use super::*;
use character_player::format::{ClipEntry, TrackEntry};
use egui::{Align2, FontId, Sense, Stroke, vec2};
use trellia_animation::{Control, Event as CueEvent, Op};

pub(super) struct Timeline {
    start: u64,
    scale: f64,
    snap: bool,
    last: Option<f64>,
    rem: f64,
    seq: u64,
    tracks: Vec<Row>,
    clip: Option<u32>,
    row: usize,
    requested: Option<u64>,
    pending: Vec<Op>,
    slow: bool,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            start: 0,
            scale: 0.115,
            snap: true,
            last: None,
            rem: 0.,
            seq: 0,
            tracks: vec![],
            clip: None,
            row: 0,
            requested: None,
            pending: vec![],
            slow: false,
        }
    }
}
impl Timeline {
    fn delta(&mut self, now: f64) -> u64 {
        let Some(prev) = self.last.replace(now) else {
            return 0;
        };
        let units = (now - prev).max(0.) * if self.slow { 1800. } else { 7200. } + self.rem;
        let dt = (units + 1e-8).floor();
        self.rem = units - dt;
        dt as u64
    }
    fn time(&self, dx: f32, end: u64) -> u64 {
        let step = if self.snap { 120 } else { 1 };
        let units = (f64::from(dx) / self.scale).floor() as i128 + i128::from(self.start);
        (((units + step / 2).max(0) / step * step).min(i128::from(end))) as u64
    }
    fn x(&self, t: u64) -> f32 {
        ((i128::from(t) - i128::from(self.start)) as f64 * self.scale) as f32
    }
    fn zoom(&mut self, dx: f32, factor: f64) {
        let at = f64::from(dx) / self.scale;
        self.scale = (self.scale * factor).clamp(0.0000001, 12.);
        self.start = (i128::from(self.start) + (at - f64::from(dx) / self.scale).round() as i128)
            .clamp(0, i128::from(u64::MAX)) as u64;
    }
}
impl Document {
    fn time(&self) -> u64 {
        self.preview
            .status()
            .map_or(u64::from(self.preview.position()), |s| s.time)
    }
    fn trigger(&self) -> Option<u32> {
        self.preview
            .index()
            .interaction
            .as_ref()?
            .responses
            .first()
            .map(|r| r.trigger)
    }
    pub(super) fn clicked(&mut self) {
        if let Some(id) = self.trigger() {
            self.control(Control::Trigger(id));
        }
    }
    fn control(&mut self, control: Control) {
        if self.preview.playing()
            && let Some(s) = self.preview.status()
        {
            self.timeline.seq += 1;
            self.timeline.pending.push(Op {
                instance: 1,
                seq: self.timeline.seq,
                at: s.time,
                expect: Some(s.generation),
                control,
            });
        }
    }
    pub(super) fn tick(&mut self, ctx: &Context) {
        if ctx.current_pass_index() != 0 {
            return;
        }
        let (now, hidden) = ctx.input(|i| {
            (
                i.time,
                i.viewport().minimized == Some(true) || i.viewport().occluded == Some(true),
            )
        });
        if hidden {
            self.timeline.last = None;
            self.timeline.pending.clear();
            self.cancel();
            return;
        }
        if self.timeline.requested.is_some() {
            match self.preview.pump() {
                Ok(true) => self.timeline.requested = None,
                Ok(false) => ctx.request_repaint(),
                Err(e) => {
                    self.timeline.requested = None;
                    self.fault = Some(e.to_string());
                }
            }
        }
        if self.preview.playing() {
            let dt = self.timeline.delta(now);
            if (dt > 0 || !self.timeline.pending.is_empty() || self.preview.status().is_none())
                && let Err(e) = self.preview.advance(dt, &self.timeline.pending)
            {
                self.fault = Some(e.to_string());
            }
            if self.preview.playing() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        } else {
            self.timeline.last = None;
        }
        self.timeline.pending.clear();
    }
    pub(super) fn toggle(&mut self) {
        self.timeline.last = None;
        if self.preview.playing() {
            self.preview.pause();
        } else {
            self.preview.play();
        }
    }
    fn locate(&mut self, t: u64) {
        self.timeline.last = None;
        self.timeline.pending.clear();
        self.timeline.rem = 0.;
        let result = if self.preview.status().is_some() {
            self.timeline.requested = Some(t);
            self.preview.request(t)
        } else {
            self.preview
                .sample(self.current(), t as u32, self.preview.mirrored())
        };
        self.fault = result.err().map(|e| e.to_string());
    }
    fn current(&self) -> usize {
        self.preview
            .index()
            .clips
            .iter()
            .position(|c| c.id == self.preview.clip().id)
            .unwrap_or_default()
    }
    fn max_time(&self) -> u64 {
        if self.preview.status().is_some() {
            self.preview.end()
        } else {
            self.preview.clip().duration.into()
        }
    }
    pub(super) fn step(&mut self, right: bool) {
        let t = self.time();
        self.locate(if right {
            t.saturating_add(120).min(self.max_time())
        } else {
            t.saturating_sub(120)
        });
    }
    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        let live = self.preview.status().is_some();
        let first = ui.ctx().current_pass_index() == 0;
        let mut target = None;
        ui.horizontal_wrapped(|ui| {
            if !live {
                let old = self.current();
                let mut idx = old;
                egui::ComboBox::from_id_salt("clip")
                    .selected_text(&self.preview.clip().name)
                    .show_ui(ui, |ui| {
                        for (k, c) in self.preview.index().clips.iter().enumerate() {
                            ui.selectable_value(&mut idx, k, &c.name);
                        }
                    });
                if idx != old && first {
                    self.timeline = Timeline::default();
                    self.fault = self
                        .preview
                        .sample(idx, 0, self.preview.mirrored())
                        .err()
                        .map(|e| e.to_string());
                }
            } else if ui.button("片段检查").clicked() && first {
                self.preview.leave();
                self.timeline = Timeline::default();
            }
            if ui
                .add_enabled(
                    !self.preview.reviewing(),
                    egui::Button::new(if self.preview.playing() {
                        "暂停"
                    } else {
                        "播放"
                    }),
                )
                .clicked()
                && first
            {
                self.toggle();
            }
            if ui.button("归零").clicked() && first {
                target = Some(0);
            }
            if ui.button("上一格").clicked() && first {
                self.step(false);
            }
            if ui.button("下一格").clicked() && first {
                self.step(true);
            }
            let interactive = self.trigger().is_some();
            if ui
                .add_enabled(
                    interactive,
                    egui::Button::new(if live { "重新试演" } else { "交互试演" }),
                )
                .on_disabled_hover_text("该角色没有点击预设")
                .clicked()
                && first
            {
                self.timeline = Timeline::default();
                self.fault = self.preview.begin().err().map(|e| e.to_string());
            }
            if interactive
                && ui
                    .button("零时点击")
                    .on_hover_text("从时间零开始一次新的点击试演")
                    .clicked()
                && first
            {
                self.timeline = Timeline::default();
                self.fault = self.preview.begin().err().map(|e| e.to_string());
                self.clicked();
            }
            if self.preview.reviewing() {
                if ui.button("返回现场").clicked() && first {
                    self.preview.return_live();
                    self.timeline.requested = None;
                }
            } else if live
                && ui
                    .add_enabled(self.preview.playing(), egui::Button::new("取消回应"))
                    .clicked()
                && first
            {
                self.control(Control::Cancel);
            }
            ui.checkbox(&mut self.timeline.snap, "吸附");
            ui.checkbox(&mut self.timeline.slow, "¼ 速");
            for (label, factor) in [("−", 0.7), ("+", 1. / 0.7)] {
                if ui.button(label).clicked() && first {
                    let x = self.timeline.x(self.time());
                    self.timeline.zoom(x, factor);
                }
            }
            ui.colored_label(
                MINT,
                format!("第 {:.2} 格   {} u", self.time() as f64 / 120., self.time()),
            );
        });
        if let Some(s) = self.preview.status() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    AMBER,
                    if self.preview.reviewing() {
                        "静默回看"
                    } else {
                        "现场试演"
                    },
                );
                if let Some(t) = self.timeline.requested {
                    ui.label(format!("定位中 {t}"));
                }
                ui.label(format!(
                    "待机 {}   回应 {}   记录至 {}",
                    s.idle_position,
                    s.position,
                    self.preview.end()
                ));
                egui::ScrollArea::horizontal()
                    .id_salt("history")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let history = self.preview.history();
                            let n = history.partition_point(|e| e.time <= s.time);
                            for e in history.iter().skip(n.saturating_sub(20)).take(40) {
                                let name = match e.event {
                                    CueEvent::Marker(id) => self
                                        .preview
                                        .index()
                                        .cues
                                        .iter()
                                        .find(|c| c.id == id)
                                        .map_or("标记", |c| &c.name),
                                    CueEvent::Complete => "完成",
                                };
                                let label = format!(
                                    "{} {name} · {}",
                                    if e.time <= s.time {
                                        "已发生"
                                    } else {
                                        "待到达"
                                    },
                                    e.time
                                );
                                if ui.link(label).clicked() && first {
                                    target = Some(e.time);
                                }
                            }
                        });
                    });
            });
        } else {
            if self.timeline.clip != Some(self.preview.clip().id) {
                self.timeline.tracks = rows(self.preview.clip());
                self.timeline.clip = Some(self.preview.clip().id);
            }
            let tracks = &self.timeline.tracks;
            let row = self.timeline.row.min(tracks.len().saturating_sub(1));
            ui.horizontal(|ui| {
                if let Some(track) = tracks.get(row) {
                    let t = self.time();
                    let k = track.times.partition_point(|&v| v < t);
                    if ui.add_enabled(k > 0, egui::Button::new("前一键")).clicked() && first {
                        target = Some(track.times[k - 1]);
                    }
                    let k = track.times.partition_point(|&v| v <= t);
                    if ui
                        .add_enabled(k < track.times.len(), egui::Button::new("后一键"))
                        .clicked()
                        && first
                    {
                        target = Some(track.times[k]);
                    }
                    ui.colored_label(MUTED, &track.title);
                }
            });
        }
        let end = self.max_time();
        let now = self.time();
        let width = (ui.available_width() - 148.).max(1.);
        let span = (f64::from(width) / self.timeline.scale) as u64;
        if self.preview.playing()
            && (now < self.timeline.start || now > self.timeline.start.saturating_add(span))
        {
            self.timeline.start = now.saturating_sub(span / 4);
        }
        self.timeline.start = self.timeline.start.min(end);
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::click_and_drag());
        let x0 = r.left() + 144.;
        let area = Rect::from_min_max(egui::pos2(x0, r.top()), r.max);
        #[cfg(test)]
        {
            self.ruler = area;
        }
        if first
            && let Some(pos) = response
                .hover_pos()
                .or_else(|| response.interact_pointer_pos())
        {
            let dx = pos.x - x0;
            if response.clicked() || response.dragged() {
                target = Some(self.timeline.time(dx, end));
            }
            if response.hovered() {
                let delta = ui.input(|i| i.smooth_scroll_delta);
                if delta.y != 0. {
                    self.timeline.zoom(dx, (f64::from(delta.y) * 0.01).exp());
                }
                if delta.x != 0. {
                    self.timeline.start = self.timeline.time(-delta.x, end);
                }
            }
        }
        ui.painter().text(
            r.left_center(),
            Align2::LEFT_CENTER,
            "时间轴  ·  60 格/秒",
            FontId::proportional(13.),
            MUTED,
        );
        let p = ui.painter_at(area);
        let dt = (56. / (120. * self.timeline.scale)).ceil().max(1.) as u64 * 120;
        let mut t = self.timeline.start / dt * dt;
        while t <= end && self.timeline.x(t) <= width {
            let x = x0 + self.timeline.x(t);
            p.text(
                egui::pos2(x, r.center().y),
                Align2::LEFT_CENTER,
                format!("{}", t / 120),
                FontId::monospace(12.),
                MUTED,
            );
            let Some(next) = t.checked_add(dt) else { break };
            t = next;
        }
        let cursor = x0 + self.timeline.x(now);
        p.line_segment(
            [egui::pos2(cursor, r.top()), egui::pos2(cursor, r.bottom())],
            Stroke::new(2., AMBER),
        );
        if !live {
            let timeline = &mut self.timeline;
            let clip = self.preview.clip();
            egui::ScrollArea::vertical()
                .id_salt("keyrows")
                .auto_shrink([false, false])
                .show_rows(ui, 22., timeline.tracks.len(), |ui, range| {
                    for k in range {
                        let tr = &timeline.tracks[k];
                        let (r, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 22.),
                            Sense::click_and_drag(),
                        );
                        let p = ui.painter_at(r);
                        if timeline.row == k {
                            p.rect_filled(r, 3., Color32::from_rgb(40, 69, 68));
                        }
                        p.text(
                            r.left_center(),
                            Align2::LEFT_CENTER,
                            &tr.title,
                            FontId::proportional(13.),
                            Color32::WHITE,
                        );
                        let line = Rect::from_min_max(egui::pos2(x0, r.top()), r.max);
                        let p = p.with_clip_rect(line.intersect(p.clip_rect()));
                        let points = tr.visible(timeline, width);
                        for &(time, count) in &points {
                            let x = x0 + timeline.x(time);
                            let c = egui::pos2(x, r.center().y);
                            p.circle_filled(
                                c,
                                4.,
                                if k == clip.tracks.len() { AMBER } else { MINT },
                            );
                            if count > 1 {
                                p.text(
                                    c + vec2(5., 0.),
                                    Align2::LEFT_CENTER,
                                    count.to_string(),
                                    FontId::monospace(11.),
                                    MINT,
                                );
                            }
                        }
                        p.line_segment(
                            [egui::pos2(cursor, r.top()), egui::pos2(cursor, r.bottom())],
                            Stroke::new(1., AMBER),
                        );
                        if first
                            && (resp.clicked() || resp.dragged())
                            && let Some(pos) = resp.interact_pointer_pos()
                        {
                            timeline.row = k;
                            if pos.x >= x0 {
                                let x = pos.x - x0;
                                if let Some(&(t, n)) =
                                    points.iter().find(|(t, _)| (timeline.x(*t) - x).abs() < 6.)
                                {
                                    if n > 1 {
                                        timeline.scale = (timeline.scale * 4.).min(12.);
                                        timeline.start = t
                                            .saturating_sub((f64::from(x) / timeline.scale) as u64);
                                    } else {
                                        target = Some(t);
                                    }
                                } else {
                                    target = Some(timeline.time(x, end));
                                }
                            }
                        }
                    }
                });
        }
        if let Some(t) = target {
            self.locate(t.min(self.max_time()));
            ui.ctx().request_repaint();
        }
        if self.preview.playing() || self.timeline.requested.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}
pub(super) struct Row {
    title: String,
    times: Vec<u64>,
}
impl Row {
    fn visible(&self, t: &Timeline, width: f32) -> Vec<(u64, usize)> {
        let start = self
            .times
            .partition_point(|&v| v < t.start)
            .saturating_sub(1);
        let end = self
            .times
            .partition_point(|&v| t.x(v) <= width)
            .saturating_add(1)
            .min(self.times.len());
        let mut groups = Vec::new();
        let mut k = start;
        while k < end {
            let time = self.times[k];
            let x = t.x(time);
            let count = self.times[k..end]
                .partition_point(|&v| t.x(v) < x + 12.)
                .max(1);
            groups.push((time, count));
            k += count;
        }
        groups
    }
}
fn rows(c: &ClipEntry) -> Vec<Row> {
    let mut rows = vec![];
    for tr in &c.tracks {
        macro_rules! row {
            ($title:expr,$id:expr,$keys:expr) => {
                Row {
                    title: format!("{} {}", $title, $id),
                    times: $keys.iter().map(|k| u64::from(k.at)).collect(),
                }
            };
        }
        rows.push(match tr {
            TrackEntry::Translation { joint, keys } => row!("关节平移", joint, keys),
            TrackEntry::Scale { joint, keys } => row!("关节缩放", joint, keys),
            TrackEntry::Rotation { joint, keys } => row!("关节旋转", joint, keys),
            TrackEntry::Visibility { slot, keys } => row!("可见性", slot, keys),
            TrackEntry::Attachment { slot, keys } => row!("附件", slot, keys),
            TrackEntry::Opacity { slot, keys } => row!("不透明度", slot, keys),
            TrackEntry::Order { keys } => row!("层序", "", keys),
        });
    }
    let mut times: Vec<u64> = c.markers.iter().map(|k| u64::from(k.at)).collect();
    times.sort_unstable();
    rows.push(Row {
        title: "提示标记".into(),
        times,
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_drag_and_snap() {
        let mut t = Timeline {
            start: 4_000_000_000,
            scale: 1.,
            snap: false,
            ..Default::default()
        };
        for dt in [59, 60, 61] {
            assert_eq!(t.time(dt as f32, u64::MAX), t.start + dt);
        }
        t.start = 0;
        t.snap = true;
        assert_eq!(
            [59., 60., 61., -60.].map(|x| t.time(x, 900)),
            [0, 120, 120, 0]
        );
    }
    #[test]
    fn fractional_time_does_not_catch_up() {
        let mut t = Timeline::default();
        assert_eq!(t.delta(1.), 0);
        let sum: u64 = (1..=144).map(|i| t.delta(1. + i as f64 / 144.)).sum();
        assert_eq!(sum, 7200);
        t.last = None;
        assert_eq!(t.delta(30.), 0);
    }
}

#[test]
fn dense_rows_keep_neighbours_and_original_keys() {
    let row = Row {
        title: String::new(),
        times: (0..10000).map(|i| i * 10).collect(),
    };
    let mut t = Timeline {
        start: 10000,
        scale: 0.001,
        ..Default::default()
    };
    let clusters = row.visible(&t, 20.);
    assert!(clusters.len() < 5);
    assert_eq!(clusters[0].0, 9990);
    assert_eq!(clusters.iter().map(|c| c.1).sum::<usize>(), 2003);
    t.scale = 2.;
    assert_eq!(
        row.visible(&t, 20.),
        [(9990, 1), (10000, 1), (10010, 1), (10020, 1)]
    );
    assert_eq!(row.times.len(), 10000);
}
