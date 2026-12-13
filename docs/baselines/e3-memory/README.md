# 分配与常驻内存

[测量结论](../../engine-stage-1.md#内存与批处理) · [原始统计摘要](summary.txt) · [常规检查](../../verification.md)

macOS，需原生编译工具、Python 3 和已缓存的锁定依赖。在仓库根运行 `zsh docs/baselines/e3-memory/sample.sh`。采集约九分钟，编译时间另计。脚本在 target/e3 下新建目录，在临时副本采集容量和分配，不改生产文件。

`python3 -B docs/baselines/e3-memory/report.py 采样目录` 可复算新数据。区分未插桩帧时间、分配探针计数、退出场景后的可复用容量与进程 RSS。历史摘要和本机旧包配套，无法据此估计显存。
