# Trellia

Trellia 是面向桌面 2D 游戏的 Rust 框架。游戏逻辑以 60 Hz 固定步长运行，可以在窗口中游玩，也可以用同一套逻辑做无窗口测试和确定性回放。

## 运行示例

安装 Rust stable 和系统编译工具。Linux 还需安装 [CI 中列出的系统依赖](.github/workflows/ci.yml)。在仓库根目录运行塔防示例：

```sh
cargo run --locked --release --example lane_demo
```

| 其他示例 | 命令 |
|---|---|
| 无窗口模拟 | `cargo run --locked --example core_counter` |
| 最小窗口 | `cargo run --locked --example hello_window` |
| [场景加载、取消与重试](examples/hello_window/README.md#场景切换) | `cargo run --locked -p hello_window --example scene_transition` |
| [精灵点选与悬停](docs/sprite-picking.md) | `cargo run --locked -p sprites --example sprites -- --count 2 --still --mute` |
| 绘制 1,000 个精灵 | `cargo run --locked --release --example sprites -- --count 1000` |
| 角色关节与单片段播放 | `cargo run --locked --release -p sprites --example character_demo` |
| 纯文字章节遍历 | `cargo run --locked -p trellia-story --example chapter` |
| [中文长文本与分页](docs/ui/reader.md) | `cargo run --locked -p hello_window --example text_reader` |
| 中文对话与选项 | `cargo run --locked --release -p hello_window --example dialogue` |
| [内置章节、回溯与读档](docs/story/README.md) | `cargo run --locked --release -p hello_window --features story --example dialogue -- --story` |
| [试读本地 RON 章节](examples/hello_window/README.md) | `cargo run --locked --release -p hello_window --features story --example dialogue -- --story-file crates/trellia-story/examples/fog.ron` |
| 角色播放器（点击小狐狸挥手） | `cargo run --locked --release -p character_player -- play assets/demo/fox` |

独立工具 [Trellia Animator](tools/animator/README.md) 可用 `cargo run --locked --release -p trellia-animator` 启动。

## 模块

| 模块 | 用途 |
|---|---|
| [trellia](docs/crates/trellia.md) | 组装应用，选择窗口和调试功能 |
| [core](docs/crates/trellia-core.md) | 输入、模拟时钟和固定步事件 |
| [scene](docs/crates/trellia-scene.md) | 切换场景、遮挡和暂停 |
| [assets](docs/crates/trellia-assets.md) | 加载资源，管理路径和句柄 |
| [gfx](docs/crates/trellia-gfx.md) | 图集、动画和绘制顺序 |
| [story](docs/crates/trellia-story.md) | 独立校验单章故事，按标识查看对白、分支与结局 |
| [storage](docs/storage.md) | 在专用本地目录中独占写入新记录，核实发布结果 |
| [animation](crates/trellia-animation/README.md) | 角色层级、附件切换与关键帧采样 |
| [audio](docs/crates/trellia-audio.md) | 音乐、音效和播放队列 |
| [egui](docs/crates/trellia-egui.md) | 窗口、纹理检查和按需重绘 |
| [headless](docs/crates/trellia-headless.md) | 无窗口回放、UI 测试和快照 |
| [devtools](docs/crates/trellia-devtools.md) | 暂停、单步和帧统计 |

## 开发

日常检查用 `python3 -B scripts/verify.py check`。

[架构与设计路线](docs/roadmap/README.md) · [接口迁移](docs/engine-stage-1-migration.md) · [测试与性能测量](docs/verification.md) · [引擎行为](docs/engine-stage-1.md) · [架构决策](docs/decisions/) · [演示素材来源](assets/demo/SOURCES.md)
