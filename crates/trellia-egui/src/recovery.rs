//! 根窗口确认隐藏后，在 egui 分流之前取消旧输入（UC-87，ADR-049）。
use egui::{Context, Event, ImeEvent, Key, RawInput, TouchDeviceId, TouchId, TouchPhase};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Recovery {
    hidden: bool,
    fenced: bool,
    // eframe 0.36.2 的 prepare_raw_input 把仅运行逻辑时的输入放到下一批之前。
    // 截屏只保留 Arc。若下一批属于子视口，暂存前缀直到根视口再次运行。
    carried: Vec<Event>,
    detached: bool,
    // 只封锁已确认隐藏期间仍按住的键。真实失焦照常交付，不能证明玩家已松开。
    blocked: BTreeSet<Key>,
    composing: bool,
    touches: Touches,
}

impl Recovery {
    pub(super) fn filter(&mut self, ctx: &Context, raw: &mut RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            if !self.detached && !self.carried.is_empty() && raw.events.starts_with(&self.carried) {
                raw.events.drain(..self.carried.len());
                self.detached = true;
            }
            return;
        }
        self.hidden = raw.viewport().visible() == Some(false);
        if self.hidden && !self.fenced {
            self.fenced = true;
            ctx.input(|i| self.blocked.extend(i.keys_down.iter().copied()));
        }

        if self.fenced {
            self.isolate(ctx, raw);
        } else {
            self.visible(&mut raw.events);
        }
    }

    fn isolate(&mut self, ctx: &Context, raw: &mut RawInput) {
        // 未标时的混合批次无法区分揭开前后。直到真正重建根 UI 才重新接受输入。
        if self.detached {
            raw.events.splice(..0, self.carried.iter().cloned());
            self.detached = false;
        }
        // 仅处理新增事件，避免把自己生成的触点取消当成原生手势结束。
        let fresh = raw
            .events
            .strip_prefix(self.carried.as_slice())
            .unwrap_or(&raw.events);
        for event in fresh {
            match event {
                Event::Touch { id, phase, .. } => {
                    self.touches.primary(*id, *phase);
                }
                Event::Key { key, pressed, .. } => {
                    if *pressed {
                        self.blocked.insert(*key);
                    } else {
                        self.blocked.remove(key);
                    }
                }
                _ => {}
            }
        }
        raw.events.retain(|e| {
            matches!(
                e,
                Event::WindowFocused(_) | Event::Screenshot { .. } | Event::ModifiersChanged(_)
            )
        });
        raw.hovered_files.clear();
        raw.dropped_files.clear();

        // egui 不经过按键松开边沿。游戏端在下一次快照开始时独立取消。
        ctx.input_mut(|i| {
            i.pointer = Default::default();
            i.keys_down.clear();
        });
        ctx.stop_dragging();
        self.touches.cancel(&mut raw.events);
        raw.events.push(Event::PointerGone);
        if self.composing {
            raw.events.push(Event::Ime(ImeEvent::Preedit {
                text: String::new(),
                active_range_chars: None,
            }));
        }
        if self.carried != raw.events {
            self.carried.clone_from(&raw.events);
        }
    }

    fn visible(&mut self, events: &mut Vec<Event>) {
        // 先按原始顺序判定，再统一删除。移除旧触点后不能让本不相邻的键与文本配对。
        let mut discard = Vec::new();
        for (index, event) in events.iter().enumerate() {
            let next = &events[index + 1..];
            match *event {
                Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    ..
                } => {
                    let count = self
                        .touches
                        .interrupted_tail(device_id, id, phase, pos, next);
                    discard.extend(index..index + count);
                }
                // egui-winit 不传递原生 repeat 标记，收到同键松开前继续拦截。
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if self.blocked.contains(&key) => {
                    discard.push(index);
                    if !pressed {
                        self.blocked.remove(&key);
                    } else if may_emit_text(key, modifiers)
                        && matches!(next.first(), Some(Event::Text(_)))
                    {
                        discard.push(index + 1);
                    }
                }
                Event::Ime(ImeEvent::Preedit { ref text, .. }) => self.composing = !text.is_empty(),
                Event::Ime(ImeEvent::Commit(_)) => self.composing = false,
                _ => {}
            }
        }
        if !discard.is_empty() {
            let mut indices = discard.into_iter().peekable();
            let mut index = 0;
            events.retain(|_| {
                let keep = indices.next_if_eq(&index).is_none();
                index += 1;
                keep
            });
        }
    }

    pub(super) fn root_ui(&mut self) -> bool {
        let cancel = self.fenced;
        self.carried.clear();
        if self.fenced {
            self.touches.active.clear();
            self.composing = false;
            self.fenced = self.hidden;
        }
        cancel
    }
}

