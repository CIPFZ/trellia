# trellia-gfx

处理视口、排序绘制、图集与固定步动画，设备对象由窗口后端持有。

```rust
use trellia_core::{App, Stage, World, Vec2};
use trellia_gfx::{Color, DrawList, GfxPlugin, Layer, Rect};

fn draw_placeholder(world: &mut World) {
    let list = world.resources.expect_mut::<DrawList>();
    let body = Rect::from_center_size(Vec2::new(640.0, 400.0), Vec2::new(60.0, 80.0));
    list.rect(Layer::WORLD, body, Color::from_hex(0x8E44AD));
    list.text(Layer::WORLD, body.min, "W", 24.0, Color::WHITE);
}

let mut app = App::new();
app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
    .add_system(Stage::Render, draw_placeholder);
```

[用法与边界](../../docs/crates/trellia-gfx.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
