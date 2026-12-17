# 验证与性能测量

使用 Git、Python 3.9+、Rust stable、rustfmt、Clippy 和系统编译工具。在仓库根目录运行。Linux 依赖见 [CI](../.github/workflows/ci.yml)。首次使用或锁文件更新后执行 `cargo fetch --locked`。默认离线，命令加 `--fetch` 可先按每个检出的锁文件预取。

## 常用入口

```sh
python3 -B scripts/verify.py check

# 提交后，先获取最新目标分支
git fetch origin main
BASE=$(git rev-parse --verify origin/main)
python3 -B scripts/verify.py pr --base "$BASE"
python3 -B scripts/verify.py full --base "$BASE"
```

| 入口 | 范围 |
|---|---|
| `check` | 允许未提交改动。运行验证器自测、G2 逐位对照、格式、全目标 Clippy、零警告文档、Debug 全工作区测试。Linux、macOS 增加 R1～R5 |
| `pr` | 含上项。对干净提交比较两端 Debug 和 Release 测试，核对保护文件、回放、golden、独立库、功能组合、正常依赖树、Release 示例、模块文档和脚本。需要 Bash 和 zsh |
| `full` | 含 `pr`。macOS 另跑 A2 驱动自测、E1 唤醒和 E2 恢复双构建、E3 微测量、G1 计时和分配探针。其他平台标出缺少的 Mac 证据。可指定必需的专项 |
| `stage1` | 在临时检出运行第一阶段原脚本，独立于当前回归 |

交付时从最终提交建立独立检出，先确认 `git status --short` 为空。比较要求完整、不同的祖先和候选提交。分支落后时先更新候选。指定 `--head <分支完整 SHA>` 时，候选必须是以基线、分支头为有序双亲的试合并。`--base-ref main` 同时核对已获取的 `origin/main`。

`check` 和 `pr` 在所有平台独立运行 `character_player` 的无默认功能和仅 `draw` 两套测试。核对构建产物、启用功能、枚举和执行身份，两套测试不重复计入工作区总数。挥手表用例在启用绘制时额外核对六张图的绑定、握拳与张手的绘制顺序和四边形。随后无窗口运行狐狸目录检查和 66 帧回放，核对 843,776 字节解码量、两条通知及待机终态。明细见报告的 `player-reader`、`player-draw` 和 `player-fox`。

三平台的 `check`、`pr` 和 `full` 都会单独构建 `trellia-story` 的 Release 库。报告中的 `trellia-story-default` 核对默认成员、声明来源和反向依赖，并检查所有目标的正常、构建及开发依赖树。只允许工作区的 `serde` 和 `ron` 及其锁定的传递依赖。更新锁文件时需复核依赖树差异。此检查独立于门面功能组合。

三平台还会独立构建门面默认、无默认、仅 egui、仅 devtools 各自关闭和开启 `story` 的八种 Release 配置，以及 `hello_window` 的两种配置。按 Cargo 实际产物编译旧消费者，并核对 `trellia::story` 可见性、窗口和调试依赖以及默认工作区的全部 Release 示例。只有门面可选依赖章节库，只有 `hello_window/story` 转发该功能。检查包括开发、构建、别名和平台条件声明。

`dialogue-story-debug` 与 `dialogue-story-release` 对照启用功能后的示例库和 `dialogue` 目标，按 Cargo 产物、枚举与实际执行核对原测试和新增阅读、宿主用例，另验启用时的 Clippy 与文档。专项结果不计入默认工作区覆盖量。`check` 单独枚举两种模式的原调用。`pr` 和 `full` 复用默认工作区清单，基线已含此功能时再核对两端的专项清单。原生窗口、真实字体与性能报告仍需单独验证。

## 如何判断结果

每轮创建 `target/verify/<run-id>/`。以本次退出码及新目录中的 `summary.json` 为准。报告包含两端身份、候选树、环境、命令、耗时、用例差异及日志相对路径。`check` 有未提交改动时树 ID 仅标识 HEAD。日志可能含本机路径，仅供本地排查。完成验收后可按 run-id 清理旧报告，`target/verify-base` 为可重建的基线构建缓存。

