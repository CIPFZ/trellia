# trellia-storage 独占与发布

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

## 保存一个新记录

宿主在工作线程持锁复查原布局、额度和内容，保留不可变计划副本及请求身份，记下目标。仅在最终获准、不需要中途撤销时调用以下入口。

```rust
use trellia_storage::{Failure, Lease, Plan, Receipt};

fn save_authorized(lease: &mut Lease, plan: Plan) -> Result<Receipt, Failure> {
    lease.put_new(plan)
}
```

- `Plan::new(temp, target, bytes, max_bytes)` 接收两个 Name、完整 Vec 和每次复读上限，拒绝大小写折叠后同名。每次读取独立限量。准备、放行、早清理、正式复读和目录同步前后分别复核字节，宿主计入累计预算。过长或不可信的编码先在宿主拒绝。
- 分步时用 `lease.prepare(plan)` 取得临时名重读结果。检查 `bytes()`、布局和原请求，再由宿主原子裁决。撤销胜出调用 `abort()`，放行胜出调用一次 `publish()`。放行后关闭页面不能撤回。
- 链接后按协议调用一次 `cleanup_temp()` 或保留双名，接着 `verify()` 取得正式字节与对象。宿主核实语义和布局后调用 `confirm()`。拒绝则用 Linked 或 Verified 的 `stop()`，保留未确认事实。丢弃阶段对象不会自动收尾。便捷入口复用以上步骤并选择早清理。

## 结果与恢复

- Failure 同时记录 fault、temp_created、link、publication、cleanup 及可用的对象。NotCalled 或系统明确拒绝 Rejected 为 NotPublished，仍检查临时件及先前建锁事实。Unknown 或 Linked 后失败均为 Unconfirmed。
- Receipt 证明正式名同物、字节一致且同步成功。Retained 表示按流程保留，Failed 或 OwnershipUnknown 另行处理。Windows 删除可能延迟，未能核实移除就不报告 Removed。已确认不等同于可继续写或业务成功。
- 结果丢失或无法排除迟到写时先停写，等原执行者终止。同一访问仍有效时在锁内 check、list、read，逐一核对完整旧布局、名字、存活身份、链接数、字节及允许的变化。完整计划成立且同步成功才可静默接纳。完整旧值还须排除已发布才可判未发布。其他布局保留现场，不回滚、不重发。
- 冷启动仅按当前合法布局恢复，不补造回执，不按跨进程对象编号认证内容。宿主负责幂等、维护和下一次独立授权。不要在窗口、绘制或 FixedUpdate 中等待文件系统。
