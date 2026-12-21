# trellia-scene 使用指南

[最小示例](../../crates/trellia-scene/README.md) · [场景实体归属与自动清理](../scene-entities.md) · [中文长文本与分页](../ui/reader.md) · [全部模块](../../README.md#模块)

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

## 主题、控件和确认框

在 `Scene::ui` 或 `UiHooks` 里使用 `trellia_scene::ui`。门面也导出 `trellia::ui`。在场景中保存值及 `ConfirmDialog::new("reset")`，每遍构建界面时调用下例。

```rust
use trellia_scene::{egui, ui::{self, ConfirmDialog, Theme}};

fn panel(ctx: &egui::Context, level: &mut f32, reset: &mut ConfirmDialog) {
    let theme = Theme::light().scaled(1.25);
    egui::Area::new(egui::Id::new("settings")).show(ctx, |panel| {
        theme.apply(panel);
        ui::slider(panel, level, 0.0..=1.0);
        let button = ui::primary(panel, "重置");
        if button.clicked() { reset.open(&button); }
    });
    if reset.show(ctx, &theme, "重置？", "将恢复初始值。", "取消", "重置") == Some(true) {
        *level = 0.5;
    }
}
```

- `Theme::dark()` 和 `light()` 的颜色字段可改。用 `ui.scope` 限定样式。倍率限于 0.75～2，非有限值按 1 处理。窄窗可用 `horizontal_wrapped` 和 `ScrollArea::vertical`，见[可运行示例](../../examples/hello_window/examples/ui_controls.rs)。
- 主次按钮、开关与滑杆返回 `egui::Response`。用 `add_enabled_ui` 禁用。Tab / Shift-Tab 移动焦点，Enter / 空格激活按钮或开关，左右键调整滑杆。
- 同一视口一次打开一个确认框，保持触发按钮的 ID 稳定，关闭后继续调用 `show` 以归还焦点。仅 `Some(true)` 允许提交。[交互边界与回归](../decisions/ADR-054-scene-ui.md)。
