//! egui 原始输入 → `FrameInput` 的映射（SPEC.md 11.2，ADR-012）。仅覆盖 SPEC.md 4.9 的 `Key` 枚举。

use trellia_core::{FrameInput, Input, InputEvent, Key, MouseButton};

/// egui 按键 → Trellia 按键；不在 v1 `Key` 枚举中的键返回 `None`。
pub(crate) fn map_key(key: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match key {
        E::Escape => Key::Escape,
        E::Space => Key::Space,
        E::Enter => Key::Enter,
        E::F1 => Key::F1,
        E::F2 => Key::F2,
        E::F3 => Key::F3,
        E::Num1 => Key::Digit1,
        E::Num2 => Key::Digit2,
        E::Num3 => Key::Digit3,
        E::Num4 => Key::Digit4,
        E::Num5 => Key::Digit5,
        E::Num6 => Key::Digit6,
        E::Num7 => Key::Digit7,
        E::Num8 => Key::Digit8,
        E::Num9 => Key::Digit9,
        E::Num0 => Key::Digit0,
        E::ArrowUp => Key::ArrowUp,
        E::ArrowDown => Key::ArrowDown,
        E::ArrowLeft => Key::ArrowLeft,
        E::ArrowRight => Key::ArrowRight,
        _ => return None,
    })
}

/// egui 指针按键 → Trellia 鼠标按键。
pub(crate) fn map_button(button: egui::PointerButton) -> Option<MouseButton> {
    match button {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// 在 egui 进行命中测试前分流。每个后端的 Context 独立注册一份。对应 UC-40～42、UC-74。
#[derive(Default)]
pub struct EguiInput {
    layout: Option<(egui::Rect, f32)>,
    stable: bool,
    // 本遍的临时焦点和游戏已收到的焦点分开，直达帧也会执行 input_hook。
    unfocused: bool,
    last_sent_unfocused: bool,
    ui_buttons: Vec<MouseButton>,
    hover: Option<egui::Pos2>,
    deferred_move: Option<egui::Pos2>,
    pending: Vec<InputEvent>,
}

impl egui::Plugin for EguiInput {
    fn debug_name(&self) -> &'static str {
        "Trellia input"
    }

    fn input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        use egui::Event;
        if raw.viewport_id != egui::ViewportId::ROOT || ctx.current_pass_index() != 0 {
            return;
        }
        self.pending.clear();
        self.unfocused = self.last_sent_unfocused;
        let rect = raw
            .screen_rect
            .unwrap_or_else(|| ctx.input(|i| i.viewport_rect()));
        let ppp = raw.viewport().native_pixels_per_point.unwrap_or(1.0) * ctx.zoom_factor();
        self.stable = self.layout.replace((rect, ppp)) == Some((rect, ppp)) && rect.is_positive();
        let mut keyboard_ui = ctx.egui_wants_keyboard_input();
        let mut targets = None;
        if !raw
            .events
            .iter()
            .any(|e| matches!(e, Event::WindowFocused(_)))
            && self.unfocused == raw.focused
        {
            self.focus(ctx, raw.focused);
        }
        if let Some(p) = self.deferred_move.take() {
            raw.events.insert(0, Event::PointerMoved(p));
        }
        // egui 用本帧最终交互位置命中控件。UI 松开后的纯移动留到下一帧，
        // 游戏的悬停仍记录最新值。战场的按钮边沿不再交给 egui 二次命中。
        let mut ui_released = false;
        let mut cancelled = false;
        raw.events.retain_mut(|event| {
            match *event {
                Event::WindowFocused(focused) => {
                    self.focus(ctx, focused);
                    if !focused {
                        cancelled = true;
                        ui_released = false;
                    }
                }
                Event::PointerGone => {
                    self.cancel_pointer(ctx);
                    cancelled = true;
                    ui_released = false;
                    self.pending.push(InputEvent::PointerGone);
                }
                Event::PointerMoved(pos) => {
                    self.hover = Some(pos);
                    if ui_released {
                        self.deferred_move = Some(pos);
                        return false;
                    }
                }
                Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    ..
                } => {
                    if let Some(key) = map_key(key) {
                        if !pressed {
                            self.pending.push(InputEvent::KeyReleased(key));
                        } else if !keyboard_ui && !self.unfocused {
                            self.pending.push(InputEvent::KeyPressed(key));
                        }
                    }
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    if self.unfocused {
                        return false;
                    }
                    self.hover = Some(pos);
                    let Some(button) = map_button(button) else {
                        return true;
                    };
                    let ui = if pressed {
                        let hit = self.blocked(ctx, pos, &mut targets);
                        if hit && !self.ui_buttons.contains(&button) {
                            self.ui_buttons.push(button);
                        }
                        if !hit && keyboard_ui {
                            ctx.memory_mut(|m| {
                                if let Some(id) = m.focused() {
                                    m.surrender_focus(id)
                                }
                            });
                        }
                        keyboard_ui = hit;
                        hit
                    } else if let Some(idx) = self.ui_buttons.iter().position(|b| *b == button) {
                        self.ui_buttons.swap_remove(idx);
                        true
                    } else {
                        false
                    };
                    if ui {
                        ui_released = !pressed;
                        self.deferred_move = None;
                    } else {
                        self.pending.push(InputEvent::PointerButton {
                            button,
                            pressed,
                            pos_px: Some(trellia_core::Vec2::new(pos.x * ppp, pos.y * ppp)),
                        });
                        if ui_released {
                            self.deferred_move = Some(pos);
                            return false;
                        }
                        *event = Event::PointerMoved(pos);
                    }
                }
                _ => {}
            }
            true
        });
        if cancelled {
            discard_cancelled_presses(&mut raw.events);
        }
        if raw.viewport().close_requested() {
            self.pending.push(InputEvent::CloseRequested);
        }
    }
}

