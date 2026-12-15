# G3.7 复跑

macOS、Python 3.9+、系统编译工具和已缓存的锁定 Rust 依赖。BASE 为 G2 已合入的 main 提交（`812fbc9`）的干净独立检出，在候选根目录执行。各检出只在自己的 `target/g3/probe` 下写入产物，测量期间不要并行构建或采样。

```sh
TOOL="$PWD/scripts/g3"
(cd "$BASE" && python3 -B "$TOOL/build.py")
python3 -B "$TOOL/build.py"
python3 -B "$TOOL/run.py" "$BASE" "$PWD" time memory open
```

- build 复制检出，把 `anim.rs` 作为 trellia-animation 副本的二进制，候选另把 `open.rs` 作为播放器副本的二进制。plain 不插桩，alloc 与 open 链接 `live.c` 观察器。观察器沿用 E3 的两级命名空间做法，另记录 `malloc_size`，按区段算存活字节。
- time：每个进程预热 2 秒后连续测量 `G3_SECS`（缺省 60）秒，1 ns 直方图记录整批实例每帧的推进、标记、局部合成与世界姿态。场景 g2 为旧单片段 Player，在两边运行即 G2 与 G3 兼容单层对照；dual 为双层持续回应，interrupt 为每 10 帧主动替换，rehearse 为静默带姿态预览，retry 为每帧先以溢出放置失败、再以原输入安全重试。双层场景使用带姿态的原子提交入口。每组 1、100 个实例，各 20 关节、20 插槽。`G3_ROUNDS`（缺省 3）轮，每轮轮换顺序，报告每轮帧数、三轮分位数中位数、P95 范围与 wait4 峰值 RSS。
- memory：旧入口与 1、10、50 个片段的共享结构、每实例字节，预热后 10,000 帧稳态分配，包括有无标记、静默预览与失败重试，另测两批各 10,000 次替换。
- open：同一目录打开、释放 20 轮的存活字节与 RSS。系统不允许读取进程 RSS 时该列标为 NA，仍核对 20 轮分配与释放。`canonicalize` 的路径缓冲由 libSystem 内部申请，只在释放时可见，每轮 7 × 1,024 B。

不含 G1 命令生成与提交、GPU 和设备等待，前者见 [P2 结果](../../docs/p2-memory.md)。[G3 验收结果](../../docs/g3-acceptance.md)
