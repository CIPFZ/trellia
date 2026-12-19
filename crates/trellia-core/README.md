# trellia-core

固定步模拟、输入、事件和 ECS。游戏规则层只需依赖本模块。

```rust
use trellia_core::{App, Plugin, Stage, Timer, Transform2D, Vec2, World};

struct Spawner(Timer);

fn spawn_system(world: &mut World) {
    if world.resources.expect_mut::<Spawner>().0.tick() {
        // 遍历中创建 / 销毁一律走 commands（UC-04），tick 末统一应用
        world.commands.spawn((Transform2D::new(Vec2::new(1300.0, 400.0)),));
    }
}

struct GamePlugin;
impl Plugin for GamePlugin {
    fn name(&self) -> &'static str { "GamePlugin" }
    fn build(&self, app: &mut App) {
        app.insert_resource(Spawner(Timer::repeating(600)))
            .add_system(Stage::FixedUpdate, spawn_system);
    }
}

let mut app = App::new();
app.add_plugin(GamePlugin);
app.step_ticks(600);
assert_eq!(app.world().entity_count(), 1);
```

收到 `GameInputEvent::CancelHeld` 时，结束拖动、蓄力等未完成交互，不触发确认。通过 `Input::events()` 按序读取，多个固定步共享当帧快照。

[用法与边界](../../docs/crates/trellia-core.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
