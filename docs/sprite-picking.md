# 2D 精灵点选与悬停

普通 ECS 精灵可以按最近一次绘制的顺序响应指针。运行 `cargo run --locked -p sprites --example sprites -- --count 2 --still --mute`，把指针移到左侧行者上，看到青色外框后单击，再移向右侧。金线留在左侧，青框移到右侧。单击空白清除金线。空格切换停走，F2 翻转，Esc 暂停或恢复。窗口缩放后点击黑边不改变选中状态。

`--still` 只停住位移，动画和点击圆环照常推进。`--mute` 关闭点击音效请求，窗口后端仍会尝试打开默认输出。原有千精灵演示可用 `cargo run --locked --release --example sprites -- --count 1000`。

## 接入

在已有 `GfxPlugin` 的应用中添加一次 `SpritePickingPlugin`。下例使用已经载入的图集，在每帧 Update 里记录悬停和本帧所有有效左键按下。也可以在场景的 `update` 中处理，方便暂停时阻断下层交互。

```rust
use trellia::prelude::*;

#[derive(Default)]
struct Pointer {
    hover: Option<SpriteHit>,
    presses: Vec<Option<SpriteHit>>,
}

fn install(app: &mut App, atlas: Handle<Atlas>) {
    app.add_plugin(SpritePickingPlugin)
        .insert_resource(Pointer::default())
        .add_system(Stage::Update, pointer);
    let at = Transform2D::new(Vec2::new(320.0, 480.0));
    app.world_mut().spawn((at, Sprite::new(atlas), Pickable));
}

fn pointer(world: &mut World) {
    let hover = hovered_sprite(world);
    let presses = world.resources.expect::<Input>().presses(MouseButton::Left)
        .map(|point| pick_sprite(world, point))
        .collect();
    *world.resources.expect_mut::<Pointer>() = Pointer { hover, presses };
}
```

每次按下使用各自的逻辑坐标，按顺序保留。没有按下时列表为空，按到空白则记录一个 `None`。示例用每次命中的 `entity` 更新选中项，最后一次有效按下决定最终状态。避免用帧末鼠标位置推断先前的点击。

## 查询边界

- 首次绘制前两个查询都返回 `None`。Update 使用上次绘制的插值位置、帧尺寸、锚点、正缩放和翻转。最上层由图层、纵向排序键和提交顺序共同决定。未标记的装饰、手写绘制命令和仿射图片不参与。矩形包含左边和上边，排除右边和下边。透明像素仍可点中。
- `SpriteHit::frame_px` 是原始帧内连续坐标，原点为该帧左上角。宽 64 的帧放大两倍，距绘制左边 20 个逻辑像素处的 x 是 10，翻转后是 54。翻转后的最左边对应 64，取像素下标时要限制到 0 至 63。
- 窗口和 `HeadlessRunner::frame_ui` 使用相同的 [UI 分流](decisions/ADR-012-ordered-input.md)。控件、浮层、UI 按住、布局未稳定时，`hovered_sprite` 抑制相应悬停，`Input.mouse_pos` 保留原语义。离窗、失焦或 `CancelHeld` 当帧也无悬停。取消不产生按下，保留此前已经接收的边沿。按释放确认的手势要另按顺序处理 `Input::events()`。
- `pick_sprite` 只检测给定的逻辑点，独立于 UI 和鼠标焦点。手工注入 `frame_with` 时传入已经分流的游戏输入。要复测 UI 归属，用 `frame_ui` 先建立布局，再发送原始输入。
- 实体已销毁、编号被复用、移除标记或变换、隐藏、帧失效时，查询会跳过该对象。场景专属对象用 [SceneOwner](scene-entities.md) 创建。普通创建的常驻对象、被暂停场景保留的精灵仍可参与。跨帧保存选择时，使用完整 `Entity` 并在操作前检查其有效性。

命中依赖绘制插值。需要影响模拟时，在 Update 把命中转换成应用命令，记录目标 tick、稳定对象标识和必要参数，按序投递给固定步。回放使用记录的命令，避免随新帧率重新点选。[设计与成本](decisions/ADR-059-sprite-picking.md) · [示例源码](../examples/sprites/src/lib.rs)
