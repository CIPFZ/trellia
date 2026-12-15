//! 每个 World 独立的模拟控制。帧准备只消费一次请求（ADR-014）。

/// 已生效的暂停来源。任一为真都会阻止普通模拟（UC-11、UC-71）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PauseReasons {
    /// 调试暂停。
    pub debug: bool,
    /// 栈中存在冻结模拟的场景。
    pub scene: bool,
    /// 开启失焦暂停且窗口当前无焦点。
    pub focus: bool,
}

/// 帧准备时合并请求，场景策略在整批提交后独立发布（UC-10、UC-11、UC-71）。
///
/// ```
/// use trellia_core::{App, FrameInput, SimulationControl, Time};
/// let mut app = App::new();
/// let control = app.world_mut().resources.expect_mut::<SimulationControl>();
/// control.set_debug_paused(true);
/// control.request_step();
/// assert_eq!(control.pending_debug_pause(), Some(true));
/// assert!(!control.is_paused());
/// app.frame(FrameInput::default());
/// let control = app.world().resources.expect::<SimulationControl>();
/// assert!(control.reasons().debug);
/// assert!(!control.step_pending());
/// assert_eq!(app.world().resources.expect::<Time>().ticks_this_frame, 1);
/// ```
#[derive(Debug, Default)]
pub struct SimulationControl {
    reasons: PauseReasons,
    blocks_step: bool,
    pause_on_focus_loss: bool,
    pending_debug: Option<bool>,
    pending_focus_policy: Option<bool>,
    step: bool,
    reset_clock: bool,
    reset_applied: bool,
}

pub(crate) enum Advance {
    Freeze,
    Step,
    Accumulate,
}

impl SimulationControl {
    /// 已生效的原因，不包含下帧才会处理的请求（UC-11）。
    #[must_use]
    pub fn reasons(&self) -> PauseReasons {
        self.reasons
    }

    /// 是否冻结普通模拟。零倍速不会设置暂停原因（UC-11）。
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.reasons.debug || self.reasons.scene || self.reasons.focus
    }

    /// 请求设置调试暂停。同一批最后一次设置生效（UC-71）。
    pub fn set_debug_paused(&mut self, paused: bool) {
        self.pending_debug = Some(paused);
    }

    /// 尚未处理的调试暂停请求（UC-71）。
    #[must_use]
    pub fn pending_debug_pause(&self) -> Option<bool> {
        self.pending_debug
    }

    /// 请求开启或关闭失焦自动暂停，默认关闭。输入取消始终生效（UC-11、UC-41）。
    pub fn set_pause_on_focus_loss(&mut self, enabled: bool) {
        self.pending_focus_policy = Some(enabled);
    }

    /// 尚未处理的失焦策略请求（UC-11、UC-71）。
    #[must_use]
    pub fn pending_focus_policy(&self) -> Option<bool> {
        self.pending_focus_policy
    }

    /// 宿主确认时钟中断后，下一次帧准备跳过普通累加，保留真实间隔和余量。
    /// 重复请求合并，暂停或单步也会消费它。纯模拟不消费（UC-10、UC-11）。
    pub fn request_clock_reset(&mut self) {
        self.reset_clock = true;
    }

    /// 最近一次外帧准备是否消费了时钟中断请求。模拟之外的阅读或动画时钟据此在同一外帧
    /// 跳过普通累加（ADR-031，UC-11）。纯模拟不改变该记录。
    #[must_use]
    pub fn clock_reset_applied(&self) -> bool {
        self.reset_applied
    }

    /// 请求一次调试单步。合并重复请求，拒绝后也不会保留（UC-71）。
    pub fn request_step(&mut self) {
        self.step = true;
    }

    /// 是否有尚未裁决的单步（UC-71）。
    #[must_use]
    pub fn step_pending(&self) -> bool {
        self.step
    }

    /// 当前已生效的状态是否允许调试单步。下帧会按新输入和请求重新裁决（UC-71）。
    #[must_use]
    pub fn can_step(&self) -> bool {
        self.reasons.debug && !self.reasons.scene && !self.reasons.focus && !self.blocks_step
    }

    /// 场景插件专用。一次发布最终栈的冻结与单步阻挡结果（UC-61、UC-71）。
    pub fn set_scene_policy(&mut self, freezes: bool, blocks_step: bool) {
        self.reasons.scene = freezes;
        self.blocks_step = blocks_step;
    }

    pub(crate) fn prepare(&mut self, focused: bool, lost_focus: bool) -> Advance {
        // 上帧末退出菜单时，上一段 dt 已经丢弃。只在本次准备解除暂停时再丢弃。
        let was_paused = self.is_paused();
        if let Some(debug) = self.pending_debug.take() {
            self.reasons.debug = debug;
        }
        if let Some(enabled) = self.pending_focus_policy.take() {
            self.pause_on_focus_loss = enabled;
        }
        self.reasons.focus = self.pause_on_focus_loss && !focused;
        let reset = std::mem::take(&mut self.reset_clock);
        self.reset_applied = reset;
        let step = std::mem::take(&mut self.step);
        if self.pause_on_focus_loss && lost_focus {
            // 即使帧末已恢复焦点，本帧也跨越了失焦区间。
            Advance::Freeze
        } else if step && self.can_step() {
            Advance::Step
        } else if self.is_paused() || was_paused || reset {
            Advance::Freeze
        } else {
            Advance::Accumulate
        }
    }
}
