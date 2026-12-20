# trellia-storage

[UC-88](../../docs/storage.md) 的本地单记录存储。应用直接依赖此包，在工作线程中传入已有、可信、专用的本地绝对目录。只读观察不创建锁。下面读取由宿主选定的记录。

```rust
use trellia_storage::{Directory, Fault, Name};

fn read_selected(root: &std::path::Path) -> Result<Vec<u8>, Fault> {
    let dir = Directory::open(root)?;
    let record = dir.read(&Name::parse("state.bin")?, 65_536)?;
    Ok(record.bytes().to_vec())
}
```

单次读取和列举的上限各自独立。调用方验证完整布局、累计资源和内容。无法打开或超限时保留原状态。

所有写者须使用同一锁名，明确获准后才能创建锁。在锁内复查后，可用 `Lease::put_new` 一次发布新名字，或用 `prepare` 分步放行。操作没有覆盖或自动重试选项。链接结果未确认时停写，宿主负责按完整布局静默核实。详见[独占与发布](../../docs/crates/trellia-storage.md)。
