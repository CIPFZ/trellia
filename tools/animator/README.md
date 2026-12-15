# Trellia Animator

独立的 2D 工作台。当前可以浏览目录、搜索文件名、检查元数据和操作空画布。不会解析角色、启动游戏循环或打开音频设备。

从仓库根目录运行，末尾的目录可省略。

```sh
cargo run --locked --release -p trellia-animator -- assets/demo
cargo test --locked -p trellia-animator --no-default-features --lib
```

- 拖入一个目录或文件，或用 Cmd / Ctrl + O 输入路径。双击文件夹进入，Cmd / Ctrl + F 搜索当前层。
- 拖动画布或双指滑动平移。捏合、滚轮和加减键缩放。0 复位，G 切换棋盘。
- 拖动侧栏边缘调整宽度，双击分隔条复位。窄窗口可用顶栏切换侧栏。
- 缺少中文系统字体时，追加 `--font '字体文件路径#0'`。字面索引从零开始，可省略。

无需窗口即可验证指针锚点。

```rust
use trellia_animator::View;
let mut view = View::default();
view.zoom_at([60., 30.], 2.);
assert_eq!(view.local([60., 30.]), [60., 30.]);
```

[模块约束](../../docs/crates/trellia-animator.md) · [共享预览设计](../../docs/animation/h1.md)