- `PASS` 表示实际完成，`FAIL` 表示验证失败，`BLOCKED` 表示缺条件，`NOT_REQUESTED` 表示未请求。必需检查缺条件、报告不完整或进程异常均不能通过。缺少 runner 时没有有效的本轮结果。
- `pr` 和 `full` 用临时 Git worktree 枚举基线，候选运行全部用例。按包、目标类型、目标名和测试路径计重。文档测试保留来源、所属项和 `compile_fail` 等类型，忽略行号。检查缺失、忽略、过滤和未完成。迁移优先保留旧入口，确需移除时单列原身份、替代覆盖和评审依据。详见 [ADR-033](decisions/ADR-033-verification.md)。
- 保护 `tests/stage1.sha256`、`tests/tests.txt`、`tests/trace.gz` 和种子 42 快照。执行前后按目标提交核对。回放单线程按 1,800 步和 4,000 步顺序逐行比较。所有入口清除 `TRELLIA_BLESS`。禁止用候选重写预期。
- 三平台的 `check`、`pr` 和 `full` 都在 Debug、Release 各执行一次 G2 对照。临时检出只把动画库的 `src` 还原到 `812fbc99106ce2b3030072bdbfd36b5d4cc6ab22`，两边使用同一份 `g2_compat`、工具链、清单、锁文件与构建配置，分别构建。`G2_COMPAT_DUMP` 的两份输出必须各为 45,593 字节并逐字节相等。摘要中的 SHA-256 仅用于核对当轮结果。缺少参考提交、探针失败、输出不完整均不能通过。普通 `cargo test` 只需源码和依赖缓存。
- 三平台基础检查按 [ADR-037](decisions/ADR-037-animator-host.md) 核对 Animator 所在目录、默认成员集合、反向依赖与桌面功能。单独检查无默认功能库的依赖树并执行测试，再核实桌面 Release 产物。工作区测试中的 egui 输入、DPI、重排和空闲请求检查不代表实机画面、系统唤醒或 GPU 成本。
- 每个引擎库的 README 和 `docs/crates` 下的模块指南限 50 行，至少一个非空、无重复的 `rust` 围栏示例。示例用对应库及其直接依赖编译，改动后还要用新库复验旧文档调用。
- CI 在 Windows 和 macOS 运行 `check`，Linux 运行包含基础检查的 `pr`。PR 用事件基线和试合并，main 推送用前后提交。合入时对照两份 Job Summary 的树 ID。已知验收树时加 `--expected-tree <树 ID>` 强制核对。树不同须重验相关专项。推送前序提交缺失时不能通过比较。

单独运行验证器自测用 `python3 -B -m unittest discover -s scripts -p 'test_verify*.py'`。测试只在临时目录注入故障。

## 专项接入

音频、内存与 Animator 的对照负载、样本有效性和复测条件见 [T5 性能验收设计](performance-t5.md)。

`full --base "$BASE" --probe 名称=脚本.py` 可重复指定。名称使用小写英文、数字、下划线和短横线，以字母开头。`animation`、`text`、`story`、`memory`、`audio`、`window` 分别用于动画、排版、剧情、内存、音频和窗口。脚本由专项提供，需自行检查实际设备、资源加载、样本范围和断言。

验证器用当前 Python 在仓库根目录启动脚本，传入 `VERIFY_RUN`。脚本将诊断写到 stderr，在 stdout 仅返回一个 JSON 对象。成功要求退出码为零、`status` 为 `PASS`、`run` 与本轮一致，且 `evidence` 为非空对象。缺条件返回 `BLOCKED` 和 `reason`。例如用 `--resource text=字体路径` 绑定资源，脚本须读取 `VERIFY_RESOURCE` 指向的文件并返回其 `sha256`。未指定的实机项目不计入通过数。

## 第一阶段复现

```sh
python3 -B scripts/verify.py stage1
```

需 macOS、完整历史和对应依赖缓存。在 `dc1858baa109cf359cf39a8fac200eecb270bfbc` 按原锁文件、原工具核对 109 项输入、两种构建各 361 项测试、5,800 行回放、golden 和 18 份模块示例。工具链变化导致的失败需单列。

旧命令 `python3 -B scripts/verify.py` 在当前目录执行整套历史校验，`python3 -B scripts/verify.py --inputs` 只查当前目录的历史输入。后续开发版本预期会报摘要差异。E3 采样及 E5 构建仍依赖旧入口，请在配套历史检出运行。

## 性能与设备

P2 [独立检出复跑](../scripts/p2/README.md) 按传入基线的实际测试清单检查回归。[验收结果](p2-memory.md) 分列 G1 性能对照、G2 联合验证与 Mac 原生窗口验证。

G3 [探针复跑](../scripts/g3/README.md) 对照 G2 单层、兼容单层、双层回应与频繁替换的整批求值耗时，以及共享结构、每实例字节和稳态分配。[验收结果](g3-acceptance.md) 另列 A1～A10、P1～P6 与原生窗口截图。

`full` 只验证工具和探针可用。正式采样需在同机、同负载下分开预热和测量，保留样本数、单位、分位数与波动。听感、窗口、显示缩放和设备切换需要[单独实测](progress.md)。

| 目的 | 入口 |
|---|---|
| PNG 尺寸预算 | `python3 -B scripts/check_texture_budget.py --max-side 2048 assets` |
| 无窗口帧耗时 | `python3 -B scripts/a2/run.py target/a2-local`，再执行 `python3 -B scripts/a2/summary.py target/a2-local` |
| 持续刷新、静态等待与定时唤醒 | `python3 -B docs/baselines/e2-wake/sample.py sample target/e2-local` |
| 分配和内存、原生窗口、仿射绘制 | [E3](baselines/e3-memory/README.md) · [E5](../scripts/e5/README.md) · [G1](../scripts/g1/README.md) |
