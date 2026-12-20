# trellia-storage

[UC-88](../../docs/storage.md) 的本地目录基础操作。应用直接依赖此包，在工作线程中传入已有、可信、专用的本地绝对目录。只读观察不创建锁。下面读取由宿主选定的记录。

```rust
use trellia_storage::{Directory, Fault, Name};

fn read_selected(root: &std::path::Path) -> Result<Vec<u8>, Fault> {
    let dir = Directory::open(root)?;
    let record = dir.read(&Name::parse("state.bin")?, 65_536)?;
    Ok(record.bytes().to_vec())
}
```

单次读取和列举的上限各自独立。调用方验证完整布局、累计资源和内容。无法打开或超限时保留原状态。

所有写者须使用同一锁名，明确获准后才能创建锁。详见[独占与复核](../../docs/crates/trellia-storage.md)。当前无记录写入、发布或恢复决策接口。
