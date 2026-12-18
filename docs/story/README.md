# Trellia 叙事与视觉小说

[整体路线](../roadmap/README.md) · [L2 剧情运行](runtime.md) · [L3 存档与回溯](saves.md) · [L4 创作工具](authoring.md)

[ADR-041 已接受](../decisions/ADR-041-story-runtime.md) · [运行时架构契约](architecture.md) · [实施与验收矩阵](acceptance.md)

[K3 接入架构，ADR-042 已接受](../decisions/ADR-042-k3-story-host.md) · [阅读与宿主协议](k3-integration.md) · [隔离验证与正式验收计划](k3-gates.md)

**在窗口里阅读和改选。** 在仓库根目录运行 `cargo run --locked --release -p hello_window --features story --example dialogue -- --story`。正式会话使用与纯文字示例相同的 [fog.ron](../../crates/trellia-story/examples/fog.ron)。选择“留下点灯”，在渡口保存，先放出漂流瓶，再读档选择“举灯回信”。进度槽仅在当前进程中有效。省略剧情参数仍打开固定短篇，`--capture` 只用于固定短篇。

**重启后继续阅读。** 给内置章节指定 `--story --save-dir <专用目录绝对路径>`。保存后重新启动相同命令，在读档列表中选择版本并确认。详见[本地手动存档](local-slot.md)。

