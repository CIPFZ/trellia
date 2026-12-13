# Trellia

面向 PC 2D 游戏的 Rust 框架。战斗按 60 Hz 固定步推进，窗口与无窗口后端共用输入、场景和绘制约定。适合用相同的种子和命令逐步复查模拟。

## 快速开始

安装 Rust stable 和 rustfmt、Clippy，使用系统原生编译工具。Linux 的 ALSA、X11 和 Wayland 开发包见 [CI](.github/workflows/ci.yml)。在仓库根目录运行，后三个示例需要图形桌面。

```sh
cargo fetch --locked
cargo run --locked --example core_counter
cargo run --locked --example hello_window
cargo run --locked --release --example sprites -- --count 1000
cargo run --locked --release --example lane_demo
```

运行 `cargo test --workspace --locked` 做日常回归。完整交接验证使用 `python3 -B scripts/verify.py`，环境、独立对照和原生测量见[验证指南](docs/verification.md)。

## 模块

| 模块 | 先看什么 |
|---|---|
| [trellia](docs/crates/trellia.md) | 组装应用、选择窗口和调试功能 |
| [core](docs/crates/trellia-core.md) | 有序输入、模拟时钟、固定步事件 |
| [scene](docs/crates/trellia-scene.md) | 场景提交、遮挡与全局冻结 |
| [assets](docs/crates/trellia-assets.md) | 路径、句柄、图像和加载失败 |
| [gfx](docs/crates/trellia-gfx.md) | 图集绑定、只读时序、绘制顺序 |
| [audio](docs/crates/trellia-audio.md) | 战斗事实转音效、音乐与队列消费 |
| [egui](docs/crates/trellia-egui.md) | Glow、纹理预检、冻结时按需刷新 |
| [headless](docs/crates/trellia-headless.md) | 模拟回放、UI 输入和快照 |
| [devtools](docs/crates/trellia-devtools.md) | 暂停、单步及帧统计 |

## 升级与维护

从早期版本升级时先查[接口迁移](docs/engine-stage-1-migration.md)。窗口默认持续重绘，静态菜单可选择冻结等待。动画信号按固定步读取，音效在场景提交后生成。图集可先读定义，准备期再加载图片，首帧前按窗口能力选择可用组。

[当前进度](docs/progress.md) · [阶段结论](docs/engine-stage-1.md) · [原始规格](SPEC.md) · [架构决定](docs/decisions/) · [演示素材来源](assets/demo/SOURCES.md)

## 项目图标

[Trellia 图标](assets/icon/trellia-icon.png) 由提交 `eeab7c2` 引入。PNG 内嵌署名为 “Made with Google AI”。项目负责人于 2026-12-13 确认在仓库中保留原图。仓库未记录该图标的独立许可，演示素材的 CC0 声明不涵盖此图标。
