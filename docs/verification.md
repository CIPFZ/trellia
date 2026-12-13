# 验证指南

[项目入口](../README.md) · [阶段结果](engine-stage-1.md) · [Mac 原生采样](../scripts/e5/README.md)

## 在新检出目录运行

日常开发使用 Cargo 的工作区测试。以下交接检查面向 macOS 的 Unix 工具链。需要 Git、Python 3.9+、zsh、bash、Rust stable、rustfmt、Clippy 和原生编译环境。首次获取锁定依赖后验证走离线模式，无需图形桌面、游戏目录或历史快照。

```sh
cargo fetch --locked
python3 -B scripts/verify.py
```

- [输入摘要](../tests/stage1.sha256) 固定第一阶段交接点。包括 E6 中 106 个非 README 输入、SPEC、[测试名称](../tests/tests.txt) 和[轨迹](../tests/trace.gz)。早期 E5 快照清单留在历史包中。单查交接点用 `python3 -B scripts/verify.py --inputs`。此检查会识别后续源码改动，日常迭代不应为通过它重写基准。
- 验证工作区格式、Clippy、文档、依赖方向、四示例、门面四组合与独立 core。Debug 和 Release 各核对 361 项名称及次数、零忽略。另在 target 副本中挂载 [E1](baselines/e1-wake/probe.rs) 的 10 个后端对照和 [E2](baselines/e2-wake/probe.rs) 的 2 个集成对照。
- 对比 C1 回放的 4,000 和 1,800 条逐步记录，保留种子 42 的原 golden。不要启用 TRELLIA_BLESS。脚本还检查 18 段模块示例、A2 负载、统计和纹理工具。窗口样例只编译。详细日志见 `target/verify/`。
- [CI](../.github/workflows/ci.yml) 的三平台常规检查与真实设备验收分开。当前缺测见[进度](progress.md)。

## 分项复验

在仓库根执行。第一条只读 PNG 文件头，不验证实际解码或驱动上传。后续采样使用 macOS 进程计数器，各选全新输出目录，避免并行采集。

```sh
python3 -B scripts/check_texture_budget.py --max-side 2048 assets
python3 -B scripts/a2/run.py target/a2-local
python3 -B scripts/a2/summary.py target/a2-local
python3 -B docs/baselines/e2-wake/sample.py sample target/e2-local
```

A2 通过无窗口负载测量外帧，E2 比较持续刷新、静态等待、定时唤醒与活动对照。另见[逐帧分配和内存](baselines/e3-memory/README.md)。E4 的网格候选已撤回，无需装配旧补丁。

## 本机历史快照

完整复算仅限持有 Trellia-E6.tar.gz 的维护者。SHA-256 为 `2072555a35d2565427aa16146759e93b04c6c42319707b0af864479fd235c184`。在仓库外核验后解压，进入 Trellia-E6 目录运行如下命令。不要混用两个目录的脚本或输入。

```sh
shasum -a 256 -c docs/baselines/e6-delivery/payload.sha256
shasum -a 256 -c docs/baselines/e6-delivery/sources.sha256
python3 -B docs/baselines/e6-delivery/records.py
```

该路径复算既有 E5、E5.1 记录和原补采测试，不打开新窗口。历史设备信息、构建日志、旧实验补丁和阶段性哈希不随当前 Git 交付。快照中的 Git 状态审计仅适用于当时工作树。
