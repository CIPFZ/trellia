# 测试与性能测量

## 日常检查

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo doc --locked --workspace --no-deps
./scripts/check_deps.sh
```

依赖检查脚本需要 Bash 和 Python 3。[CI](../.github/workflows/ci.yml) 在 Linux、macOS 和 Windows 上运行 Rust 检查。窗口行为和设备兼容性需要[单独实测](progress.md)。

## 确定性回归

在 macOS 上安装 Git、Python 3.9+、zsh、Bash、Rust stable、rustfmt、Clippy 和系统编译工具。在仓库根目录运行：

```sh
cargo fetch --locked
python3 -B scripts/verify.py
```

脚本离线校验[输入文件](../tests/stage1.sha256)，构建示例及功能组合，检查模块示例，并在 Debug 和 Release 下对照[测试清单](../tests/tests.txt)和 [5,800 步回放](../tests/trace.gz)。[唤醒测试](baselines/e1-wake/probe.rs)和[恢复测试](baselines/e2-wake/probe.rs)在临时副本中运行。日志位于 `target/verify/`。

只查文件差异用 `python3 -B scripts/verify.py --inputs`。修改源码可能触发摘要不匹配。先核对差异，保留原始基准和种子 42 的 golden 快照，勿启用 `TRELLIA_BLESS`。

## 性能测量

P2 [独立检出复跑](../scripts/p2/README.md) 按传入基线的实际测试清单检查回归。[验收结果](p2-memory.md) 分列 G1 性能对照、G2 联合验证与 Mac 原生窗口验证。

以下命令在仓库根目录运行。性能采样使用 macOS 计数器，每次选新的输出目录，避免同时运行其他采样。

| 检查目标 | 命令或指南 |
|---|---|
| PNG 尺寸上限，只读文件头 | `python3 -B scripts/check_texture_budget.py --max-side 2048 assets` |
| 无窗口帧耗时 | `python3 -B scripts/a2/run.py target/a2-local` |
| 汇总帧耗时 | `python3 -B scripts/a2/summary.py target/a2-local` |
| 持续刷新、静态等待与定时唤醒 | `python3 -B docs/baselines/e2-wake/sample.py sample target/e2-local` |
| 逐帧分配和内存 | [内存采样](baselines/e3-memory/README.md) |
| 窗口交互与 CPU 提交耗时 | [Mac 原生采样](../scripts/e5/README.md) |
