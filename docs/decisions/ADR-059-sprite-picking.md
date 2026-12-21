# ADR-059 按精灵提交记录查询点选与悬停

2026-12-21 · 已采纳 · UC-20、21、22、24、26、40、42、60、74、87

## 背景与选择

[SPEC §6.3–6.4](../../SPEC.md#63-drawlist) 定义了绘制顺序、锚点和插值，[§4.9](../../SPEC.md#49-input-与帧-io) 保留每次按下位置，尚未规定如何确定指针指向的实体。直接在 Update 从当前组件重算时，固定步可能已经改变位置和动画帧。向所有绘制命令加入实体字段会增加常规命令的成本，且手工命令没有对应实体。GPU 读回也不适用于无窗口测试。

采用 [SpritePickingPlugin 和 Pickable 标记](../sprite-picking.md)，两者共同启用。保留原 Sprite、DrawCmd、FrameInput 和输入事件的构造方式。无新依赖，无需窗口特性。

## 提交记录

- Gfx 在原 ECS 提交路径中读取刚写入的精灵命令，为带标记的有效矩形保留完整 Entity、目标矩形、源帧尺寸、水平翻转和排序键。复用 DrawList 的比较函数，按 layer、sort_y 的浮点全序和 seq 排列命中记录。手工命令不影响这些记录之间的相对顺序。在精灵系统结束时完成独立排序，直调 App::frame 也能查询，无需等待后端读取或改动 DrawCmd。
- 在 Update 读取上次提交，BeginRender 清空旧表。Render 期间列表正在重建。查询仅适用于同一 World，禁止在 World 之间移植绘制列表或实体存储。这里的绘制指逻辑命令提交，不检测 GPU 是否成功显示、像素透明度或纹理替代结果。
- 逆序检索，点落入矩形后再查完整实体及其当前组件和有效图集帧。仍可参与时用原记录映射帧内坐标。场景切换复用 [ADR-058](ADR-058-scene-entities.md) 的生命周期规则。无自动场景过滤，不改变遮挡、动画或暂停策略。
- 未启用时沿用原 ECS 查询，无每精灵标记判断、记录分配、额外排序或 UI 悬停命中测试。保留空向量和每帧常数次检查。启用时若有 k 个参与者，额外记录 O(k)，排序最坏 O(k log k)，单次查询最坏 O(k)。记录和命令分别按 [ADR-032](ADR-032-draw-and-image-lifetime.md) 的持续低占用规则收缩。

## 输入与回放

两个后端仅在首遍用 EguiInput::blocks_hover 复用 [ADR-012](ADR-012-ordered-input.md) 的命中规则。通过 SpritePickingPlugin::prepare_hover 提交一个遮挡位，在下一次 PrepareInput 取走，直达帧不继承上一批 UI 的遮挡。保留原 Input 快照和 [ADR-049](ADR-049-window-input-cancellation.md) 的取消语义。UI 遮挡位仅影响悬停反馈，不写入 FrameInput。检查带 UI 的反馈需回放相同布局和原始 UI 事件。

按下沿用 Input::presses，逐次调用 pick_sprite。悬停另用 hovered_sprite。两者共享同一份命中记录。按照 [SPEC §12](../../SPEC.md#12-确定性规则强制)，固定步只消费应用记录的命令和目标 tick，不查询随渲染刷新率而变的命中。

## 验证

```sh
cargo test --locked -p trellia-gfx --lib --test picking
cargo test --locked -p trellia-headless --test sprite_picking --test b1_input --test cancel_held
cargo test --locked -p sprites --lib
```

分别覆盖绘制顺序和回收、跨场景与输入分流、示例反馈。原生演练见[指南](../sprite-picking.md)。
