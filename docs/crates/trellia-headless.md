# trellia-headless 使用指南

[最小示例](../../crates/trellia-headless/README.md) · [全部模块](../../README.md#模块)

`frame()` 默认输入 1/60 秒。`click` 用逻辑坐标，`press_key` 和它都直达游戏。`frame_with` 使用物理像素事件。验证真实控件用 `frame_ui(raw, dt)`，坐标单位为 egui 点。两条路径共用按 dt 推进的虚拟时钟。

先空帧建立布局，再跨帧按下、移动与释放。UI 重排只推进一次 App。混合入口失焦或离窗会取消旧捕获。调用 `take_audio_log` 取走累计请求，长测中定期清空。

`snapshot` 只包含登记的组件，按登记顺序与实体顺序写入。请额外核对业务资源、随机进度和待处理命令。

```rust
use trellia_core::{App, FrameInput, Time};
use trellia_headless::HeadlessRunner;

let mut runner = HeadlessRunner::new(App::new());
runner.frame_with(FrameInput::default());
let clock = runner.app().world().resources.expect::<Time>();
assert_eq!(clock.ticks_this_frame, 0);
```
