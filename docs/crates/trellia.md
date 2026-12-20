# trellia 使用指南

[最小示例](../../crates/trellia/README.md) · [中文长文本与分页](../ui/reader.md) · [全部模块](../../README.md#模块)

默认启用 `egui` 与 `devtools`。关掉默认功能后仍可使用 headless，scene 和 headless 仍有 egui 类型。纯规则 crate 直接依赖 trellia-core。

单章叙事可启用 `story` 功能并使用 `trellia::story::{Chapter, Session, Snapshot}`。它与窗口和调试功能独立。`prelude::Snapshot` 仍为无头组件的快照 trait。纯文字程序可直接依赖 [trellia-story](trellia-story.md)。

在工作区运行 `cargo run --locked -p hello_window --features story --example dialogue -- --story` 试读内置短篇。省略最后的 `-- --story` 仍启动原固定示例。

先准备资产和 gfx，再装载业务与场景。帧边界由插件独占，普通同阶段系统按注册顺序执行。面板可选。使用 `trellia::gfx` 导入只读定义，使用 `trellia::egui_backend` 导入预检和重绘策略。

窗口走 `run_egui`，启动失败应上报错误。无窗口跑同一模拟用 `run_headless`。

```rust
use trellia::prelude::*;

let mut runner = trellia::run_headless(App::new());
runner.frames(3);
assert_eq!(runner.app().world().resources.expect::<Time>().fixed_tick, 3);
```

## 可取消的场景切换

要把序列帧动画和音频一起交给新场景，请使用[场景资源清单](../scene-assets.md)。下面的原入口只准备图片和图集。

按顺序安装 `AssetsPlugin`、`GfxPlugin` 和 `ScenePlugin`。在当前场景运行期间，用同一资产根创建一个 `trellia::transition::SceneTransition` 并跨帧保留。用法见[完整示例](../../examples/hello_window/examples/scene_transition.rs)。

```rust,no_run
use trellia::{prelude::*, transition::{SceneTransition, Status}};

fn prepare(server: &AssetServer, next: impl Scene) -> std::io::Result<SceneTransition> {
    let mut t = SceneTransition::new(server, Default::default())?;
    t.request(next, &["demo/placeholder_8x8.png"], &["demo/walker.atlas.ron"]);
    Ok(t)
}

fn advance(t: &mut SceneTransition, w: &mut World, side: Option<usize>, confirm: bool) -> bool {
    if t.status() == Status::Ready && confirm {
        return t.commit(w, side);
    }
    t.pump(w, side);
    false
}
```

- 在准备期调用 `request`。图集 RON 同步读取，关联 PNG 自动入队。每帧在固定更新之外调用 `pump`。按需重绘时，加载中和有按钮请求时都需申请下一帧。用 `progress()` 读取已经通过的项数和总数，独立图片和图集分别去重，隐式依赖不另计。
- 窗口取当前 `TextureLimits.effective_max_side`，未知传 `None`。在最后一个 PostUpdate 系统处理已就绪候选的确认，传入当时的限制。场景回调中栈暂不可见。返回 true 表示替换已入队，不能撤回。保持该边界独占，直到帧末替换完成。回放记录确认边界，避免固定步读取进度。
- 准备中、就绪或失败时用 `cancel()` 返回，或直接请求另一目标。`Failed` 时查看 `error()`，修复未登记的文件或恢复上限后 `retry()`。若外部操作改变当前场景，取消原请求。已登记项仍保留，缓存冲突请重建配套表并重新取得句柄，或重启。
- 无需准备阶段时，沿用同步加载与 `SceneCommands::replace`。详见 [ADR-055](../decisions/ADR-055-scene-transition.md)。
