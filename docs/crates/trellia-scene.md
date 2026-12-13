# trellia-scene 使用指南

[最小示例](../../crates/trellia-scene/README.md) · [全部模块](../../README.md#模块)

默认阻挡下层更新，允许下层绘制，不冻结全局模拟。菜单要冻结动画和战斗时显式声明 `freezes_simulation`。任一层冻结即生效。恢复菜单不能解除调试暂停。

启动单独提交，普通帧在全部 PostUpdate 后提交一批 `SceneCommands`。生命周期内新增命令等下一批，UI 发起的命令等下一帧。场景方法执行期间栈会临时移出，查询栈应使用普通系统。

`EguiInput` 按事件位置分流，松开跟随原按下归属。失焦取消全部按住，离窗只取消指针。

```rust
use trellia_core::{App, FrameInput, SimulationControl};
use trellia_scene::{Scene, ScenePlugin};

struct Menu;
impl Scene for Menu {
    fn name(&self) -> &'static str { "Menu" }
    fn freezes_simulation(&self) -> bool { true }
}
let mut app = App::new();
app.add_plugin(ScenePlugin::new(Menu));
app.frame(FrameInput::default());
assert!(app.world().resources.expect::<SimulationControl>().reasons().scene);
```
