# trellia 使用指南

[最小示例](../../crates/trellia/README.md) · [全部模块](../../README.md#模块)

默认启用 `egui` 与 `devtools`。关掉默认功能后仍可使用 headless，scene 和 headless 仍有 egui 类型。纯规则 crate 直接依赖 trellia-core。

先准备资产和 gfx，再装载业务与场景。帧边界由插件独占，普通同阶段系统按注册顺序执行。面板可选。使用 `trellia::gfx` 导入只读定义，使用 `trellia::egui_backend` 导入预检和重绘策略。

窗口走 `run_egui`，启动失败应上报错误。无窗口跑同一模拟用 `run_headless`。

```rust
use trellia::prelude::*;

let mut runner = trellia::run_headless(App::new());
runner.frames(3);
assert_eq!(runner.app().world().resources.expect::<Time>().fixed_tick, 3);
```
