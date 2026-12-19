# trellia-headless

无窗口驱动游戏帧与 egui 控件，保留绘制、音频和确定性快照供断言。

```rust
use trellia_core::{App, Transform2D, Vec2};
use trellia_headless::{HeadlessRunner, Snapshot};

struct Hp(u16);
impl Snapshot for Hp {
    fn write(&self, out: &mut Vec<u8>) { out.extend(self.0.to_le_bytes()); }
}

let build = || {
    let mut app = App::new();
    app.world_mut().spawn((Transform2D::new(Vec2::ZERO), Hp(5)));
    let mut runner = HeadlessRunner::new(app);
    runner.register_snapshot::<Hp>(); // Transform2D 默认已登记
    runner.frames(600);
    runner.snapshot()
};
assert_eq!(build(), build());
```

回放游戏输入时，向 `frame_with` 传入窗口过滤和分流后的整帧 `FrameInput`，保留 `InputEvent::CancelHeld` 的位置。要测试原始控件交互，另用 `frame_ui`。

[用法与边界](../../docs/crates/trellia-headless.md) · [迁移说明](../../docs/engine-stage-1-migration.md)

绘制快照在 UI 前独立复制，保留到下一次推进。连续小帧会释放历史大帧多占的容量，见 [ADR-032](../../docs/decisions/ADR-032-draw-and-image-lifetime.md)。
