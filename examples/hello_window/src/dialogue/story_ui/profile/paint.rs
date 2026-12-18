//! UC-86。状态、操作区、正文和页脚独立排版，确认按钮不改变分页。
use super::*;

pub(super) const HEADER: f32 = 56.;
const TITLE: &str = "本地游戏资料 · 自动保存";
const NEW: &str = "新点亮引路灯";
const ON: &str = "图鉴 · 引路灯已点亮";
const OFF: &str = "图鉴 · 引路灯未点亮";
const FIRST: &str = "结束并申请点亮引路灯";
const AGAIN: &str = "已点亮，确认结束";
const REMINDER: &str = "回溯、读书签和重开章节会保留引路灯。";
const WARNING: &str = "删除、替换或还原整份资料可能丢失点亮记录。";
const RESIZE: &str = "请放大窗口以继续阅读";
pub(in crate::dialogue) const PROFILE_TEXT: &str = concat!(
    "本地游戏资料 · 自动保存新点亮引路灯图鉴未已结束并申请，确认取消打开",
    "回溯、读书签和重开章节会保留引路灯。删除、替换或还原整份资料可能丢失点亮记录。",
    "请放大窗口以继续阅读退出存书签预览第代覆盖现有核对从上次保存继续",
    "一处剧情可覆盖？确定读取按选择取消",
    "保存中已停止快进回看设置返回旁白0123456789/·（）()TabEnterEscSCE…"
);

pub(super) fn fits(ui: &DialogueUi, ctx: &egui::Context, g: &Geometry) -> bool {
    let r = g.visible.intersect(ctx.content_rect());
    if r.width() < 620. || g.panel.top() - r.top() < 164. || !r.contains_rect(g.panel) {
        return false;
    }
    let l = ui.reader.layout();
    l.pages.get(ui.reader.page()).is_none_or(|p| {
        let lines = &l.lines[p.lines.clone()];
        lines
            .iter()
            .all(|line| !line.overflow && line.width <= g.text.width())
            && lines.iter().map(|line| line.pitch).sum::<f32>() <= g.text.height() + 0.01
    })
}

fn controls(ui: &DialogueUi, v: &ProfileView) -> Vec<(Tool, &'static str)> {
    use Tool::*;
    let cancel = (Cancel, "取消");
    match v.phase {
        Stage::Preview { .. } => vec![(Confirm, "确认读取"), cancel],
        Stage::Overwrite => vec![(Confirm, "覆盖书签"), cancel],
        Stage::Unknown => vec![(Confirm, "核对")],
        Stage::Reset => vec![(Confirm, "从上次保存继续")],
        Stage::Busy | Stage::Stopped => vec![],
        Stage::Idle if ui.reader.history_open() => vec![],
        Stage::Idle if ui.ctrl.preferences => vec![(Settings, "返回")],
        Stage::Idle if ui.ctrl.profile.confirming(ui) => {
            vec![(Confirm, if v.lit { AGAIN } else { FIRST }), cancel]
        }
        Stage::Idle => {
            let mut row = vec![(Settings, "设置")];
            if ui.reader.text().is_some() {
                row.push((Review, "回看"));
            }
            if !ui.ctrl.profile.s5() {
                row.push((
                    Skip,
                    if ui.ctrl.run.is_some() {
                        "停止"
                    } else {
                        "快进"
                    },
                ));
            } else if ui.ctrl.profile.dismissed {
                row.push((Reopen, "打开确认"));
            }
            row.push((Save, "存书签"));
            if v.bookmark {
                row.push((Restore, "读书签"));
            }
            row.push((Restart, "重开章节"));
            row
        }
    }
}

fn note(ui: &DialogueUi, v: &ProfileView) -> String {
    match &v.phase {
        Stage::Overwrite => "一处剧情书签可覆盖。确定覆盖现有书签？".into(),
        Stage::Preview { node, text, source } => {
            format!("书签预览 · 第 {source} 代 · {node}\n{text}")
        }
        Stage::Idle if ui.ctrl.profile.confirming(ui) => {
            let mut message = format!("{REMINDER}\n{WARNING}");
            if ui.keyboard == KeyboardPolicy::Exclusive {
                message.push_str("\n按 Tab 选择，按 Enter 确认，按 Esc 取消。");
            }
            message
        }
        _ => String::new(),
    }
}

fn header(ui: &DialogueUi, v: &ProfileView) -> String {
    let lamp = if ui.ctrl.profile.new_lamp {
        NEW
    } else if v.lit {
        ON
    } else {
        OFF
    };
    format!("{TITLE}     {lamp}     {} · 第 {} 代", v.node, v.version)
}

