//! 根窗口的重绘请求和仅运行 logic 的中断确认（ADR-025）。
use crate::{AudioQueue, TexturePreflight, WindowStatus};
use trellia_core::{AppExit, SimulationControl, World};
use trellia_scene::{EguiInput, SceneCommands};

/// 可选窗口资源。缺省时持续重绘，只有显式选择后才允许冻结等待（UC-11、UC-20）。
///
/// 使用 `WhenFrozen` 时，动画、定时器和自定义 UI 待办的所有者须在每遍重新请求
/// 仍需要的刷新。只在首遍申请的回调可能因后续重排而过期。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RepaintPolicy {
    /// 兼容默认行为，窗口持续请求刷新。
    #[default]
    Continuous,
    /// 模拟已冻结且没有待办时等待框架事件或 UI 期限。明确隐藏中断后的首帧跳过普通累加。
    WhenFrozen,
}

fn opted_in(world: &World) -> bool {
    world.resources.get::<RepaintPolicy>() == Some(&RepaintPolicy::WhenFrozen)
}

#[derive(Default)]
pub(super) struct WindowRepaint {
    hidden_logic: bool,
    interrupted: bool,
    pub closing: bool,
}

impl WindowRepaint {
    pub fn begin_input(&mut self) {
        // 下一轮根输入到达时，上轮未被 UI 撤销的候选才是 logic-only。
        self.interrupted |= std::mem::take(&mut self.hidden_logic);
    }

    pub fn logic(&mut self, world: &World, ctx: &egui::Context) {
        if ctx.viewport_id() == egui::ViewportId::ROOT && opted_in(world) {
            self.hidden_logic = ctx.input(|i| i.raw.viewport().visible() == Some(false));
        }
    }

    pub fn root_ui(&mut self) {
        // 可见的子视口可能让隐藏根仍然运行 UI。
        self.hidden_logic = false;
    }

    pub fn before_game(&mut self, world: &mut World) {
        if std::mem::take(&mut self.interrupted) && opted_in(world) {
            world
                .resources
                .expect_mut::<SimulationControl>()
                .request_clock_reset();
        }
    }
}

// 每遍检查，不取走任何业务请求。已有的 egui 期限由原提交者维护。
pub(super) fn schedule(world: &World, ctx: &egui::Context, shown_title: &str) {
    if !opted_in(world) || needs_frame(world, ctx, shown_title) {
        ctx.request_repaint();
    }
}

fn needs_frame(world: &World, ctx: &egui::Context, shown_title: &str) -> bool {
    let r = &world.resources;
    let control = r.expect::<SimulationControl>();
    !control.is_paused()
        || control.pending_debug_pause().is_some()
        || control.step_pending()
        || control.pending_focus_policy().is_some()
        || r.expect::<AppExit>().requested
        || world.commands.has_pending()
        || SceneCommands::pending_in(world)
        || TexturePreflight::pending(world)
        || r.get::<AudioQueue>().is_some_and(|q| !q.peek().is_empty())
        || r.get::<WindowStatus>()
            .is_some_and(|s| s.title != shown_title)
        || ctx.plugin::<EguiInput>().lock().has_deferred_move()
}
