# trellia-storage 独占与复核

[UC-88](../storage.md) · [架构决策](../decisions/ADR-051-storage.md) · [读取示例](../../crates/trellia-storage/README.md)

只读观察可能在锁外失效。以下函数仅尝试已有锁，在锁内核实名字与原对象，并交回释放结果。

```rust
use trellia_storage::{Directory, Fault, LockMode, Name, Object};

fn check(dir: &Directory, previous: &Object) -> Result<(), Fault> {
    let lease = dir.try_lock(&Name::parse("state.lock")?, LockMode::Existing)?;
    lease.directory().recheck(&Name::parse("state.bin")?, previous)?;
    lease.check()?;
    lease.release()
}
```

- Existing 只开已有文件，CreateNew 只建新文件，OpenOrCreate 允许两者。后两者需事先授权。取锁失败仍须检查 Fault.lock_created。锁文件不删除，所有协作方约定相同协议。
- Busy 表示竞争，Conflict 表示新建碰撞。停止本次操作，禁止自动重试。锁应为空普通单链接文件，不能兼作数据名。名字可能因大小写或硬链接指向同一对象。
- Object 用存活的根和文件身份比较。长度及只读属性是观察值，links 重新取数。recheck 不比较字节。布局、角色和原值需另核。长期持锁时保持 Lease 存活，在关键步骤重新 check。
- 显式 release 消耗独占，出错不能保证可立即重开。丢弃 Lease 也尝试解锁，无法回报错误。Directory::sync 在同根执行目录同步，Windows 需要可写目录句柄。失败不降级，成功不构成发布回执。
- 适用于可信专用本地目录。无法识别所有挂载或映射盘。不防御恶意置换，不保证物理掉电安全。应限制同时持有的对象数。