// egui 尚未处理本帧事件。逆序去掉取消前未配对的 UI 按下，保留已完成的点击和取消后的新操作。
fn discard_cancelled_presses(events: &mut Vec<egui::Event>) {
    use egui::Event;
    let mut cancelled = [false; egui::NUM_POINTER_BUTTONS];
    events.reverse();
    events.retain(|event| {
        match *event {
            Event::PointerGone | Event::WindowFocused(false) => cancelled.fill(true),
            Event::PointerButton {
                button, pressed, ..
            } => {
                if pressed && cancelled[button as usize] {
                    return false;
                }
                cancelled[button as usize] = false;
            }
            _ => {}
        }
        true
    });
    events.reverse();
}

impl EguiInput {
    fn blocked(
        &self,
        ctx: &egui::Context,
        pos: egui::Pos2,
        targets: &mut Option<Vec<egui::Rect>>,
    ) -> bool {
        !self.stable
            || !self.ui_buttons.is_empty()
            || ctx
                .layer_id_at(pos)
                .is_some_and(|l| l.order != egui::Order::Background)
            || !ctx.memory(|m| m.allows_interaction(egui::LayerId::background()))
            || targets
                .get_or_insert_with(|| ctx.interactive_rects_last_pass())
                .iter()
                .any(|r| r.contains(pos))
    }

    /// 首遍布局时按游戏按下的相同规则检查帧末悬停是否由 UI 遮挡。
    /// 保留 [`Self::collect`] 的原始指针位置。对应 UC-40、42、74。
    ///
    /// # Panics
    /// 后端未先向本 Context 注册 EguiInput。
    #[must_use]
    pub fn blocks_hover(ctx: &egui::Context) -> bool {
        let plugin = ctx.plugin::<Self>();
        let adapter = plugin.lock();
        adapter
            .hover
            .is_some_and(|pos| adapter.blocked(ctx, pos, &mut None))
    }

    /// UI 按钮松开后是否有留到下一帧的指针移动（UC-20、UC-40）。
    #[must_use]
    pub fn has_deferred_move(&self) -> bool {
        self.deferred_move.is_some()
    }

