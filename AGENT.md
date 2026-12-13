# Trellia 开发规范

## 1. 范围

Trellia 负责可复用的 2D 引擎能力。游戏规则、美术和关卡属于使用引擎的项目。设计边界见 [SPEC](SPEC.md) 第 1 章，接口变化见[迁移指南](docs/engine-stage-1-migration.md)和[架构决策](docs/decisions/)。

## 2. 开始工作前

- 阅读 SPEC 第 1.2、3.2、12 节、相关模块规格和已采纳的 ADR。区分提案、实验与当前实现。
- 运行 `cargo build --workspace && cargo test --workspace` 确认基线。优先排查已有失败。

## 3. 工作流程

### 3.1 文档维护

- README 只保留项目用途、快速开始和常用入口。模块文档说明调用方式、约束和失败处理。
- 仅在待办或验证范围变化时更新 [待验证事项](docs/progress.md)，删除已解决项。提交历史交给 Git，临时输出放在 `target/`。
- 每项技术结论保留一个权威出处，其他页面直接链接。保留能说明取舍的实测数据、复现命令和回归测试。

### 3.2 模块实现顺序

1. **先写测试**：把 `SPEC.md` 对应章节末尾"测试要求"表格中的每一行写成一个 `#[test]`，此时它们应当编译失败或运行失败。
2. **再写最小实现**：让测试通过，不多写一行。
3. **再写文档**：每个公共项加 `///`；`lib.rs` 顶部 `//!` 写职责、引用的用例编号（`UC-xx`）、明确不负责的事项。
4. **再写 README**：`crates/<name>/README.md`，50 行以内，含一个最小代码片段。
5. 运行第 5 章的完整检查清单。
6. 提交（见 3.4）。

### 3.3 规格未覆盖的情况

1. 先在 `SPEC.md` 中搜索相关关键词，确认确实没有定义，而不是你漏读了。
2. 列出 2 ～ 3 个候选方案，选择**最简单且不违反第 1.2 节任何一条设计原则**的那个。"最简单"的判断标准：公共 API 最少、不引入新依赖、不引入新抽象。
3. 在 `docs/decisions/ADR-NNN-<短标题>.md` 记录（模板见 `ADR-000-template.md`）。编号递增，三位数。
4. 除以下情况外，按选定方案继续实现。

什么情况下**必须停下来向人类提问**而不是自己决定：

- 需要新增 `SPEC.md` 第 1.5 节白名单之外的第三方依赖。
- 发现 `SPEC.md` 内部自相矛盾，且两种解读会导致公共 API 形状不同。
- 某条验收条件在技术上无法达成（例如性能预算），且你已经尝试了至少两种优化。
- 需要删除或修改已有 golden 快照文件。

提问时附上：问题、你找到的 spec 原文位置、你的候选方案与倾向。

### 3.4 提交规范

- 使用 Conventional Commits：`feat(core): …`、`test(gfx): …`、`docs(adr): …`、`chore(ci): …`、`fix(scene): …`。scope 为 crate 短名（去掉 `trellia-` 前缀）或 `ci` / `adr` / `example`。
- 每次提交必须是绿色的（第 5 章检查全部通过）。禁止提交"WIP"或红色状态。
- 提交粒度：一个模块的"测试 + 实现 + 文档"为一次提交；一个 ADR 单独一次提交。
- 提交信息正文（可选）用中文说明"为什么"，不复述"做了什么"。

---

## 4. 硬性规则（违反即为缺陷）

以下规则来自 `SPEC.md`，此处集中列出以便每次快速对照：

### 4.1 依赖与边界

- `trellia-core` 禁止依赖任何其他 `trellia-*` crate，禁止依赖 `egui` / `eframe` / `rodio` / `image`。
- `trellia-assets` / `gfx` / `audio` / `scene` 之间禁止互相依赖（`gfx` 可依赖 `assets`）。
- `eframe` / `rodio` 只能出现在后端 crate。
- 所有 crate `#![forbid(unsafe_code)]`。
- 新依赖必须在白名单（`SPEC.md` 1.5）内，否则停下提问。
- 版本号通过 `cargo add` 获取，禁止凭记忆手写。