**自动续读和点亮引路灯。** 单独用 `--game-profile <另一专用目录的绝对路径>`。首次打开空目录时确认新建，之后打开同一目录自动继续。详见[游戏资料和书签](game-profile.md#使用方法)。

**试读自己的章节。** 将上面命令末尾的 `--story` 替换为 `--story-file "我的章节.ron"`。每次启动都从头开始，窗口关闭后进度与已读记录消失。详见[运行方法与快捷键](../../examples/hello_window/README.md#试读本地章节)及 [ADR-043 的显示限额](../decisions/ADR-043-story-file.md#外部显示限额)。

**先试读《雾里的回信》。** 在工作区根目录运行 `cargo run --locked -p trellia-story --example chapter`。默认沿第一条可用分支走到结局。要试读赶路路线，在命令后追加 `-- leave bottle`。这个[纯文字示例](../../crates/trellia-story/examples/chapter.rs)从 RON 构造只读章节，按稳定标识查询分支。可用接口见[章节库](../../crates/trellia-story/README.md)。

**回到选项再试一次。** 运行 `cargo run --locked -p trellia-story --example session`。这个[会话示例](../../crates/trellia-story/examples/session.rs)使用同一章，演示如何保留已读记录、回溯并改选。

**保存渡口的选择。** 运行 `cargo run --locked -p trellia-story --example snapshot` 查看[无头存读示例](../../crates/trellia-story/examples/snapshot.rs)。应用可以保存快照字节，下次用对应的章节恢复。保存时的阅读历史仍可查看，恢复后只能从新位置开始积累回溯点。详见[存读与迁移](saves.md)。

同一份故事可以接到塔防游戏的章节间对话，也可以加上背景、立绘和声音，成为完整的视觉小说。剧情模块只需要内容、当前状态和明确输入。选择纯文字测试时无需打开窗口、解码图片或连接音频设备。

## L1 从成熟工具借鉴什么

| 官方资料 | 解决的问题 | Trellia 的选择 |
|---|---|---|
| Ren’Py [条件选项](https://www.renpy.org/doc/html/menus.html)、[回溯](https://www.renpy.org/doc/html/save_load_rollback.html)、[持久数据](https://www.renpy.org/doc/html/persistent.html) | 选择可以附带条件。交互位置适合作为回溯点，跨进度的资料可单独保留 | 在对白与选择等待处保存状态。区分本局变量、玩家已读记录与外部游戏事实 |
| Ink [分支汇合](https://github.com/inkle/ink/blob/master/Documentation/WritingWithInk.md)、[运行与恢复](https://github.com/inkle/ink/blob/master/Documentation/RunningYourInk.md) | 分支可回到共享段落，应用可以逐步取出内容、选项和故事状态 | 汇合后只保留一份对白。按选项标识提交，保留到达这里的变量和路径 |
| Yarn Spinner [运行器](https://docs.yarnspinner.dev/components/dialogue-runner)、[变量存储](https://docs.yarnspinner.dev/components/variable-storage)、[本地化内容](https://docs.yarnspinner.dev/components/line-provider) | 对白、选择和游戏命令可以交给不同组件处理 | 叙事模块提供稳定标识和参数。应用决定如何显示、播放或处理游戏请求 |
| [Inky](https://www.inklestudios.com/ink/) | 作者可在写作时预览，并沿已经做过的选择重新试读 | Trellia Story 先做文本预览、分支检查与复现错误路径，图形编辑器按真实写作需求决定 |

### 技术路线

- **短对白直接写在游戏场景里**便于试做。遇到重复分支、翻译和跨版本存档时，很难只靠场景栈恢复阅读位置。
- **首选有限的声明式剧情数据。** 建议沿用 RON 与 serde，支持对白、选择、条件、赋值、跳转、结束。把作者输入和经过校验的运行数据分开。暂缓通用脚本、任意函数调用和独立编译器。
- **引入外部叙事运行时**适用于已有大量对应格式的故事、已有团队工作流或自有模型明显无法表达的需求。届时用同一故事比较兼容性、存档迁移、许可、构建依赖及维护成本。当前未承诺兼容任何第三方格式。

[现有场景栈](../../crates/trellia-scene/src/lib.rs)适合管理游戏、阅读界面和菜单。对白跳转无需逐句创建场景。[现有 headless](../../crates/trellia-headless/src/lib.rs)适合回放 UI 和观察绘制请求，纯剧情测试应直接调用叙事求值。第一阶段 [SPEC](../../SPEC.md) 未纳入脚本语言与可视化编辑器，章节库按 ADR-041 单独登记[依赖边界](../../scripts/check_deps.sh)。

## 贯穿验收的原创短篇《雾里的回信》

雨刚停，小狐狸从生锈的信箱里摸出一封信。信封上写着“请在天亮以前，寄给河对岸的我”。

| 对白标识 | 画面中的文字 | 读完后的动作 |
|---|---|---|
| S1 | 小狐狸问：“是先留下点盏灯，还是趁雾还浅，赶到渡口？” | 等待选择 C1 |
| S2 | 你擦亮了灯罩。雾里多了一颗很低的星星。 | 前往 S4 |
| S3 | 你把信藏进衣襟，踩着湿漉漉的木板跑到渡口。 | 前往 S4 |
| S4 | 河对岸，有人轻轻摇了一下铃。 | 等待选择 C2 |
| S5 | 你举起灯。对岸也亮了一盏，信纸上慢慢浮出两个字——“收到”。 | 结束，结局 E1 |
| S6 | 你把信装进瓶子。小狐狸沿着岸边跑，一直送到它变成水面上的一个小点。 | 结束，结局 E2 |

```mermaid
flowchart TD
    S1["S1 · 信箱"] --> C1{"C1 · 如何出发"}
    C1 -->|留下点灯| S2["S2 · 灯亮"]
    C1 -->|先去渡口| S3["S3 · 赶路"]
    S2 --> S4["S4 · 对岸铃响"]
    S3 --> S4
    S4 --> C2{"C2 · 如何回信"}
    C2 -->|有灯才可举灯| S5["S5 · 灯光回信"]
    C2 -->|放出漂流瓶| S6["S6 · 漂流瓶"]
    S5 --> E1["E1 · 收到"]
    S6 --> E2["E2 · 远行"]
```

**关键区别在 S4。** 两条路径看到同一句话，但可选动作不同。只保存对白标识或当前场景都无法完整恢复。必须同时保留点灯状态和等待位置。没有立绘或铃声音频时，文字已经足够说明发生了什么。

## 交付顺序

| 验证范围 | 首个可观察结果 |
|---|---|
| 纯文字 | 三条合法路径、两种结局和非法选择均可复现。不引用 egui、图像或音频 |
| 存档与改选 | 从 C2 恢复得到相同选项。未读档的会话可退回仍在窗口内的 C1 改选，旧分支消失，已读保留 |
| 接入 [K3](../ui/dialogue.md) | 补全、翻页、选择、历史、自动阅读和语言切换互不误触 |
| 可选演出与游戏联动 | 播放、跳过、读档和外部请求均有独立验收。缺图、静音和重复通知不改变剧情 |
| 创作工具 | 作者能定位无效分支、写作试读、修正译文并独立交付 |

各阶段独立验收。纯文字遍历无法证明存档兼容、界面交互或设备表现。
