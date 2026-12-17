# trellia-story 章节、会话与快照

[最小示例](../../crates/trellia-story/README.md) · [UC-80](../../SPEC.md#29-叙事章节l21) · [UC-81](../../SPEC.md#210-叙事会话l22) · [UC-82](../../SPEC.md#211-叙事快照l31) · [章节规则](../story/architecture.md)

把一章 UTF-8 RON 交给 `Chapter::from_ron`。从文件读取时，应用可先限制为 256 KiB 加一字节，保留多出的一字节供库识别超限。应用负责记录文件名。成功后，从入口按选项 ID 查询后继，显示标签可以改写。诊断按 `code()` 分类。解析阶段可用 `position()` 标记从 1 起算的行列，此时可能还没有章节名。声明错误优先检查 `chapter()`、`node()` 和 `field()`。下例演示如何定位一条指向缺失节点的对白。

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

补上 `("answer", End)` 或把 `next` 指向已有节点，再校验整章。用 `chapter.display_texts()` 预检所有声明的文字，含不可达节点和当前不可选的分支。按节点 ID 升序枚举，非空说话人先于正文，选项标签按作者顺序。保留重复项，不返回 ID 或演出提示。界面固定文字由宿主另行补齐。可达更新越界时，先定位源等待点和触发动作，再沿目标检查条件与更新次序。保留完整诊断供作者查看。若应用已有可用章节，只在候选章节通过校验后才替换。

## 在同一章中独立阅读

用 `Arc<Chapter>` 共享定义。每个 `Session` 独占进度。应用在输入产生时从 `view()` 取票，提交时使用这张票。过期票据或检查点会返回 `Fault`，应丢弃这次请求，重新展示当前视图。

```rust
use std::{collections::BTreeSet, sync::Arc};
use trellia_story::{Action, Chapter, Reading, Session, Stop};

let src = br#"(format:1, work:"garden", version:"r1", chapter:"gate",
    start:"ask", vars:[], nodes:[
      ("ask",Line(text:"Knock?",next:"answer")), ("answer",End)])"#;
let (mut session, opening) = Session::start(Arc::new(Chapter::from_ron(src)?))?;
assert_eq!(opening.stop, Stop::Advanced);
let ticket = session.view().ticket();
let mut seen = BTreeSet::new();
let input = Reading { language: "en", variant: "base", seen: &seen };
let result = session.apply(&ticket, Action::Advance, &input)?;
seen.extend(result.read);
assert_eq!(result.stop, Stop::End);
# Ok::<(), Box<dyn std::error::Error>>(())
```

`start` 和 `apply` 返回的 `events` 只处理一次。重排时读取视图，回溯用 `checkpoints()` 中保留的访问标识。改选会截掉旧分支，应用已合并的已读键继续保留。快进遇到 `Budget` 时需要新请求才会继续，`NoChange` 保留原票据。运行 `cargo run -p trellia-story --example session` 查看完整文字示例。

## 静默恢复与改名

用 `session.snapshot().encode()?` 获取格式 1 字节。宿主从文件最多读取 1 MiB 加一字节，再由 `Snapshot::decode(&chapter, &bytes)?` 校验。新开会话用 `Session::resume`，原位恢复用 `restore`，传入发起读取时取得的票据。成功后撤销旧回调、重新查询视图。已读资料由应用另存。节点或选项改名时，用 `migrate` 显式映射每个 ID，保留旧档直到新副本通过验证。运行 `cargo run -p trellia-story --example snapshot` 体验读回后改选。