### 4.2 确定性（`SPEC.md` 第 12 章）

FixedUpdate 阶段的系统与 `Scene::fixed_update` 中：

- 禁止读 `Time::real_dt`、系统时钟。
- 一切随机来自 `GameRng`。
- 禁止依赖 `HashMap` / `HashSet` 迭代顺序。
- 时长用整数 tick；动画速度用整数分数。
- 浮点比较用显式阈值，禁止 `==`。
- 禁止并行迭代。

### 4.3 范围

- 每个公共类型 / trait / 函数必须能指向 `SPEC.md` 第 2 章至少一条 `UC-xx`。在其文档注释中写明，例如 `/// 对应 UC-12、UC-71。`
- 禁止为"未来可能的需求"预留抽象、泛型参数、trait 方法。
- 禁止实现 `SPEC.md` 1.4 非目标清单中的任何功能，哪怕只是一个空壳。

### 4.4 代码质量

- 非测试代码的资产加载路径禁止 `unwrap()` / `expect()`，用 `Result` 传播到启动阶段。
- 禁止 `static mut`、全局可变状态、`lazy_static` / `OnceCell` 存放可变状态。一切状态在 `World` 中。
- 禁止 `#[allow(...)]` 压制 clippy 警告，除非附带注释说明理由并在 ADR 中记录。
- 测试中禁止 `std::thread::sleep` 或依赖真实时间。

### 4.5 素材与版权

- 演示图像和音频仅使用自制几何占位素材、原创合成音频或明确标注 CC0 的素材，在 [素材清单](assets/demo/SOURCES.md) 登记来源与许可。演示素材的许可范围仅限清单中的文件。
- 新增或替换其他图像和音频时，须核实来源与许可，遵守相同的素材限制。
- 禁止包含任何第三方游戏的角色、美术、音乐、音效，也禁止"仿制"知名角色。示例中的实体就叫 `Turret` / `Walker` / `Projectile`，用方块和圆表示。
- 字体文件必须附带其 LICENSE 文件。

---

## 5. 每次提交前的检查清单

全部通过才能提交：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps          # 零警告
./scripts/check_deps.sh                  # 依赖规则 R1 ～ R5
```

另外人工确认：

- 新增的公共项都有 `///` 文档且引用了 `UC-xx`。
- 本次改动若影响 FixedUpdate 逻辑，`determinism_smoke` 与`lane_demo_determinism` 仍通过；若 golden 变化，停下提问。
- 文档示例、链接和接口行为一致。

---

## 6. 常用命令

```bash
# 构建与测试
cargo build --workspace
cargo test --workspace
cargo test -p trellia-core                       # 单个 crate
cargo test -p trellia-headless --test lane_demo  # 单个集成测试文件

# 运行示例
cargo run --release --example sprites -- --count 1000
cargo run --release --example lane_demo
TRELLIA_ASSETS=./assets cargo run --example lane_demo   # 指定资产根目录

# 日志
RUST_LOG=trellia=debug cargo run --example lane_demo
```

---

## 7. 文件职责速查

| 文件 / 目录 | 你对它的操作 |
|---|---|
| `SPEC.md` | 只读。发现问题写 ADR 或提问，不直接改。 |
| `AGENT.md` | 只读。 |
| `docs/progress.md` | 仅列未解决的问题和待验证范围。 |
| `docs/decisions/ADR-*.md` | spec 未覆盖的决策，追加不修改（修改决策 = 新 ADR 标记旧 ADR 为 superseded）。 |
| `docs/crates/<name>.md` | 每个 crate 完成时写，50 行以内。 |
| `tests/golden/*.snap` | 首次由 `lane_demo_determinism` 生成并人工核对后提交；之后只读，变化需提问。 |
| `assets/demo/` | 占位素材与 `SOURCES.md`。 |
| `scripts/check_deps.sh` | 只读。 |
