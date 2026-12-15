# trellia-animation

角色内部关节与单片段播放，见 [ADR-030](../../docs/decisions/ADR-030-character-runtime.md)。
只需 glam，不接管场景、绘制、声音或规则事件。由宿主提供每秒 7200 单位的整数增量。

```rust
use trellia_animation::{Affine2, Attachment, Character, Definition, Joint, Player, Slot, Vec2};

let mut d = Definition::new(7200, true);
d.joints.push(Joint::new(1, None));
d.slots.push(Slot::new(2, 1, Attachment::new(3, Vec2::splat(32.), Vec2::splat(16.))));
d.order.push(2);
let shared = Character::compile(d)?;
let mut player = Player::new(shared.clone());
let notices = player.advance(120)?;
assert!(notices.is_empty());
let pose = player.evaluate(Affine2::IDENTITY)?;
assert_eq!(pose.parts()[0].attachment, 3);
# Ok::<(), trellia_animation::Error>(())
```

- 每个角色编译一次。关节、插槽、附件的标识分别唯一。属性键按时刻严格递增。首键前取静止值。
- 预览用 `Character::sample`，静默定位用 `Player::seek`。只有 `advance` 交付本次通知，超预算可拆分重试。溢出时应检查轮次或变速分母。
- `set_attachment` 与 `set_order` 只覆盖当前实例，传入 `None` 恢复轨道。拾取从末尾反查，`Part::pick` 返回未裁剪原图坐标，不检测像素透明度。
- 依次将附件标识解析为图片和保留区域源矩形，全部部件使用同一根深度。

## 双实例演示

在仓库根目录运行 `cargo run --release -p sprites --example character_demo`。
按 1 或 2 选择实例，空格暂停或继续，左右键静默跳转 15 格，0 重启，6 切换方向。
3 在握拳、张手、轨道控制间切换，4 镜像，5 切换手臂遮挡。
下方显示时刻、轮次和最近 12 个标记。A、B、C 分别位于第 0、15、45 格，只作记录。
命令末尾加 `-- --capture` 可在 `target/character-demo/` 保存三张固定姿态的原生 PPM 截图并退出。
