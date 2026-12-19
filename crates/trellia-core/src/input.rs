//! 输入状态与帧 IO（SPEC.md 4.9）。

use glam::Vec2;

/// 鼠标按键。对应 UC-40。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MouseButton {
    /// 左键。
    Left,
    /// 右键。
    Right,
    /// 中键。
    Middle,
}

/// v1 支持的键盘按键（UC-41）。新增需引用用例。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    /// Esc（暂停）。
    Escape,
    /// 空格（继续）。
    Space,
    /// 回车。
    Enter,
    /// F1（调试面板）。
    F1,
    /// F2。
    F2,
    /// F3。
    F3,
    /// 数字键 1（快捷选卡）。
    Digit1,
    /// 数字键 2。
    Digit2,
    /// 数字键 3。
    Digit3,
    /// 数字键 4。
    Digit4,
    /// 数字键 5。
    Digit5,
    /// 数字键 6。
    Digit6,
    /// 数字键 7。
    Digit7,
    /// 数字键 8。
    Digit8,
    /// 数字键 9。
    Digit9,
    /// 数字键 0。
    Digit0,
    /// 方向键上。
    ArrowUp,
    /// 方向键下。
    ArrowDown,
    /// 方向键左。
    ArrowLeft,
    /// 方向键右。
    ArrowRight,
}

/// 每帧开始时快照一次的输入状态，一帧内所有系统看到一致的值（UC-40、UC-41、UC-42）。
///
/// `just_pressed` / `just_released` 仅在事件所在帧的准备阶段后到下一帧准备阶段
/// 之前为真。多个 FixedUpdate tick 共享同一帧输入快照。
#[derive(Clone, Debug, Default)]
pub struct Input {
    /// 鼠标在逻辑坐标系中的位置；光标不在窗口内时为 `None`。
    ///
    /// App 先写入物理像素值，`GfxPlugin` 在 `PrepareInput` 中改写为逻辑坐标（ADR-014）。
    pub mouse_pos: Option<Vec2>,
    /// 本帧 `FrameInput` 的原始鼠标物理像素坐标（ADR-003）。
    pub mouse_pos_px: Option<Vec2>,
    /// 本帧 `FrameInput` 的窗口物理像素尺寸（ADR-003）。
    pub window_size_px: Vec2,
    events: Vec<GameInputEvent>,
    unfocused: bool,
    mouse_down: u8,
    mouse_pressed: u8,
    mouse_released: u8,
    key_down: u32,
    key_pressed: u32,
    key_released: u32,
}

fn mouse_bit(b: MouseButton) -> u8 {
    1 << (b as u8)
}

fn key_bit(k: Key) -> u32 {
    1 << (k as u32)
}

impl Input {
    /// 游戏最近收到的窗口焦点状态，初始为聚焦。对应 UC-40～42。
    #[must_use]
    pub fn focused(&self) -> bool {
        !self.unfocused
    }

    /// 本帧有序边沿与取消原因，所有读者共享。使用 gfx 时从 First 起读取逻辑坐标。对应 UC-40～42、UC-87。
    #[must_use]
    pub fn events(&self) -> &[GameInputEvent] {
        &self.events
    }

    /// 视口系统在 PrepareInput 中调用一次。悬停允许在画面外，操作仅接受有效落点。对应 UC-20、UC-40。
    pub fn map_pointer_positions(
        &mut self,
        to_logical: impl Fn(Vec2) -> Vec2,
        contains: impl Fn(Vec2) -> bool,
    ) {
        self.mouse_pos = self.mouse_pos_px.map(&to_logical);
        for event in &mut self.events {
            if let GameInputEvent::PointerButton { pos, .. } = event {
                *pos = pos.map(&to_logical).filter(|p| contains(*p));
            }
        }
    }

