# hello_window 与中文阅读示例

在仓库根目录运行。以下命令依次打开基础窗口、固定短篇、内置章节和本地章节试读。

```sh
cargo run -p hello_window --example hello_window
cargo run -p hello_window --example dialogue
cargo run -p hello_window --features story --example dialogue -- --story
cargo run --locked --release -p hello_window --features story --example dialogue -- --story-file crates/trellia-story/examples/fog.ron
```

`--story` 只使用内置的[《雾里的回信》](../../crates/trellia-story/examples/fog.ron)，不接收外部路径。仅编译 story 功能仍打开固定演示。旧版截图参数 `--capture 目录` 只适用于固定演示。

找不到中文字体时，在示例参数中加 `--font '路径[#字面索引]'`，或设置 `TRELLIA_DIALOGUE_FONT`。示例在开窗前验证章节、字体和所需文案。字体路径无效或缺字时请换用覆盖所需字符的字体。

**自动续读和引路灯图鉴。** 将 `--story` 换成 `--game-profile <专用本地目录绝对路径>`，和手动存档使用不同目录。详见[使用方法与故障处理](../../docs/story/game-profile.md#使用方法)。

## 试读本地章节

把最后一条命令中的文件名换成自己的路径，含空格时用引号包住。相对路径从启动目录算起。只传一个可信本地目录中的 UTF-8 `.ron` 普通文件，后缀不区分大小写，文件最多 256 KiB。请使用实际路径，沿途目录和文件都不能是符号链接或重解析点。不要使用网络路径、设备或备用数据流。

`--story-file` 不能与 `--story`、`--capture` 混用，也不接受存档目录。参数错误退出码为 2。文件读取、章节校验、[显示限额](../../docs/decisions/ADR-043-story-file.md#外部显示限额)或字体检查失败时退出码为 1，窗口不会打开。检查包括条件隐藏项和未走到的节点。请按终端提示定位节点或字段，缩短过长的正文或标签，移除不可见内容，或换用合适的字体。

“剧情试读 · 进度仅本次有效”窗口只使用启动时读入的章节。修改文件后请重新运行，重新试读从头开始。章节不能指定外部资源，未登记的声音提示不会播放。

## 保存到本地目录

给内置章节准备一个已存在、空的本地专用目录。把下方路径换成该目录的绝对路径。不要使用根目录、链接、网络路径或其他程序的存档目录。

```sh
cargo run --locked --release -p hello_window --features story --example dialogue -- --story --save-dir "/absolute/path/to/fog"
```

窗口显示“本地存档”时，按 S 或点“保存”，核对位置、目标代及剩余额度后按 Enter 或点“确认另存”追加一个版本。按 Esc 或点“取消”可放弃计划。再次运行同一命令仍从开篇开始。按 L 或点“读档”，从新到旧选择一代，核对预览后确认。取消会留在原位置。最新一代损坏时可以另选旧代。从旧代保存仍追加新版本，不会覆盖原来的进度。

保存未能确认时，请先从读档列表核对提示的代号。发生冲突时先重新打开读档列表，检查后再决定是否保存。目录满或不支持安全写入时仍可读取有效记录。详见[版本与失败处理](../../docs/story/local-slot.md)。

## 阅读与改选

| 内置章节与本地试读 | 键盘 |
|---|---|
| 补全本页，再确认翻页或推进。选择时确认当前项 | Enter 或空格 |
| 切换选项 | 方向键或 Tab |
| 打开历史，浏览后返回 | H，Esc 返回 |
| 历史中回到上一个可用检查点 | B |
| 保存或读档 | S 保存，L 读回 |
| 连续跳过已读对白，再按停止 | K |
| 从结局重新开篇 | R |

选择需要主动确认，即便只剩一项。读档会回到保存的整句开头、选择或结局。回溯可以改选，已读资料保留。未指定存档目录时，关闭窗口会丢弃内存进度。所有模式都不会跨进程保留已读资料。

默认冻结背景模拟。加 `--live` 让背景继续模拟，加 `--shared-keys` 让背景使用键盘并用鼠标阅读。历史打开时会暂时接管输入。章节的 bell 提示使用[已有合成短音](../../assets/demo/SOURCES.md)，设备不可用时仍可继续阅读。

库调用可使用原来的 `dialogue::build_app`，或在启用 story 后调用 `dialogue::build_story_app(font_source, freeze, keyboard)`。自行编译的章节可以用 `dialogue::build_story_app_with(font_source, freeze, keyboard, dialogue::Launch::Preview(chapter))` 传入，`chapter` 为 `Arc<trellia::story::Chapter>`。两种章节入口都在开窗前返回装配结果。原 `dialogue::progress` 只报告固定演示进度。

## 中文长文本与分页

运行 `cargo run --locked -p hello_window --example text_reader`。空格、回车或点击正文补全和翻页。试试切换速度、字号和窗口宽度。无需启用 story，中文字体设置同下。[接入、无窗口测试与回退](../../docs/ui/reader.md)。

## 通用 UI 控件

运行 `cargo run -p hello_window --example ui_controls`。偏好面板可以切换深浅外观、拖动滑杆混合强调色，工具栏可将界面缩放到 75%～150%。选择「恢复默认」后，初始焦点在「取消」。按 Tab 切换，再按回车或空格确认。Esc 或点遮罩可取消。所有改动只在当前窗口生效。

示例自动探测系统中文字体。找不到字体或显示缺字时，将 `TRELLIA_UI_FONT` 设为包含所需中文字的字体文件路径。后端读取首个字面。详见[引擎接口](../../docs/crates/trellia-scene.md#主题控件和确认框)。

## 场景切换

运行 `cargo run --locked -p hello_window --example scene_transition`。在命令末尾加 ` -- --mute` 可静音，仍会检查音频。中文字体设置同上。使用[已有素材](../../assets/demo/SOURCES.md)，打包时在可执行文件旁的 `assets/demo/` 放入 `placeholder_8x8.png`、`walker.png`、`walker.atlas.ron`、`walker_walk.anim.ron` 和 `loop.ogg`。

面板上方显示 [A、B 和全局的实体数量](../../docs/scene-entities.md)。初始为 1、0、1。切到 B 后为 0、2、1，回到 A 恢复初始数量。每个面板有一个延迟创建的标记，B 另有一个立即创建的动画实体。全局实体始终保留。

1. 在 A 点「计数 +1」，再点「准备 B」。示例每隔约半秒接收一次，方便观察进度。准备中和 4/4 就绪后都能继续计数或按 Esc 取消，已登记项会保留。
2. 点击「演练超限」，查看 `walker.png` 超过模拟上限 8 px 的错误。选择「恢复并重试」可恢复窗口上限并重试原请求。
3. 在空闲或准备中按 M 演练缺少音频，按 W 演练同一片段绑定两张图集。按「修正并重试」会改用正确清单，无需修改磁盘。也可刚开始准备就按 M，验证旧请求的迟到结果不能将缺文件的清单标成就绪。
4. 就绪后选择「切换到 B」。B 显示行走动画，默认请求循环播放音乐。再准备 A，取消或失败时 B 继续运行。确认返回 A 后停止音乐。往返多次仍只登记两张图片、一份图集、一个片段和一份音频。

键盘可用 Tab 或 Shift+Tab 移动焦点，回车或空格选择，Esc 取消。运行 `cargo test --locked -p hello_window --example scene_transition` 无窗口回放。参见[清单调用与回退](../../docs/scene-assets.md)。
