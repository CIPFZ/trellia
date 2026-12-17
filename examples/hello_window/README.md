# hello_window 与中文阅读示例

在仓库根目录运行。第一条命令打开基础窗口，第二条使用原固定故事，第三条启用正式会话。

```sh
cargo run -p hello_window --example hello_window
cargo run -p hello_window --example dialogue
cargo run -p hello_window --features story --example dialogue -- --story
```

`--story` 只使用内置的[《雾里的回信》](../../crates/trellia-story/examples/fog.ron)，不接收外部路径。仅编译 story 功能仍打开固定演示。旧版截图参数 `--capture 目录` 只适用于固定演示。

找不到中文字体时，在示例参数中加 `--font '路径[#字面索引]'`，或设置 `TRELLIA_DIALOGUE_FONT`。示例在开窗前验证章节、字体和所需文案。字体路径无效或缺字时请换用覆盖所需字符的字体。

| 在正式会话中 | 键盘 |
|---|---|
| 补全本页，再确认翻页或推进。选择时确认当前项 | Enter 或空格 |
| 切换选项 | 方向键或 Tab |
| 打开历史，浏览后返回 | H，Esc 返回 |
| 历史中回到上一个可用检查点 | B |
| 保存或读回当前窗口的单个进度槽 | S 保存，L 读回 |
| 连续跳过已读对白，再按停止 | K |
| 从结局重新开篇 | R |

选择需要主动确认，即便只剩一项。读档会回到保存的整句开头、选择或结局。回溯可以改选，已读资料保留。关闭窗口后，保存槽与已读资料一起消失。

默认冻结背景模拟。加 `--live` 让背景继续模拟，加 `--shared-keys` 让背景使用键盘并用鼠标阅读。历史打开时会暂时接管输入。章节的 bell 提示使用[已有合成短音](../../assets/demo/SOURCES.md)，设备不可用时仍可继续阅读。

库调用可使用原来的 `dialogue::build_app`，或在启用 story 后调用 `dialogue::build_story_app(font_source, freeze, keyboard)`。后者在开窗前返回装配结果。原 `dialogue::progress` 只报告固定演示进度。
