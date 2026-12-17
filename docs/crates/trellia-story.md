# trellia-story 章节校验指南

[最小示例](../../crates/trellia-story/README.md) · [UC-80](../../SPEC.md#29-叙事章节l21) · [章节规则](../story/architecture.md)

把一章 UTF-8 RON 交给 `Chapter::from_ron`。从文件读取时，应用可先限制为 256 KiB 加一字节，保留多出的一字节供库识别超限。应用负责记录文件名。成功后，从入口按选项 ID 查询后继，显示标签可以改写。

诊断按 `code()` 分类。解析阶段可用 `position()` 标记从 1 起算的行列，此时可能还没有章节名。声明错误优先检查 `chapter()`、`node()` 和 `field()`。下例演示如何定位一条指向缺失节点的对白。

```rust
use trellia_story::Chapter;

let draft = r#"(
    format: 1, work: "garden", version: "r1", chapter: "gate",
    start: "ask", vars: [],
    nodes: [("ask", Line(text: "谁在敲门？", next: "answer"))],
)"#;
let error = Chapter::from_ron(draft.as_bytes()).unwrap_err();
assert_eq!(error.code(), "unknown_target");
assert_eq!(error.chapter(), Some("gate"));
assert_eq!(error.node(), Some("ask"));
assert_eq!(error.field(), Some("next"));
```

补上 `("answer", End)` 或把 `next` 指向已有节点，再校验整章。可达更新越界时，先定位源等待点和触发动作，再沿目标检查条件与更新次序。保留完整诊断供作者查看。若应用已有可用章节，只在候选章节通过校验后才替换。
