# trellia-story

提供 UC-80 的单章校验与只读遍历，以及 UC-81 的独立阅读会话。使用工作区中的 serde 和 ron，无窗口、音频或引擎运行时依赖。

```rust
use std::{collections::BTreeSet, sync::Arc};
use trellia_story::{Action, Chapter, Reading, Session, Stop};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = br#"(format:1, work:"turn", chapter:"pier", version:"r1",
        start:"desk", vars:[], nodes:[
          ("desk", Choice(options:[
            (id:"again", label:"Wait", next:"desk"),
            (id:"leave", label:"Board", next:"harbor"),
          ])),
          ("harbor", End),
        ])"#;
    let chapter = Chapter::from_ron(bytes)?;
    let desk = chapter.entry();
    assert_eq!(desk.choose("again").unwrap().node(), "desk");
    assert!(desk.choose("leave").unwrap().is_end());
    assert!(desk.advance().is_none());
    let (mut session, first) = Session::start(Arc::new(chapter))?;
    assert_eq!(first.stop, Stop::Choice);
    let seen = BTreeSet::new();
    let reading = Reading { language: "zh", variant: "base", seen: &seen };
    let ticket = session.view().ticket();
    let result = session.apply(&ticket, Action::Choose("leave".into()), &reading)?;
    assert_eq!(result.stop, Stop::End);
    assert_eq!(session.view().point().node(), "harbor");
    Ok(())
}
```

从文件读取时，宿主可在 256 KiB 上限之外多读一字节以检测超长输入。加载后可释放输入缓冲。Point 借用章节，选择和推进均返回新的只读视图。选择点保留上句正文，只有对白点提供进入提示。

按 Diagnostic::code 分类，解析错误可查从 1 开始的行列。静态错误定位到章节、节点或字段。可达性错误给出源等待点和动作，入口失败时动作名为 start。

操作产生时保存票据。迟到输入、过期检查点、非法操作或计数溢出会被拒绝，原进度保持不变。用 View 读取历史及现存检查点。回溯按访问定位，截去未来分支并静默换发票据。

确认整句用 Advance，宿主在下一步前将 Commit.read 合并到已读集合，并只消费一次 events。SkipRead 每批至多八句，停在已读行时返回 Budget，可由宿主决定是否续批。遇到未读、选择或结局优先停下。NoChange 不换票据。

章节接纳规则和预算见[架构契约](../../docs/story/architecture.md)与[验收矩阵](../../docs/story/acceptance.md)。已读资料持久化、存档及实际演出由宿主负责。
