# trellia-animation

角色层级、片段采样与双层交互，见 [ADR-030](../../docs/decisions/ADR-030-character-runtime.md) 和 [ADR-035](../../docs/decisions/ADR-035-interactive-character-runtime.md)。
只需 glam，不读文件、图像、设备或系统时钟。时间为每秒 7200 单位的整数。

```rust
use trellia_animation::{Affine2, Attachment, Character, Definition, Joint, Player, Slot, Vec2};

let mut d = Definition::new(7200, true);
d.joints.push(Joint::new(1, None));
d.slots.push(Slot::new(2, 1, Attachment::new(3, Vec2::splat(32.), Vec2::splat(16.))));
d.order.push(2);
let shared = Character::compile(d)?;
let mut player = Player::new(shared.clone());
assert!(player.advance(120)?.is_empty());
assert_eq!(player.evaluate(Affine2::IDENTITY)?.parts()[0].attachment, 3);
# Ok::<(), trellia_animation::Error>(())
```

- 旧 `Definition` 编译为单个片段。`Player` 负责单片段预览：静默定位、倒放、分数倍速。
- `Model` 一份结构绑定多个 `Clip`。片段只含稀疏 `Track`，没有轨道就不写入该属性。

```rust
use trellia_animation::*;

let mut idle = Clip::new(10, 4800, true);
idle.tracks.push(Track::Rotation { joint: 1, keys: vec![Key { at: 0, value: 0., curve: Curve::Linear }] });
let mut wave = Clip::new(20, 7200, false);
wave.tracks.push(Track::Rotation { joint: 1, keys: vec![Key { at: 0, value: 0.5, curve: Curve::Linear }] });
wave.markers.push(Marker { at: 1800, id: 1 });
let model = Model {
    id: 1,
    joints: vec![Joint::new(1, None)],
    slots: vec![Slot::new(1, 1, Attachment::new(1, Vec2::splat(8.), Vec2::ZERO))],
    order: vec![1],
    clips: vec![idle, wave],
    interaction: Some(Interaction {
        idle: 10,
        responses: vec![Response { trigger: 100, clip: 20, enter: 0, exit: 720, writes: vec![Property::Rotation(1)] }],
    }),
};
let mut fox = Performer::new(Character::build(model)?, 1)?;
let click = Op { instance: 1, seq: 1, at: 0, expect: None, control: Control::Trigger(100) };
assert_eq!(fox.advance(1800, &[click])?.cues[0].event, Event::Marker(1));
assert_eq!(fox.status().phase, Phase::Active);
# Ok::<(), trellia_animation::Error>(())
```

- `Performer` 每次推进接收增量和有序控制，原子地交付通知，最多 4096 条，超限可拆分重试。同刻按 取消 → 替换 → 普通触发 裁决，真正打断时丢弃旧回应恰在该刻的标记和完成。`evaluate` 只求姿态，可在多遍布局中重复调用。
- 拾取用 `Pose::hit`，按绘制逆序检查不透明度为正的部件矩形。双实例演示见 `cargo run -p sprites --example character_demo`。
