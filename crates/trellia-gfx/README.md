# trellia-gfx

处理视口、排序绘制、图集与固定步动画，设备对象由窗口后端持有。

```rust
use trellia_core::{App, Stage, World, Vec2};
use trellia_gfx::{AffineQuad, Color, DrawList, GfxPlugin, Layer, Rect};

fn draw_placeholder(world: &mut World) {
    let list = world.resources.expect_mut::<DrawList>();
    let body = Rect::from_center_size(Vec2::new(640.0, 400.0), Vec2::new(60.0, 80.0));
    list.rect(Layer::WORLD, body, Color::from_hex(0x8E44AD));
    list.text(Layer::WORLD, body.min, "W", 24.0, Color::WHITE);
}

let mut app = App::new();
app.add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
    .add_system(Stage::Render, draw_placeholder);


let quad = AffineQuad {
    origin: Vec2::new(100., 60.),
    u: Vec2::new(8., 3.),
    v: Vec2::new(-6., 4.),
};
assert_eq!(quad.corners()[3], Vec2::new(102., 67.));
```

[用法与边界](../../docs/crates/trellia-gfx.md) · [精灵点选与悬停](../../docs/sprite-picking.md) · [迁移说明](../../docs/engine-stage-1-migration.md)

## 仿射图片

用 `list.affine(layer, root_y, image, src_px, quad, tint)` 提交一张图。像素源矩形可直接取 `AtlasFrame::src_px`。与普通精灵共用排序和连续纹理批。角色按部件遮挡顺序连续提交，所有部件共用同一层和根部纵坐标。

将归一化锚点 `(x, y)` 对准关节 P，取 `origin = P - u*x - v*y`。绕中心水平镜像时原点加 u，再将 u 取反。上下镜像同理。无需翻转 UV。下游穷举匹配迁移见 [ADR-029](../../docs/decisions/ADR-029-affine-quads.md)。

运行 `cargo run --release --example affine_demo`。1–4 选择变换、关节、交错和立绘，0 恢复自动切换，空格暂停或继续。追加 `-- --capture` 保存七个固定姿态至 `target/affine-demo/normal-*.ppm` 并退出。追加 `-- --capture --wide` 改用宽窗和每点两像素的 egui 缩放，输出 `wide-*.ppm`。再次运行会覆盖同名文件。

同层同深度按提交顺序绘制，重复读取及追加命令仍保序。列表连续低占用时会归还大帧多占的容量，详见 [ADR-032](../../docs/decisions/ADR-032-draw-and-image-lifetime.md)。

## 准备期预加载

运行 `cargo run -p trellia-gfx --example preload`。[无窗口示例](examples/preload.rs)使用现有 demo 资源，单线程在后台读取和解码 PNG，主线程按预算登记图片。

通过 `trellia::gfx::preload::ImagePreloader` 调用 `request` 或 `request_atlas`。主线程每帧调用一次 `pump`，直至 `progress().pending` 为零。检查每条结果，失败可重试或保留旧组。图集绑定和首次纹理提交另计，详见[使用指南](../../docs/crates/trellia-gfx.md)。