pub(super) fn draw(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    g: &Geometry,
    v: &ProfileView,
    first: bool,
    room: bool,
) -> bool {
    let body = ui.body_style();
    let label = DialogueUi::label_style();
    let ppp = ctx.pixels_per_point();
    let mut rect = g.visible;
    rect.min.y -= HEADER;
    rect = rect.intersect(ctx.content_rect());
    if room {
        draw_panel(ui, ctx, g, &body, &label);
        let choices =
            ui.reader.choice_visit().is_some() && !ui.reader.history_open() && !ui.ctrl.preferences;
        if choices && matches!(v.phase, Stage::Idle | Stage::Busy | Stage::Stopped) {
            let mut choices_geo = *g;
            choices_geo.pad = 7.;
            choices_geo.label = 16.;
            let style = Style {
                size: 16.,
                ..label.clone()
            };
            draw_choices(ui, ctx, &choices_geo, &style, ppp, true);
        }
        if ui.reader.history_open() && matches!(v.phase, Stage::Idle | Stage::Busy | Stage::Stopped)
        {
            let display = ui.ctrl.display.clone();
            let rows = display
                .as_ref()
                .map_or(vec![], |d| entries(d, ui.ctrl.review));
            draw_history(ui, ctx, g, &body, &label, &rows, ppp);
        } else if ui.history.opened {
            ui.history = HistoryView::default();
        }
        draw_settings(ui, ctx, first, g);
    }
    if v.phase != Stage::Idle || ui.ctrl.preferences || ui.ctrl.profile.confirming(ui) {
        ui.targets.clear();
    }
    let mut top = rect;
    top.max.y = if room {
        if matches!(v.phase, Stage::Busy | Stage::Stopped)
            || ui.reader.history_open() && v.phase == Stage::Idle
        {
            g.visible.top()
        } else if ui.ctrl.preferences || (v.phase == Stage::Idle && !ui.ctrl.profile.confirming(ui))
        {
            g.visible.top() + 40.
        } else {
            g.panel.top() - 8.
        }
    } else {
        rect.bottom()
    };
    let font = FontId::new(if rect.width() < 740. { 14. } else { 16. }, label.family);
    let row = if room { controls(ui, v) } else { vec![] };
    let note = note(ui, v);
    let (layer, (hits, fit)) = area(
        ctx,
        "trellia-profile",
        !ui.blocked(),
        Order::Foreground,
        top,
        |a| {
            let p = a.painter().clone();
            let mut hits = Vec::new();
            let mut fit = true;
            p.rect_filled(top, 6., Color32::from_rgb(16, 23, 37));
            let amber = Color32::from_rgb(255, 214, 141);
            let at = top.min + egui::vec2(14., 4.);
            let (mut exit, glyphs) = button_rect(&p, "退出", &font, at);
            exit = exit.translate(egui::vec2(top.right() - exit.right() - 8., 0.));
            a.interact(exit, Id::new("profile-exit"), Sense::CLICK);
            paint_button(&p, exit, glyphs, Color32::from_gray(50));
            hits.push((story(Tool::Exit), exit));
            let msg = if !v.message.is_empty() {
                v.message.as_str()
            } else {
                ui.ctrl.message.as_str()
            };
            if !room {
                let mut pos = at + egui::vec2(0., 35.);
                for line in [RESIZE, TITLE, if v.lit { ON } else { OFF }, msg] {
                    let text = p.layout(
                        line.into(),
                        font.clone(),
                        amber,
                        (top.width() - 28.).max(1.),
                    );
                    let h = text.size().y;
                    p.galley(pos, text, amber);
                    pos.y += h + 3.;
                }
                return (hits, true);
            }
            let mut title = header(ui, v);
            if p.layout_no_wrap(title.clone(), font.clone(), amber)
                .size()
                .x
                > exit.left() - at.x - 4.
            {
                title.truncate(title.rfind(" · 第").unwrap_or(title.len()));
            }
            let status = p.text(at, Align2::LEFT_TOP, title, font.clone(), amber);
            fit &= status.right() < exit.left() && status.height() <= 26.;
            let message = p.text(
                at + egui::vec2(0., status.height()),
                Align2::LEFT_TOP,
                msg,
                font.clone(),
                Color32::WHITE,
            );
            fit &= message.right() < exit.left();
            let mut x = top.right() - 12.;
            let y = if note.is_empty() {
                g.visible.top() + 2.
            } else {
                top.bottom() - 39.
            };
            for (tool, title) in row.into_iter().rev() {
                let (mut r, glyphs) = button_rect(&p, title, &font, Pos2::new(x, y));
                r = r.translate(egui::vec2(-r.width(), 0.));
                x = r.left() - 8.;
                fit &= top.contains_rect(r);
                let fill = if tool == Tool::Confirm {
                    Color32::from_rgb(39, 93, 108)
                } else {
                    Color32::from_rgb(48, 62, 89)
                };
                paint_button(&p, r, glyphs, fill);
                if ui.ctrl.profile.focus == Some(tool) {
                    p.rect_stroke(
                        r.expand(2.),
                        5.,
                        Stroke::new(2., amber),
                        StrokeKind::Outside,
                    );
                }
                a.interact(r, Id::new(("profile", title)), Sense::CLICK);
                hits.push((story(tool), r));
            }
            if !note.is_empty() {
                let info = p.layout(note, font.clone(), Color32::WHITE, top.width() - 28.);
                let start = Pos2::new(
                    at.x,
                    g.visible.top() + ((y - g.visible.top() - info.size().y) * 0.5).max(4.),
                );
                fit &= start.y + info.size().y <= y - 3.;
                p.galley(start, info, Color32::WHITE);
            }
            if !fit {
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(top.left(), g.visible.top()), top.max),
                    0.,
                    Color32::from_rgb(16, 23, 37),
                );
                p.text(
                    top.center_bottom() - egui::vec2(0., 5.),
                    Align2::CENTER_BOTTOM,
                    RESIZE,
                    font,
                    amber,
                );
                hits.truncate(1);
            }
            (hits, fit && a.is_visible())
        },
    );
    if !fit {
        ui.targets.clear();
    }
    ui.targets
        .extend(hits.into_iter().map(|(t, r)| (t, r, layer)));
    fit
}