    /// 回放前以游戏实际收到的焦点为比较基准，直达帧可能绕过 collect。对应 UC-40～42、UC-74。
    pub fn sync_focus(&mut self, input: &Input) {
        self.last_sent_unfocused = !input.focused();
        if self.last_sent_unfocused {
            self.clear_capture();
        }
    }

    fn clear_capture(&mut self) {
        self.ui_buttons.clear();
        self.deferred_move = None;
        self.hover = None;
    }

    /// 取消当前上下文的指针操作，不产生松开或点击。对应 UC-40、UC-42、UC-74。
    pub fn cancel_pointer(&mut self, ctx: &egui::Context) {
        // 输入钩子先于 egui。若上一帧的按下已经配对到本帧较早的真实松开，保留它供 egui 确认。
        let release_pending = self.ui_buttons.is_empty() && ctx.input(|i| i.pointer.any_down());
        self.clear_capture();
        if !release_pending {
            // egui 的 PointerGone 默认允许离窗拖动，单独清除按钮归属不足以取消拖动。
            ctx.input_mut(|i| i.pointer = Default::default());
            ctx.stop_dragging();
        }
    }

    fn focus(&mut self, ctx: &egui::Context, focused: bool) {
        self.unfocused = !focused;
        if !focused {
            self.cancel_pointer(ctx);
        }
        self.pending.push(InputEvent::Focused(focused));
    }

    /// 仅在首遍布局取走已分流的游戏输入。对应 UC-20、UC-40～42。
    ///
    /// # Panics
    /// 后端未先向本 Context 注册 EguiInput。
    #[must_use]
    pub fn collect(ctx: &egui::Context, real_dt: f32) -> FrameInput {
        let ppp = ctx.pixels_per_point();
        let size = ctx.content_rect().size() * ppp;
        let plugin = ctx.plugin::<Self>();
        let mut adapter = plugin.lock();
        adapter.last_sent_unfocused = adapter.unfocused;
        FrameInput {
            real_dt,
            window_size_px: (size.x.round() as u32, size.y.round() as u32),
            mouse_pos_px: adapter.hover.map(|p| (p.x * ppp, p.y * ppp)),
            events: std::mem::take(&mut adapter.pending),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_v1_keys_only() {
        assert_eq!(map_key(egui::Key::Escape), Some(Key::Escape));
        assert_eq!(map_key(egui::Key::Num0), Some(Key::Digit0));
        assert_eq!(map_key(egui::Key::A), None);
        assert_eq!(
            map_button(egui::PointerButton::Secondary),
            Some(MouseButton::Right)
        );
    }

    #[test]
    fn collects_events_and_filters_repeats() {
        let ctx = egui::Context::default();
        let screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        ));
        // egui 在首个 pass 结束后才记录根 UI 区域，之前一律视为“指针在 egui 上”；先空跑一帧。
        let warmup = egui::RawInput {
            screen_rect,
            ..egui::RawInput::default()
        };
        ctx.add_plugin(EguiInput::default());
        ctx.run_ui(warmup, |ui| {
            let _ = EguiInput::collect(ui.ctx(), 0.0);
        })
        .textures_delta
        .clear();
        let raw = egui::RawInput {
            screen_rect,
            events: vec![
                egui::Event::PointerMoved(egui::pos2(10.0, 20.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(10.0, 20.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..egui::RawInput::default()
        };
        let mut collected = None;
        let mut output = ctx.run_ui(raw, |ui| {
            collected = Some(EguiInput::collect(ui.ctx(), 0.016));
        });
        output.textures_delta.clear();
        let input = collected.expect("run_ui 调用了闭包");
        assert_eq!(input.window_size_px, (800, 600));
        assert_eq!(input.mouse_pos_px, Some((10.0, 20.0)));
        assert_eq!(
            input.events,
            vec![
                InputEvent::PointerButton {
                    button: MouseButton::Left,
                    pressed: true,
                    pos_px: Some(trellia_core::Vec2::new(10.0, 20.0))
                },
                InputEvent::KeyPressed(Key::Space)
            ]
        );
    }
}