    /// 本帧指定按钮的有效按下位置，按输入顺序返回。对应 UC-40、UC-42。
    pub fn presses(&self, button: MouseButton) -> impl Iterator<Item = Vec2> + '_ {
        self.events.iter().filter_map(move |event| match *event {
            GameInputEvent::PointerButton {
                button: b,
                pressed: true,
                pos,
            } if b == button => pos,
            _ => None,
        })
    }

    /// 按键当前是否按住。
    #[must_use]
    pub fn mouse_down(&self, b: MouseButton) -> bool {
        self.mouse_down & mouse_bit(b) != 0
    }

    /// 按键是否在本帧刚按下。
    #[must_use]
    pub fn mouse_just_pressed(&self, b: MouseButton) -> bool {
        self.mouse_pressed & mouse_bit(b) != 0
    }

    /// 按键是否在本帧刚释放。
    #[must_use]
    pub fn mouse_just_released(&self, b: MouseButton) -> bool {
        self.mouse_released & mouse_bit(b) != 0
    }

    /// 键当前是否按住。
    #[must_use]
    pub fn key_down(&self, k: Key) -> bool {
        self.key_down & key_bit(k) != 0
    }

    /// 键是否在本帧刚按下。
    #[must_use]
    pub fn key_just_pressed(&self, k: Key) -> bool {
        self.key_pressed & key_bit(k) != 0
    }

    /// 键是否在本帧刚释放。
    #[must_use]
    pub fn key_just_released(&self, k: Key) -> bool {
        self.key_released & key_bit(k) != 0
    }

    /// 用本帧 `FrameInput` 写入快照。返回本帧是否收到 `CloseRequested`。
    pub(crate) fn begin_frame(&mut self, input: &FrameInput) -> bool {
        let (w, h) = input.window_size_px;
        let size = Vec2::new(w as f32, h as f32);
        self.window_size_px = size;
        self.mouse_pos_px = input.mouse_pos_px.map(|(x, y)| Vec2::new(x, y));
        self.mouse_pos = self.mouse_pos_px;
        self.mouse_pressed = 0;
        self.mouse_released = 0;
        self.key_pressed = 0;
        self.key_released = 0;
        self.events.clear();
        let mut close = false;
        for event in &input.events {
            let edge = match *event {
                InputEvent::CancelHeld => {
                    self.mouse_down = 0;
                    self.key_down = 0;
                    GameInputEvent::CancelHeld
                }
                InputEvent::PointerGone => {
                    self.mouse_released |= self.mouse_down;
                    self.mouse_down = 0;
                    GameInputEvent::PointerGone
                }
                InputEvent::Focused(focused) => {
                    self.unfocused = !focused;
                    if !focused {
                        self.mouse_released |= self.mouse_down;
                        self.mouse_down = 0;
                        self.key_released |= self.key_down;
                        self.key_down = 0;
                    }
                    GameInputEvent::Focused(focused)
                }
                InputEvent::CloseRequested => {
                    close = true;
                    continue;
                }
                _ if self.unfocused => continue,
                InputEvent::PointerButton {
                    button,
                    pressed,
                    pos_px,
                } => {
                    if self.mouse_down(button) == pressed {
                        continue;
                    }
                    let bit = mouse_bit(button);
                    if pressed {
                        self.mouse_pressed |= bit;
                        self.mouse_down |= bit;
                    } else {
                        self.mouse_released |= bit;
                        self.mouse_down &= !bit;
                    }
                    GameInputEvent::PointerButton {
                        button,
                        pressed,
                        pos: pos_px,
                    }
                }
                InputEvent::KeyPressed(k) if !self.key_down(k) => {
                    self.key_pressed |= key_bit(k);
                    self.key_down |= key_bit(k);
                    GameInputEvent::KeyPressed(k)
                }
                InputEvent::KeyReleased(k) if self.key_down(k) => {
                    self.key_released |= key_bit(k);
                    self.key_down &= !key_bit(k);
                    GameInputEvent::KeyReleased(k)
                }
                InputEvent::KeyPressed(_) | InputEvent::KeyReleased(_) => continue,
            };
            self.events.push(edge);
        }
        close
    }
}

/// 后端每帧传入 `App::frame` 的输入。坐标为物理窗口像素。对应 UC-10、UC-40、UC-42。
#[derive(Clone, Debug, Default)]
pub struct FrameInput {
    /// 本帧真实秒数。
    pub real_dt: f32,
    /// 窗口物理像素尺寸。
    pub window_size_px: (u32, u32),
    /// 鼠标物理像素坐标；光标不在窗口内时为 `None`。
    pub mouse_pos_px: Option<(f32, f32)>,
    /// 本帧按发生顺序排列的输入事件。
    pub events: Vec<InputEvent>,
}

/// 游戏读取的有序边沿。使用 gfx 时位置为逻辑坐标，单用 core 时为物理坐标。对应 UC-40～42。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameInputEvent {
    /// 实际鼠标边沿。
    PointerButton {
        /// 发生操作的按钮。
        button: MouseButton,
        /// 按下为真，正常松开为假。
        pressed: bool,
        /// 当次操作的位置。缺失、黑边或无效视口为 None。
        pos: Option<Vec2>,
    },
    /// 键盘按下。
    KeyPressed(Key),
    /// 键盘松开。
    KeyReleased(Key),
    /// 取消未完成的键鼠交互，即使当前没有按住也保留此事件。不得视为松开或确认。对应 UC-87。
    CancelHeld,
    /// 指针离窗，取消所有鼠标按住，保留键盘状态。
    PointerGone,
    /// 窗口焦点变化。失焦取消所有按住，恢复不合成按下。
    Focused(bool),
}

/// 后端提交的物理输入。对应 UC-40～42。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    /// 鼠标边沿，位置与帧末悬停相互独立。
    PointerButton {
        /// 发生操作的按钮。
        button: MouseButton,
        /// 按下为真，松开为假。
        pressed: bool,
        /// 事件发生时的物理像素坐标。位置未知时仍可松开。
        pos_px: Option<Vec2>,
    },
    /// 键按下（后端应过滤系统按键重复）。
    KeyPressed(Key),
    /// 键释放。
    KeyReleased(Key),
    /// 清除键鼠按住状态，保留焦点、帧末悬停与此前边沿，不合成释放。对应 UC-87。
    CancelHeld,
    /// 指针离窗，取消所有鼠标按住，保留键盘状态。
    PointerGone,
    /// 窗口焦点变化。失焦取消所有按住，恢复不合成按下。
    Focused(bool),
    /// 窗口请求关闭。
    CloseRequested,
}

/// `App::frame` 的产出，由后端消费。对应 UC-60、UC-62。
///
/// `DrawList` 与音频请求以资源形式存放在 World 中，后端自行读取（避免 core 依赖 gfx / audio）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameOutput {
    /// 是否请求退出程序（见 `AppExit`）。
    pub exit_requested: bool,
}
