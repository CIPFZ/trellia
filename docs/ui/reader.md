# 把中文长文本放进场景

运行 `cargo run --locked -p hello_window --example text_reader` 打开[阅读指南](../../examples/hello_window/examples/text_reader.rs)。点正文、按空格或回车先补全本页，再翻页。用 Tab 或 Shift+Tab 切换焦点。试试切换速度，把字号放大到 150%，再收窄窗口。右上角显示重排后的当前页和总页数。

## 只依赖 trellia

在场景或资源里保存 `let mut reader = TextReader::new("操作说明\n\n点选工具，按空格继续。");`。每次构建 UI 时调用下面的函数。示例使用当前 UI 的文字颜色，宽度取可用空间，给正文留出 240 个逻辑点。引擎接口无需开启 `story` 或窗口后端。

```rust
use trellia::{egui, ui::{self, ParagraphStyle, TextAction, TextReader, TextSpeed}};

fn help(panel: &mut egui::Ui, reader: &mut TextReader) -> bool {
    let action = ui::primary(panel, "继续").clicked().then_some(TextAction::Advance);
    let style = ParagraphStyle {
        family: egui::FontFamily::Proportional,
        size: 20.0,
        spacing: 1.5,
        color: panel.visuals().text_color(),
    };
    let size = egui::vec2(panel.available_width(), 240.0);
    let page = reader.show(panel, size, &style, TextSpeed::PerSecond(18), action);
    panel.label(format!("第 {} 页，共 {} 页", page.page, page.pages));
    page.finished
}
```

- `TextSpeed::Instant` 直接显示当前页。`PerSecond(n)` 以每秒 n 个扩展字素展开，0 等同全显。更改速度保留已显示的文字。逐字模式在首次展示或翻页后从零计时。失焦或禁用时暂停。计时使用 egui 的展示时间，渲染时每外帧处理一次，等待翻页时不请求动画刷新。
- 正文接受鼠标点击，键盘需先聚焦。可用 `page.response.request_focus()` 在面板打开时交给正文。外部动作优先于正文激活，传一次后恢复 `None`。`Advance` 先补全，再次确认翻页。末页已全显时，确认只在处理动作的一遍返回 `finished = true`，调用方在该遍记录结果。`Previous` 整页回看，`Restart` 回到开头。换段时重新创建阅读器。
- `page.complete` 表示本页已全显。`shown_end` 是原文 UTF-8 字节终点，未展开时取页首。控件按源位置重新定位，页码从 1 开始。缩放后全显模式展示锚点所在的整页，来回缩放不会因多显示了一段而把锚点推进。使用相同名称换装不同字体文件时重新创建阅读器。
- 需要自绘时用 `ui::text::measure(ctx, &style, text, width, height)`。返回的 `Layout` 给出行、页、字节范围和可安全显示的字形数，行页下标从 0 开始。可用 `shown_end` 和 `locate_position` 在新旧排版间换算位置。旧[对话阅读器](../../examples/hello_window/src/dialogue/widget.rs)还自行处理选项、历史与会话。

## 字体、尺寸与回退

- 宿主负责安装中文字体。示例先读 `TRELLIA_UI_FONT` 指定的文件路径，未设置时查找常见系统字体。找不到、不可读或解析失败时，指定可用的本地中文字体再启动。窗口预检只检查文件和解析，缺字时请更换覆盖正文的字体。组合重音和多码点表情按完整字素处理，实际字形和色彩取决于字体与 egui。跨字素连字会等到下一处安全边界一起出现。
- 支持横排纯文本、换行和空行。标点、英文单词与数字组合尽量整体保留。连续串超宽时按完整字素拆分。单个字素仍超宽时独占一行，`Line::overflow` 为真。正文裁剪到给定矩形，每页至少一行。宿主应给最宽字素和一个完整行距留出空间，空间不足可缩小字号或使用滚动区。正文之外另留按钮空间，窄窗下示例将工具分两行排列。
- 只需取消逐字效果时切换到 `Instant`。需要撤回接入时，移除持有的阅读器并恢复应用原有面板。原 `dialogue` 和 `dialogue --story` 入口不变，无需迁移章节或存档。

## 无窗口复现

```sh
cargo test --locked -p trellia --no-default-features --test text_reader
cargo test --locked -p hello_window --example text_reader
cargo test --locked -p hello_window --lib --features story dialogue
```

[实现取舍](../decisions/ADR-056-scene-text-reader.md) · [中文换行示例](text.md#断行与溢出)
