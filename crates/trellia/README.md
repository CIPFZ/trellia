# trellia

统一导出各模块，提供 prelude、窗口和无窗口运行入口。用 [transition](../../docs/crates/trellia.md#可取消的场景切换) 准备图片和图集，或用[场景资源清单](../../docs/scene-assets.md)一起准备动画和音频，确认后在帧末替换场景。

可选功能 `story` 导出 `trellia::story`，默认关闭。章节、会话和快照请从该路径导入。

```rust,no_run
use trellia::prelude::*;

fn main() -> anyhow::Result<()> {
    let cfg = trellia::RunConfig::default();
    let mut app = App::new();
    app.add_plugin(AssetsPlugin { root: cfg.asset_root.clone() })
        .add_plugin(GfxPlugin::new(cfg.logical_size))
        .add_plugin(AudioPlugin);
    trellia::run_egui(app, cfg)          // 或 trellia::run_headless(app) 做无窗口测试
}
```

[用法与边界](../../docs/crates/trellia.md) · [中文分页阅读器](../../docs/ui/reader.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
