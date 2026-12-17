# trellia-story

为 UC-80 的单章短篇提供离线校验与只读遍历。使用工作区中的 serde 和 ron，无窗口、音频或引擎运行时依赖。

```rust
use trellia_story::Chapter;

fn main() -> Result<(), trellia_story::Diagnostic> {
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
    Ok(())
}
```

从文件读取时，宿主可在 256 KiB 上限之外多读一字节以检测超长输入。加载后可释放输入缓冲。Point 借用章节，选择和推进均返回新的只读视图。选择点保留上句正文，只有对白点提供进入提示。

按 Diagnostic::code 分类，解析错误可查从 1 开始的行列。静态错误定位到章节、节点或字段。可达性错误给出源等待点和动作，入口失败时动作名为 start。

章节接纳规则和预算见[架构契约](../../docs/story/architecture.md)与[验收矩阵](../../docs/story/acceptance.md)。本库不处理会话、已读、回溯或存档。
