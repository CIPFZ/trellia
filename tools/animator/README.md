# Trellia Animator

独立的 2D 工作台。打开角色目录或 character.ron 只读检查。不会启动游戏循环或打开音频设备。

从仓库根目录运行，末尾的目录可省略。

```sh
cargo run --locked --release -p trellia-animator -- assets/demo/fox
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

打开角色后搜索“手”，选择手型插槽，可查看腕关节、附件和锚点。切换绘制顺序页时最上行对应最前层。画布支持适配、镜像与关节叠加。换目录前先关闭角色。

在下栏选「挥手」，拖动到第 15 格可检查张手。按空格切换播放与暂停，左右键步进。指针放在刻度上滚动缩放，横滚平移，关闭吸附后逐单位定位。点轨道选择前后键，密集数字表示聚合键。

「交互试演」从零进入待机，点击角色触发回应。「零时点击」可精确复现零点触发。拖动试演刻度或点提示历史进入静默回看。返回现场保持暂停，重新试演清除历史。提示仅显示文字。
