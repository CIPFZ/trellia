# trellia-egui

通过 eframe 和 Glow 创建窗口，负责绘制、纹理检查、输入分流与音频交付。

```rust,no_run
use trellia_core::{App};
use trellia_gfx::GfxPlugin;
use trellia_egui::{run, RepaintPolicy, RunConfig};

fn main() -> anyhow::Result<()> {
    let cfg = RunConfig { title: "demo".into(), ..RunConfig::default() };
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(cfg.logical_size)); // run 前必须已安装，清空顺序由 BeginRender 保证
    app.insert_resource(RepaintPolicy::WhenFrozen); // 可选，默认持续刷新
    run(app, cfg)
}
```

[用法与边界](../../docs/crates/trellia-egui.md) · [迁移说明](../../docs/engine-stage-1-migration.md)

同一窗口切换图片表或显式替换图片时，按来源和版本重新请求变化的纹理。图像有效性仍逐遍检查。参见 [ADR-032](../../docs/decisions/ADR-032-draw-and-image-lifetime.md)。

根窗口明确最小化或完全遮挡时，两种重绘策略都会隔离积压操作及首次恢复批次。游戏收到 `CancelHeld` 时应放弃未完成的交互。若在别处松开按键，恢复后可能需要再按一次。详见 [ADR-049](../../docs/decisions/ADR-049-window-input-cancellation.md)。
