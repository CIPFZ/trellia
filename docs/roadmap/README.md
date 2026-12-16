# Trellia 整体架构与研究路线

Trellia 专注于桌面 2D，面向实时游戏、角色动画与桌面交互、视觉小说与对话。创作工具可以独立使用，应用只需交付自己的内容和所需的运行时。

[能力矩阵与应用场景](capabilities.md) · [动画专项](../animation/README.md) · [Trellia Animator 产品设计](../animation/animator.md) · [UI 与中文排版](../ui/README.md) · [叙事与视觉小说](../story/README.md) · [桌宠与桌面交互](../desktop/README.md)

## 第二阶段架构评审

**可运行的入口。** [角色示例](../../crates/trellia-animation/README.md)展示关节和单片段播放。[独立播放器](../../examples/character_player/README.md)可载入角色目录、回放并试演点击回应。[中文对话示例](../ui/README.md)覆盖选项、历史与键盘归属。查找旧接口的替代方式和回归用例，请从[规格对照表](../engine-stage-1-migration.md#从原规格查现行接口)开始。

**工具与验收。** [工作台](../../tools/animator/README.md)列出当前操作。[H1 只读预览](../animation/h1.md)和 [H2 创作](../animation/h2.md)按[同一组样例](../animation/h-acceptance.md)与播放器对照。测量方法见[资源生命周期](../p2-memory.md)和[验证指南](../verification.md)。

| 评审 | 需要查阅的决策 |
|---|---|
| [N1～N2 模块依赖与协作](architecture.md) | 实际依赖树、角色库边界、固定步与演出时钟、输入和事件归属 |
| [N3～N4 性能与兼容](quality.md) | 分层预算、同尺寸换图、资源回收、接口迁移和内容版本 |
| [N5 实施路线](delivery.md) | 从 G2 到 Animator 的验收顺序，以及对话、桌宠和高级角色能力的接入条件 |

## 已确定的边界

- **专注 2D。** 覆盖精灵、分层角色、斜俯视、动态立绘、文字和界面。透视感可由美术与遮挡表达，不建设 3D 场景、3D 骨骼和通用 3D 编辑器。
- **核心保持精简。** 保留固定步、确定性、无窗口验证和可替换后端。通用性由不同应用能否复用来判断，不以模块数量衡量。
- **视觉小说独立规划。** 纯文字分支故事应能在没有立绘、骨骼和配音的情况下运行。加入角色和演出时复用同一套动画、渲染和音频能力。
- **创作工具独立交付。** 预览和应用共享求值规则，游戏无需携带工程编辑、撤销、导入器或素材制作工具。
- **按需集成。** 设计中的模块边界用于明确依赖方向。新增公共接口或依赖需单独评审。

## 现有架构

常规依赖以各包的 Cargo 清单为准，允许范围见 [ADR-002](../decisions/ADR-002-dependency-rules-clarification.md) 和[依赖检查](../../scripts/check_deps.sh)。

| 现有入口 | 已有职责 | 使用时要注意 |
|---|---|---|
| [animation](../../crates/trellia-animation/README.md) | 角色层级、附件、片段求值、双层交互与标记 | 只依赖 glam。宿主负责图片、输入与实际绘制 |
| [core](../../crates/trellia-core/Cargo.toml) | 应用调度、ECS、输入、时间、事件、随机数和基础补间 | 可独立用于规则模拟，不依赖窗口、音频设备、图像解码或其他 Trellia 模块 |
| [assets](../../crates/trellia-assets/Cargo.toml)、[gfx](../../crates/trellia-gfx/Cargo.toml)、[audio](../../crates/trellia-audio/Cargo.toml) | 资源与句柄、绘制命令与逐帧动画、音频请求 | gfx 和 audio 可使用 assets。解码库随 assets 引入，实际播放由后端执行 |
| [scene](../../crates/trellia-scene/Cargo.toml)、[devtools](../../crates/trellia-devtools/Cargo.toml) | 场景生命周期、UI 回调、调试面板 | 两者均使用 egui，规则层不应为访问 UI 而依赖它们 |
| [egui 后端](../../crates/trellia-egui/Cargo.toml)、[headless 后端](../../crates/trellia-headless/Cargo.toml) | 窗口绘制和音频设备，或无窗口回放与命令检查 | headless 可以执行 UI 逻辑，仍依赖 egui。命令正确不代表最终像素或听感已验证 |
| [trellia 门面](../../crates/trellia/Cargo.toml) | 组合模块，提供窗口和调试功能开关 | 关闭默认功能会移除窗口后端与调试工具，仍引入 scene、headless、gfx、assets、audio 及 egui 核心库 |

因此，选择轻量入口时先检查实际依赖树。编译依赖、启动时加载的资源、每帧执行的工作分别验证。只关闭一个功能开关，不能证明三项成本都已消失。

## 目标架构

应用按需组合运行时。下图用一段带动态立绘的对话说明数据如何流动。纯文字故事可以省去整条角色与动作分支。做剧情回归测试时，只需检查玩家选择后的节点与变量。

```mermaid
flowchart TD
    Author["文本编辑器或候选工具 Story"] --> Script["剧情与选项"]
    Animator["Trellia Animator"] --> Clip["角色与动作资源"]
    Script --> Narrative["叙事运行时"]
    Input["玩家选择"] --> Narrative
    Narrative -->|节点与变量| Check["剧情验证"]
    Narrative -->|对白、选项与演出标识| Host["应用"]
    Host -->|本地化正文与选项| UI["文字与界面"]
    Host -->|动作标识| Pose["动画姿态求值"]
    Clip --> Pose
    Pose --> Draw["角色绘制命令"]
    UI --> Screen["窗口合成与显示"]
    Draw --> Screen
```

| 边界 | 负责 | 不应承担 |
|---|---|---|
| 核心 | 时间、输入、事件、规则运行和必要基础类型 | 角色骨架、对话节点、编辑器工程、平台窗口 |
| 通用呈现与资源 | 资源身份、图集、渲染命令、音频请求、UI 与文本的呈现接口 | 关卡、胜负、剧情选择和桌宠行为 |
| 可选运行时 | 姿态求值、时间轴、分支求值、桌面适配等可以独立取用的能力 | 强制装配其他专项、直接依赖创作工具 |
| 后端与宿主 | 窗口、输入转接、纹理提交、声音播放、按需唤醒、平台服务 | 改写游戏规则、决定剧情走向 |
| 应用 | 战斗规则、角色行为、故事内容、存档位置和兼容策略 | 复制通用加载器，或让设备回调直接决定规则结果 |
| 独立工具 | 素材导入、编辑、诊断、预览、导出 | 要求播放器读取整个工程或重新实现一套播放语义 |

角色姿态已可独立求值，由宿主向 gfx 提交图片。叙事设计也将剧情条件与 UI 分开，便于在无窗口环境验证选择与节点跳转。

## 研究顺序

序号表示引擎研究方向。[动画专项](../animation/README.md)覆盖其中与角色创作相关的部分。各方向的设计结论和实际交付分别验收。

| 顺序 | 方向 | 评审要给出的答案 |
|---|---|---|
| 0 | 整体架构 | 哪些能力共用、可选、归应用所有，怎样验证它们能独立使用 |
| 1 | [2D 渲染与后端 · F3](../animation/rendering.md) | 旋转部件如何表达？遮挡、缩放、合批和透明边缘怎样处理？现有后端的边界在哪里？ |
| 2 | [空间变换与层级 · F4](../animation/spatial.md) | 局部坐标、锚点、继承、镜像、拾取及绘制顺序如何配合 |
| 3 | [动画与时间轴 · F5](../animation/timeline.md)、[交互与混合 · F6](../animation/interaction.md) | 分清姿态采样、播放事件、交互混合与跨对象演出，约定暂停、快进和回退 |
| 4 | [界面与输入 · K1](../ui/README.md)、[中文排版 · K2](../ui/text.md)、[对话显示 · K3](../ui/dialogue.md) | 划分控件和排版职责，确定中文换行、字体回退、逐字显示、焦点及高 DPI 要求 |
| 5 | 音频与资源 · 含[动画资源 F7](../animation/resources.md) | 声音如何取消与替换，图片何时加载和释放，编辑工程如何导出为稳定资源 |
| 6 | [叙事选型 · L1](../story/README.md)、[剧情运行 · L2](../story/runtime.md)、[存档与回溯 · L3](../story/saves.md) | 怎样以稳定节点和选择推进剧情，安全处理回溯、已读状态、版本变化和外部副作用 |
| 7 | [桌宠窗口 · M1](../desktop/README.md)、[行为与调度 · M2](../desktop/behavior.md) | 区分透明、角色拾取和系统穿透，明确拖动、多屏与休眠恢复策略，用 [J1～J8 桌面小狐狸](../desktop/companion.md)验证播放、常驻成本和平台兼容性 |
| 8 | [Animator · F8～F9](../animation/editor.md)、[整体评审 F10](../animation/review.md) | 确定首版创作任务、UI 技术、资源边界、模块依赖和实施范围 |
| 9 | [Story 候选工具 · L4](../story/authoring.md) | 文本文件、校验工具和可视化节点编辑器各解决什么问题，何时值得独立建设 |

**动画、阅读界面和剧情可以独立验证。** G1 负责角色图像和遮挡，K1～K3 负责界面、文本和交互，L1～L4 规划剧情、存档与创作工具。用纯文字检验分支和恢复，再加入动态立绘，检查画面边界和输入归属。