// egui 独立维护触点表，PointerGone 只取消指针，不能清除手势。
#[derive(Default)]
struct Touches {
    active: BTreeMap<(TouchDeviceId, TouchId), egui::Pos2>,
    pointer: Option<TouchId>,
    interrupted: bool,
}

impl Touches {
    // 与 egui-winit 0.36.2 State::on_touch 对齐。它只用 id 决定是否追加模拟鼠标事件。
    fn primary(&mut self, id: TouchId, phase: TouchPhase) -> bool {
        if self.pointer.is_some_and(|other| other != id) {
            return false;
        }
        match phase {
            TouchPhase::Start => self.pointer = Some(id),
            TouchPhase::End | TouchPhase::Cancel => self.pointer = None,
            TouchPhase::Move => {}
        }
        true
    }

    fn cancel(&mut self, events: &mut Vec<Event>) {
        self.interrupted = true;
        // 每次 logic-only 先前的 Cancel 已被过滤，重建同一份，直到根 UI 实际收到。
        for (&(device_id, id), &pos) in &self.active {
            events.push(Event::Touch {
                device_id,
                id,
                phase: TouchPhase::Cancel,
                pos,
                force: None,
            });
        }
    }

    // 更新当前手势，返回要丢弃的旧触点及其相邻模拟鼠标事件的总数。
    fn interrupted_tail(
        &mut self,
        device_id: TouchDeviceId,
        id: TouchId,
        phase: TouchPhase,
        pos: egui::Pos2,
        next: &[Event],
    ) -> usize {
        let primary = self.primary(id, phase);
        let contact = (device_id, id);
        match phase {
            TouchPhase::Start => {
                self.active.insert(contact, pos);
            }
            TouchPhase::Move if let Some(last) = self.active.get_mut(&contact) => *last = pos,
            TouchPhase::End | TouchPhase::Cancel if self.active.remove(&contact).is_some() => {}
            _ if self.interrupted => {
                return match (primary, phase, next) {
                    (true, TouchPhase::Move, [Event::PointerMoved(p), ..]) if *p == pos => 2,
                    (
                        true,
                        TouchPhase::End,
                        [
                            Event::PointerButton {
                                button: egui::PointerButton::Primary,
                                pressed: false,
                                ..
                            },
                            Event::PointerGone,
                            ..,
                        ],
                    ) => 3,
                    (true, TouchPhase::End | TouchPhase::Cancel, [Event::PointerGone, ..]) => 2,
                    _ => 1,
                };
            }
            _ => {}
        }
        0
    }
}

// egui-winit 0.36.2 的 on_keyboard_input 跳过命令组合与控制字符。
// 只对可能产生打印文本的被拦按键关联紧邻 Text，不读取文本内容。
fn may_emit_text(key: Key, modifiers: egui::Modifiers) -> bool {
    use egui::Key::*;
    !modifiers.ctrl
        && !modifiers.command
        && !modifiers.mac_cmd
        && matches!(
            key,
            Space
                | Colon
                | Comma
                | Backslash
                | IntlBackslash
                | Slash
                | Pipe
                | Questionmark
                | Exclamationmark
                | OpenBracket
                | CloseBracket
                | OpenCurlyBracket
                | CloseCurlyBracket
                | Backtick
                | Minus
                | Period
                | Plus
                | Equals
                | Semicolon
                | Quote
                | Num0
                | Num1
                | Num2
                | Num3
                | Num4
                | Num5
                | Num6
                | Num7
                | Num8
                | Num9
                | A
                | B
                | C
                | D
                | E
                | F
                | G
                | H
                | I
                | J
                | K
                | L
                | M
                | N
                | O
                | P
                | Q
                | R
                | S
                | T
                | U
                | V
                | W
                | X
                | Y
                | Z
        )
}
