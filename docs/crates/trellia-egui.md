# trellia-egui 使用指南

[最小示例](../../crates/trellia-egui/README.md) · [全部模块](../../README.md#模块)

安装与 RunConfig 逻辑尺寸相同的 GfxPlugin。默认持续重绘并请求垂直同步。`WhenFrozen` 只在明确冻结且无待办时等待。每遍 UI 为平滑动画申请重绘，定时动画按绝对期限剩余时间续约。只有明确隐藏且仅运行 logic 的间隔触发一次时钟重置。

首帧前、能力变化或请求重选后，用 `TexturePreflight` 对已准备的整组调用 `TextureLimits::check`。真实上限未知时使用框架有效值。必需项错误中止推进，可选组整体回退，独立坏图显示交叉占位。查 `TextureDiagnostics` 定位问题。提交给 egui 不保证 GPU 已完成上传。

首帧或尺寸、缩放变化帧先建立 UI 布局。`RunConfig.font_path` 可提供有授权的回退字体，打开窗口前在独立线程解析一次，不可读或无法解析时 `run` 返回可下转的 `FontIssue`（[ADR-032](../decisions/ADR-032-unicode-segmentation-and-font-preflight.md)）。

`RodioBackend` 只打开系统默认输出，缓冲区由系统决定，跟随系统路由切换，不自行改用其他设备。打开失败的日志含错误类型和请求配置，不含设备名。流失效后在后台有限退避重建，用尽后窗口重新获得焦点、恢复可见或收到 `retry_output()` 时再试。冻结窗口按重试期限唤醒，见 [ADR-028](../decisions/ADR-028-audio-output-device.md)。

```rust
use trellia_core::App;
use trellia_egui::{RepaintPolicy, TextureLimits};

let mut app = App::new();
app.insert_resource(RepaintPolicy::WhenFrozen);
assert!(app.world().resources.get::<TextureLimits>().is_none());
```
