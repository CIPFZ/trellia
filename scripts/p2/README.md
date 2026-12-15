# P2 复跑

macOS、Python 3.9+、系统编译工具和已缓存的锁定 Rust 依赖。在候选根目录执行。各检出只在自己的 target 下写入产物。再次运行会覆盖同名日志或测量，避免与其他构建或采样并行。

## 回归检查

BASE 指向本次合入的 main 提交的干净独立检出。脚本用该提交对照受保护文件，按实际测试名和重复次数检查 Debug、Release，允许新增测试。标准输出与诊断（同名文件加 .err）分开，按测试汇总核对清单，逐行对照两种构建的回放。另检查文档、Clippy、格式、依赖、示例和四种门面组合。

```sh
python3 scripts/p2/check.py "$BASE" "$PWD"
```

## 历史性能对照

PERF_BASE、PERF_NEW 分别指向 `5481e51`、`cee3bea` 的独立检出。两边使用同一套探针。

```sh
TOOL="$PWD/scripts/p2"
(cd "$PERF_BASE" && python3 "$TOOL/build.py")
(cd "$PERF_NEW" && python3 "$TOOL/build.py")
P2_GROUPS=21 python3 "$TOOL/run.py" "$PERF_BASE" "$PERF_NEW" >"$PERF_NEW/target/p2/run.log"
```

- run 可追加 time、life 或 long 单独复测。time 默认 7 组，按 AB、BA 交替，独立进程。summary.csv 是每组 64 帧预热后 1,000 帧的分位数中位数、组内时间合计的中位数和 P95 范围，单位 ns。分配另用 E3 的链接观察器，三个稳态样本须一致。计入 realloc 的目标字节，free 只计显式释放，不含标记和稍后销毁的 Painter 输出。
- 每帧重建相同命令。push 含清空，sort 为本次首次排序，both 为两者合计，copy 为已排序切片深复制。draw 从清空到实际 Painter 提交完毕，含纹理检查，不含复制、外帧、三角化与 GPU。长测直方图每格 10 ns，末格含所有 ≥1 ms 帧。先执行独立的 32,768→65 峰后容量试验，长测 RSS 也含其留存。
- life 每组预热 20 轮，再运行 100 轮。life-*.csv 各列为轮次、活跃资产数、RGBA 字节、绑定数、收尾资产数、RGBA 字节、绑定数、egui 非字体引用数、累计解码、set、free 和 RSS 字节。close 每轮重建上下文，set/free 只计该轮重建前的增量。long.csv 每秒记录 RSS。峰值取 wait4。
- 加长混排复核时，在两个构建命令后都加 `--focus`，再运行 `python3 "$TOOL/run.py" "$PERF_BASE" "$PERF_NEW" focus`。focus.csv 含 15 对各 10,000 帧，排除分配插桩。

有桌面的 Mac 上执行 `python3 scripts/p2/build.py --window && target/p2/window`。应依次出现红、蓝、红、绿、蓝，左侧普通精灵和右侧仿射图片位置固定。自动核对两处中心颜色并保存五张 target/p2/frame-*.ppm，完成后关闭。启动前不要缩放窗口。设备显存和 GPU 完成时间仍需单独测量。

[测量与兼容结果](../../docs/p2-memory.md)
