# trellia-scene

管理场景栈、生命周期、[实体归属与自动清理](../../docs/scene-entities.md)、UI 回调、[中文长文本与分页](../../docs/ui/reader.md)和双后端共享的输入分流。

```rust
use trellia_core::{App, World};
use trellia_scene::{Scene, SceneCommands, ScenePlugin};

struct Battle;
impl Scene for Battle {
    fn name(&self) -> &'static str { "Battle" }
    fn update(&mut self, world: &mut World) {
        // 当帧全部普通 PostUpdate 结束后按入队顺序提交
        world.resources.expect_mut::<SceneCommands>().push(Pause);
    }
}
struct Pause; // 默认 blocks_update_below = true，blocks_draw_below = false
impl Scene for Pause {
    fn name(&self) -> &'static str { "Pause" }
    fn freezes_simulation(&self) -> bool { true }
}

let mut app = App::new();
app.add_plugin(ScenePlugin::new(Battle));
```

[用法与边界](../../docs/crates/trellia-scene.md) · [迁移说明](../../docs/engine-stage-1-migration.md)

`trellia_scene::ui` 提供局部主题、按钮、开关、滑杆与确认框。见[组合方式](../../docs/crates/trellia-scene.md#主题控件和确认框)。运行 `cargo run -p hello_window --example ui_controls` 试用。
