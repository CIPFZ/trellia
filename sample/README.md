# 无窗口存档示例

本例按 [UC-88](../docs/storage.md) 调用 [trellia-storage](../docs/crates/trellia-storage.md)。它是独立 Cargo 项目，只使用公开接口。保持 `sample/` 和 `crates/` 同级。从 `sample/` 执行以下命令，离线构建需要本机已有 Rust 和锁文件所列的依赖缓存。

```sh
export CARGO_NET_OFFLINE=true
export CARGO_TARGET_DIR="$(pwd -P)/target"
cargo build --locked
cargo test --locked
bin="$CARGO_TARGET_DIR/debug/noval-sample"
dir=$(mktemp -d "$CARGO_TARGET_DIR/world.XXXXXXXX")
"$bin" save "$dir" event
"$bin" load "$dir"
"$bin" save "$dir" none
"$bin" load "$dir"
```

每次调用都启动一个新进程。只用可信本地专用目录的绝对路径，路径不能经过符号链接。请勿指向实际游戏或资料目录。第一次保存应返回 `Confirmed g1.txt cleanup=Removed`。第一次冷启动输出 `v1 1 grove-v1 10 41 grove-v1:10:gift-paid`，下一行为 `effects=0`。

## 记录与调用顺序

- 这两个合成样本演示有、无事件快照。每代一行 ASCII，以 LF 结尾。字段依次为版本、代号 n、章节、时刻 10n、金币 40+n 和事件状态。事件与世界同章同时刻，`gift-paid` 表示已发放，`-` 表示没有快照。第二次冷启动应读到 `v1 2 grove-v1 20 42 -`。恢复只构造世界，不派发事件。输出的 `effects=0` 描述此示例的行为，未接入游戏或实际支付。
- `save` 是一次明确授权。保留 `Directory`、锁对象和每代 `Record` 的身份及原字节。只在原目录为空时允许创建 `state.lock`，否则使用已有锁。取得独占后重新列举并逐项比较。锁须为空，所有项均为单链接普通文件。独占有效且旧观察仍相符时只调用一次 `Lease::put_new`。临时件、链接、复读、同步及清理由库处理。
- `load` 不建锁。非空目录使用已有锁，按代号逐条解码并与该代合成规则、规范编码对照，全部通过才返回最新世界。它不能追认前一次请求的结果，也无法鉴别被整体替换的另一份合法样本。
- 稳态最多 4 项，含固定锁和连续的 `g1.txt` 至 `g3.txt`。发布中允许库短暂多用一个 `state.tmp` 名字。每份最多 128 B，正式记录总计最多 384 B。一次保存最多两次观察，每次最多 3 份，当前库一次发布至多复读 6 次，按每读多探测 1 B 保守计入共 1,548 B 读取预算。满三代仍可读取。

## 重现竞争

`cargo test --locked --test process save_cold_load_compete` 自动用管道复现。手动操作时先另建空目录，三个终端传入同一绝对路径。C 运行 `save DIR event wait`，看到 `OBSERVED 0` 后暂停。A 运行 `save DIR event hold`，看到 `LOCKED 0` 后可另起一次保存验证 `Busy`。向 A 输入 `go` 并回车，等它确认并退出。B 运行 `load DIR` 校验完整内容。最后给 C 输入 `go` 并回车，预期 `Conflict`，没有第二代。两道屏障均立即刷新标准输出，只接受标准输入的 `go\n`，EOF 取消。持锁暂停仅供实验。

## 故障处理

成功退出码为 0。其余情况退出码为 1，诊断写入标准错误。所有分支均不自动重试、换号、覆盖、删除或补发效果。

| 结果 | 调用方处理 |
|---|---|
| `Empty`、`Cancelled` | 无记录或已取消。若已取锁，保留锁文件。 |
| `Busy`、`Conflict` | 当前独占被占用，或观察已失效、目标被占。停止该请求。下次保存须重新观察并单独授权。 |
| `Capacity` | 拒绝额外项、超长内容或第四代。保留原目录。 |
| `Corrupt`、`UnknownVersion`、`ChapterMismatch`、`EventMismatch` | 拒绝整份恢复和追加。保留数据供检查或另行迁移。 |
| `InvalidLayout`、`InvalidLock`、残留临时件 | 停写并检查现场。即使临时件为空也不认领。 |
| `Denied`、`Unsupported`、其他 I/O 错误 | 检查权限及本地文件系统能力。查看阶段、系统错误及 `lock_created`，若还带有发布结论则以该结论为准。 |
| `NotPublished` | 本次未发布。仍核查是否建过临时件及清理结果。 |
| `Unconfirmed` 或进程失联 | 停写，等原写者结束。保留计划与现场，核对全部旧值和允许变化。冷启仅能查看当前合法记录，不能据此判定原请求成功或失败。 |
| `Confirmed` 同时有 `MaintenanceRequired` | 本次仍为成功。清理或释放异常须停写检查，不能重发。 |

每个进程只处理一条命令。跨进程停写由调用者负责，示例没有持久事务日志。目录同步不能证明物理掉电安全。
