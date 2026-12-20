//! UC-85 本地单槽的界面。只排队请求；版本列表与预览均来自宿主。
use super::*;

pub(in crate::dialogue::widget) const STATUS: f32 = 40.;

// 一次交付只接受之后的新按下。即使回到同一版本列表，旧按钮也不再生效。
pub(super) fn receive(ui: &mut DialogueUi, m: &StoryMailbox, now: Duration) -> bool {
    if ui.ctrl.local == m.local {
        return false;
    }
    let restored = matches!(
        ui.ctrl.local.as_ref().map(|v| &v.phase),
        Some(LocalPhase::Preview { .. })
    ) && matches!(m.local.as_ref().map(|v| &v.phase), Some(LocalPhase::Idle));
    ui.ctrl.local.clone_from(&m.local);
    ui.clear_hits();
    ui.ctrl.events.retain(|e| {
        matches!(
            e,
            egui::Event::Key { pressed: false, .. } | egui::Event::WindowFocused(_)
        )
    });
    ui.ctrl.message.clear();
    ui.ctrl.storage = None;
    if ui.ctrl.modal() {
        ui.want_focus = true;
        ui.reader.pause();
    } else {
        ui.ctrl.selected = 0;
        ui.reader.interrupt(now);
    }
    restored
}

pub(super) fn key(ui: &mut DialogueUi, key: Key) -> bool {
    // 保存仍可与阅读同帧提交、可被读档取代，不能再叠加历史层。
    if ui
        .ctrl
        .storage
        .is_some_and(|a| a != LocalAction::Save || key == Key::H)
    {
        return true;
    }
    if !ui.ctrl.modal() {
        return ui.keyboard == KeyboardPolicy::Shared && matches!(key, Key::S | Key::L);
    }
    let Some(v) = ui.ctrl.local.as_ref() else {
        return false;
    };
    let i = ui.ctrl.selected;
    let tool = match (&v.phase, key) {
        (_, Key::Escape) => Tool::Cancel,
        (LocalPhase::Preview { .. } | LocalPhase::Plan { .. }, Key::Enter) => Tool::Confirm,
        (LocalPhase::List, Key::Enter) => match v.generations.get(i) {
            Some(&g) => Tool::Version(g),
            None => return true,
        },
        (LocalPhase::List, Key::L) => Tool::Refresh,
        (LocalPhase::List, Key::PageDown) => Tool::Next,
        (LocalPhase::List, Key::PageUp) => Tool::Previous,
        (LocalPhase::List, _) => {
            let last = v.generations.len().saturating_sub(1);
            ui.ctrl.selected = match key {
                Key::ArrowDown => (i + 1).min(last),
                Key::ArrowUp => i.saturating_sub(1),
                Key::Home => 0,
                Key::End => last,
                _ => return true,
            };
            ui.clear_hits();
            return true;
        }
        _ => return true,
    };
    activate(ui, tool)
}

pub(super) fn activate(ui: &mut DialogueUi, tool: Tool) -> bool {
    let Some(v) = ui.ctrl.local.as_ref() else {
        return false;
    };
    if ui.ctrl.storage.is_some_and(|a| a != LocalAction::Save) {
        return true;
    }
    let action = match (&v.phase, tool) {
        (LocalPhase::Idle, Tool::Save) => {
            if v.writable {
                ui.ctrl.storage = Some(LocalAction::Save);
            }
            return true;
        }
        (LocalPhase::Idle, Tool::Restore) => {
            if ui.reader.phase() == Phase::Pending {
                return true;
            }
            LocalAction::List
        }
        (LocalPhase::Idle, _) => return false,
        (_, Tool::Cancel) => LocalAction::Cancel,
        (LocalPhase::Plan { .. }, Tool::Confirm) => LocalAction::Publish,
        (LocalPhase::Preview { .. }, Tool::Confirm) => LocalAction::Confirm,
        (LocalPhase::List, Tool::Refresh) => LocalAction::List,
        (LocalPhase::List, Tool::Version(g)) => LocalAction::Select(g),
        (LocalPhase::List, Tool::Previous | Tool::Next) => {
            let n = ui.ctrl.page_size;
            ui.ctrl.selected = if tool == Tool::Next {
                (ui.ctrl.selected + n).min(v.generations.len().saturating_sub(1))
            } else {
                ui.ctrl.selected.saturating_sub(n)
            };
            ui.clear_hits();
            return true;
        }
        _ => return true,
    };
    ui.ctrl.storage = Some(action);
    ui.clear_hits();
    true
}

