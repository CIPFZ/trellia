use super::{Theme, primary, secondary};
use egui::{Color32, Context, FocusDirection, Frame, Id, Key, Modal, Response, ScrollArea, Stroke};
use std::hash::Hash;

/// 由场景持有的确认框。每遍在触发按钮之后调用 [`Self::show`]，关闭后也继续调用以归还焦点。
/// 同一视口一次使用一个确认框。对应 UC-40、UC-41、UC-61、UC-87。
pub struct ConfirmDialog {
    id: Id,
    trigger: Option<Id>,
    opened: u64,
    restore: Option<Id>,
}

impl ConfirmDialog {
    /// 用视口内唯一且稳定的标识创建关闭的确认框。对应 UC-61。
    #[must_use]
    pub fn new(id_salt: impl Hash + std::fmt::Debug) -> Self {
        Self {
            id: Id::new(id_salt),
            trigger: None,
            opened: 0,
            restore: None,
        }
    }

    /// 打开并记录关闭时的焦点目标。打开期间重复调用无效。对应 UC-40、UC-41、UC-61。
    pub fn open(&mut self, trigger: &Response) {
        if self.trigger.is_none() && trigger.enabled() {
            self.trigger = Some(trigger.id);
            self.opened = trigger.ctx.cumulative_frame_nr();
            trigger.ctx.request_discard("measure confirmation");
        }
    }

    /// 当前是否等待选择。对应 UC-61。
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.trigger.is_some()
    }

    /// 仅在关闭的一遍返回 `Some(true)`（确认）或 `Some(false)`（取消、Esc 或点遮罩）。
    /// 打开帧不能提交；初始焦点在取消，Tab 和 Shift-Tab 在两个动作间循环。对应 UC-41、UC-61、UC-87。
    #[must_use]
    pub fn show(
        &mut self,
        ctx: &Context,
        theme: &Theme,
        title: &str,
        body: &str,
        cancel: &str,
        confirm: &str,
    ) -> Option<bool> {
        // egui 的模态层限制在下一遍才清除，底层控件在注册时会主动放弃焦点。
        if let Some(id) = self.restore.take()
            && let Some(trigger) = ctx.read_response(id).filter(Response::enabled)
        {
            trigger.request_focus();
        }
        let trigger = self.trigger?;
        let opening = self.opened == ctx.cumulative_frame_nr();
        let interrupted =
            ctx.input(|i| !i.focused || i.events.contains(&egui::Event::WindowFocused(false)));
        let tab = ctx.input(|i| i.events.iter().any(|e| matches!(e,
            egui::Event::Key { key: Key::Tab, pressed:true, modifiers, .. } if modifiers.is_none() || modifiers.shift_only()
        )));
        if tab {
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        let size = ctx.content_rect().size();
        let s = theme.scale;
        let margin = (24. * s).min(size.x * 0.06).min(size.y * 0.06).round();
        let frame = Frame::new()
            .inner_margin(margin)
            .corner_radius(16. * s)
            .stroke(Stroke::new(1., theme.border))
            .fill(theme.surface);
        let modal = Modal::new(self.id)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(156))
            .show(ctx, |ui| {
                theme.apply(ui);
                let available = size - egui::Vec2::splat(2. * margin + 18.);
                ui.set_width((340. * s).min(available.x).max(1.));
                ui.set_max_height(available.y.max(1.));
                ScrollArea::vertical()
                    .min_scrolled_height(1.)
                    .max_height(available.y.max(1.))
                    .show(ui, |ui| {
                        ui.add_space(5.);
                        ui.heading(title);
                        ui.label(body);
                        ui.add_space(8. * s);
                        let buttons = ui
                            .horizontal_wrapped(|ui| (secondary(ui, cancel), primary(ui, confirm)))
                            .inner;
                        // 在滚动区结算前提交滚动目标。Tab 不改变此遍已采集的点击。
                        if tab && !opening && !interrupted {
                            let (no, yes) = &buttons;
                            let next = if no.has_focus() { yes } else { no };
                            next.request_focus();
                            next.scroll_to_me(None);
                            ctx.request_discard("move confirmation focus");
                        }
                        ui.add_space(5.);
                        buttons
                    })
                    .inner
            });
        let (no, yes) = &modal.inner;
        if opening || interrupted {
            no.request_focus();
            return None;
        }
        if !modal.is_top_modal {
            return None;
        }
        let cancel = modal.should_close() || no.clicked() && !tab;
        if cancel || yes.clicked() && !tab {
            let accepted = !cancel;
            self.trigger = None;
            self.restore = Some(trigger);
            ctx.memory_mut(|m| m.request_focus(trigger));
            ctx.request_discard("close confirmation");
            return Some(accepted);
        }
        if !no.has_focus() && !yes.has_focus() {
            no.request_focus();
        }
        None
    }
}
