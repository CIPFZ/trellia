# trellia-devtools 使用指南

[最小示例](../../crates/trellia-devtools/README.md) · [全部模块](../../README.md#模块)

面板区分待处理请求和已生效原因。`Time.time_scale` 调节速率。暂停由 `SimulationControl` 管理，恢复只解除调试自身的原因。只有调试暂停且无场景冻结、失焦或阻挡更新的覆盖层，才允许单步。请求拒绝后也会清除。

FinishDraw 在普通 Render 后追加调试形状，CollectStats 统计最终命令和 `ticks_this_frame`。`fixed_tick` 还包括帧外纯模拟。面板打开时持续请求刷新，测量静态等待前请先关闭。

```rust
use trellia_core::{App, SimulationControl};

let mut app = App::new();
let control = app.world_mut().resources.expect_mut::<SimulationControl>();
control.set_debug_paused(true);
assert_eq!(control.pending_debug_pause(), Some(true));
control.request_step();
assert!(control.step_pending());
```
