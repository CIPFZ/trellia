# 场景实体归属与自动清理

用 `SceneOwner` 创建只在某一次场景停留期间存在的实体。切换时，引擎让旧场景完成 `on_exit`，再清理它的实体。要跨场景保留的实体继续用 `world.spawn` 或 `world.commands.spawn`，即使在场景回调中调用也会保留。

## 创建实体

以下示例创建发射器，在遍历中只为本层的发射器延迟创建脉冲。覆盖层退出时，恢复的下层看不到覆盖层的发射器和脉冲。

```rust
use trellia::prelude::*;

struct Panel;
struct Emitter(SceneOwner);
struct Pulse;

impl Scene for Panel {
    fn name(&self) -> &'static str { "Panel" }

    fn on_enter(&mut self, world: &mut World) {
        let Some(owner) = SceneOwner::current(world) else { return };
        let Some(_id) = owner.spawn(world, (Emitter(owner.clone()),)) else { return };
        for emitter in world.entities.query::<&Emitter>().iter() {
            if emitter.0 == owner {
                owner.defer(&mut world.commands, (Pulse,));
            }
        }
    }
}
```

- `SceneOwner::current(world)` 取实际执行回调的场景实例。暂停、恢复、退出、固定步、更新、绘制和 UI 都按本层取值。多个同名场景各有独立凭据。
- 普通系统里 `current` 返回 `None`。需要当前栈顶时用 `world.resources.expect::<SceneStack>().top_owner()`。未入栈或栈已空时返回 `None`。创建者可能被覆盖时，先保存它的 `SceneOwner`，不要在稍后生成实体时重新猜测栈顶。
- 立即创建返回 `Option<Entity>`，实例已退出或传入其他 World 时返回 `None`。延迟创建仍按原队列顺序，在应用时才检查归属，凭据无效就跳过。遍历中分别借用 `world.entities` 和 `world.commands`。
- 归属只控制退出时的清理。普通 ECS 查询仍可读到所有层。上例把凭据存进 `Emitter`，用于筛选本层的发射器。单独把 `SceneOwner` 存为组件不会建立归属。

## 切换时点

| 操作 | 实体的变化 |
|---|---|
| Push | 下层暂停并保留其实体，已有凭据继续有效。 |
| Pop | 清理退出层后，调用下层 `on_resume`。 |
| Replace | 清理栈顶后，调用新实例 `on_enter`。下层不恢复。 |
| Clear | 从栈顶逐层执行退出回调和清理，下一层退出时看不到上层残留。 |
| 准备、失败、取消 | [资源清单](scene-assets.md)尚未提交替换时，原场景及实体保留。 |

`on_exit` 可以读取和提前销毁已有实体。回调内为退出实例立即创建的实体也会清理。仍在排队、属于退出实例的延迟创建在轮到时跳过。回调不会提前看到本批延迟变更。用 `ScenePlugin` 和 `SceneCommands` 驱动生命周期，直接移植或替换整份场景栈、资源表或 ECS 存储会绕过这些约定。

## 试用和回退

运行 `cargo run --locked -p hello_window --example scene_transition -- --mute`，按[演练步骤](../examples/hello_window/README.md#场景切换)观察切换前后的实体数。退出只处理实体。共享图片、动画、音频缓存和全局资源继续保留，停止播放等行为由应用决定。

可以逐类迁移。回退时改回普通创建，恢复自行记录完整 `Entity` 和手动销毁的逻辑，仍需处理尚未提交的创建请求。无需修改存档、清单或插件顺序。实现取舍与无窗口验证见 [ADR-058](decisions/ADR-058-scene-entities.md)。
