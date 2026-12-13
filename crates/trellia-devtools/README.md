# trellia-devtools

提供 F1 调试面板、帧统计和调试绘制。关闭门面 devtools 功能可移除面板。

```rust
use trellia_core::{App, Vec2, World};
use trellia_devtools::{DebugDraw, DevtoolsPlugin};
use trellia_gfx::{Color, GfxPlugin, Rect};

fn hitboxes(world: &mut World) {
    let dbg = world.resources.expect_mut::<DebugDraw>(); // 关闭时为空操作
    dbg.rect(Rect::from_min_size(Vec2::new(100.0, 350.0), Vec2::new(100.0, 100.0)), Color::WHITE);
}

let mut app = App::new();
app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
    .add_plugin(DevtoolsPlugin::default())                 // toggle_key = F1
    .add_system(trellia_core::Stage::Update, hitboxes);
```

[用法与边界](../../docs/crates/trellia-devtools.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