// 地方有限时缩小固定文案，保留整个代号；不显示路径或宿主原始错误。
fn line(p: &egui::Painter, r: Rect, text: &str, font: &FontId, color: Color32) {
    let mut font = font.clone();
    let mut g = p.layout_no_wrap(text.into(), font.clone(), color);
    if g.size().x > r.width() || g.size().y > r.height() {
        font.size *= (r.width() / g.size().x).min(r.height() / g.size().y) * 0.95;
        g = p.layout_no_wrap(text.into(), font, color);
    }
    p.galley(r.center() - g.size() * 0.5, g, color);
}

pub(in crate::dialogue::widget) fn draw(
    ui: &mut DialogueUi,
    ctx: &egui::Context,
    geo: &Geometry,
    label: &Style,
) {
    let Some(v) = &ui.ctrl.local else { return };
    let ink = Color32::from_gray(239);
    let accent = Color32::from_rgb(255, 210, 120);
    let status = Rect::from_min_size(
        geo.visible.min - EVec2::new(0., STATUS),
        EVec2::new(geo.visible.width(), STATUS),
    );
    let enabled = !ui.blocked();
    area(
        ctx,
        "trellia-local-status",
        false,
        Order::Foreground,
        status,
        |a| {
            let p = a.painter();
            p.rect_filled(status, 0., Color32::from_rgb(29, 43, 61));
            let font = FontId::new(12., label.family.clone());
            let mut left = status;
            left.max.x = left.min.x + 64.;
            let badge = if v.writable {
                "本地存档"
            } else {
                "本地存档\n只读"
            };
            let badge = p.layout(badge.into(), font.clone(), accent, left.width());
            p.galley(left.center() - badge.size() * 0.5, badge, accent);
            let mut right = status;
            right.min.x = left.right() + 4.;
            right.max.x -= 4.;
            let msg = if ui.ctrl.message.is_empty() {
                &v.message
            } else {
                &ui.ctrl.message
            };
            // 两行可容纳“未能确认 + 清理异常 + 20 位代号”，不缩成微小单行。
            let status = p.layout(msg.to_owned(), font, ink, right.width());
            p.galley(right.center() - status.size() * 0.5, status, ink);
        },
    );
    if !ui.ctrl.modal() {
        return;
    }
    // 模态内只登记这一层的按钮。分页而非裁剪长列表，每一页都有取消和翻页入口。
    let mut panel = geo.visible.shrink(6.);
    panel.set_width(panel.width().min(544.));
    panel.set_height(panel.height().min(430.));
    panel = panel.translate(geo.visible.center() - panel.center());
    let small = panel.height() < 240.;
    let font = FontId::new(if small { 14. } else { 18. }, label.family.clone());
    let h = if small { 24. } else { 38. };
    let space = panel.shrink(6.);
    let title = Rect::from_min_size(space.min, EVec2::new(space.width(), h));
    let bottom = space.bottom() - h;
    let body = Rect::from_min_max(
        Pos2::new(space.left(), title.bottom() + 4.),
        Pos2::new(space.right(), bottom - 4.),
    );
    let count = (body.height() / (h + 4.)).floor().max(1.) as usize;
    ui.ctrl.page_size = count;
    let total = v.generations.len();
    ui.ctrl.selected = ui.ctrl.selected.min(total.saturating_sub(1));
    let index = ui.ctrl.selected;
    let page = index / count;
    let (layer, targets) = area(
        ctx,
        "trellia-local-menu",
        enabled,
        Order::Foreground,
        geo.visible,
        |a| {
            let p = a.painter().clone();
            p.rect_filled(geo.visible, 0., Color32::from_rgb(10, 15, 24));
            p.rect_filled(panel, 8., Color32::from_rgb(26, 35, 51));
            a.interact(geo.visible, Id::new("local-cover"), Sense::CLICK);
            let mut out = Vec::new();
            let mut button = |tool: Tool, rect: Rect, text: &str, selected: bool| {
                let fill = if selected {
                    Color32::from_rgb(74, 90, 130)
                } else {
                    Color32::from_rgb(48, 62, 89)
                };
                p.rect_filled(rect, 4., fill);
                line(
                    &p,
                    rect.shrink(2.),
                    text,
                    &font,
                    if selected { accent } else { ink },
                );
                a.interact(rect, Id::new(("local-action", v.epoch, text)), Sense::CLICK)
                    .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text));
                out.push((Target::Story(tool), rect));
            };
            let width = ((space.width() - 12.) / 4.).min(108.);
            let foot = |i: f32| {
                Rect::from_min_size(
                    Pos2::new(space.right() - width - i * (width + 4.), bottom),
                    EVec2::new(width, h),
                )
            };
            button(Tool::Cancel, foot(0.), "取消", false);
            match &v.phase {
                LocalPhase::Busy => line(&p, body, "处理中", &font, accent),
                LocalPhase::List => {
                    button(Tool::Refresh, foot(1.), "刷新", false);
                    if total == 0 {
                        line(&p, body, "尚无存档", &font, ink);
                    } else {
                        line(
                            &p,
                            title,
                            &format!(
                                "选择版本 · 未核验    {} / {}",
                                page + 1,
                                total.div_ceil(count)
                            ),
                            &font,
                            accent,
                        );
                        if page > 0 {
                            button(Tool::Previous, foot(3.), "上一页", false);
                        }
                        if (page + 1) * count < total {
                            button(Tool::Next, foot(2.), "下一页", false);
                        }
                        for (i, g) in v
                            .generations
                            .iter()
                            .enumerate()
                            .skip(page * count)
                            .take(count)
                        {
                            let selected = i == index;
                            let rect = Rect::from_min_size(
                                body.min + EVec2::new(0., (i % count) as f32 * (h + 4.)),
                                EVec2::new(body.width(), h),
                            );
                            let marker = if selected { "▶ " } else { "" };
                            button(
                                Tool::Version(*g),
                                rect,
                                &format!("{marker}第 {g} 代"),
                                selected,
                            );
                        }
                    }
                }
                LocalPhase::Plan {
                    generation,
                    node,
                    remaining: (files, temps),
                } => {
                    line(
                        &p,
                        title,
                        &format!("另存第 {generation} 代 · {node}"),
                        &font,
                        accent,
                    );
                    let rows = body.split_top_bottom_at_fraction(0.5);
                    let seen = match v.generations.first() {
                        Some(n) => format!("最新可见第 {n} 代 · 未核验"),
                        None => "尚无存档".into(),
                    };
                    line(&p, rows.0, &seen, &font, ink);
                    line(
                        &p,
                        rows.1,
                        &format!("剩余 · 正式 {files}/64 · 临时 {temps}/16"),
                        &font,
                        ink,
                    );
                    button(Tool::Confirm, foot(1.), "确认另存", true);
                }
                LocalPhase::Preview {
                    generation,
                    node,
                    text,
                } => {
                    line(
                        &p,
                        title,
                        &format!("预览 · 第 {generation} 代 · {node}"),
                        &font,
                        accent,
                    );
                    let g = p.layout(text.clone(), font.clone(), ink, body.width());
                    p.galley(body.center() - g.size() * 0.5, g, ink);
                    button(Tool::Confirm, foot(1.), "确认读档", true);
                }
                LocalPhase::Idle => {}
            }
            out
        },
    );
    ui.targets.clear();
    ui.targets
        .extend(targets.into_iter().map(|(t, r)| (t, r, layer)));
}
