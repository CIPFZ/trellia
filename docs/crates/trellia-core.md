# trellia-core 使用指南

[最小示例](../../crates/trellia-core/README.md) · [全部模块](../../README.md#模块)

默认 60 Hz，每帧最多五步。`Time.time_scale` 在 0～4 间生效。零倍速不授权单步。`SimulationControl` 在帧准备时合并调试、场景和可选的失焦暂停。`step_ticks` 驱动纯模拟，不会消耗调试请求。

固定步内只读整数 tick 和种子随机流。每帧只取一次 `Input::events()`，按事件位置及顺序转换成命令，跨零步保存。用 `mouse_pos` 表达悬停。

固定步事实用 `register_tick` 注册，只在 FixedUpdate 中 `emit_tick`。后续系统读 `this_tick`，Update 至 CollectStats 读 `frame_batch`。纯模拟用 `step_ticks_with` 逐步观察。旧 `register` 注册的两页队列独立，`drain` 会取走其他读者的数据。

```rust
use trellia_core::{App, FrameInput, SimulationControl, Time};

let mut app = App::new();
let control = app.world_mut().resources.expect_mut::<SimulationControl>();
control.set_debug_paused(true);
control.request_step();
app.frame(FrameInput::default());
assert_eq!(app.world().resources.expect::<Time>().ticks_this_frame, 1);
```
