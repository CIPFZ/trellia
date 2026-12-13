# ADR-013 暂停来源、调试单步与帧边界

- 编号为 ADR-013
- 标题为独立持有暂停原因，在固定边界决定模拟和提交顺序
- 日期为 2026-12-12
- 提案，最终方案见 [ADR-014](ADR-014-simulation-control-and-frame-order.md)

## 背景

[暂停回归测试](../../crates/trellia-headless/tests/b3_pause.rs)覆盖多来源暂停和单步。UC-11 要求暂停时模拟停止且 UI 可交互，UC-71 要求可调试单步。[SPEC §4.6](../../SPEC.md) 规定单步“无视 paused 执行恰好 1 tick 后复位”，[ADR-003 第 5 项](ADR-003-core-api-details.md)还规定“无论是否暂停”。旧行为符合这两条，但共同的暂停位无法表达单步许可。只有场景收到阻挡时，全局动画和变换仍会推进。

SPEC §8 要求在 “PostUpdate 末尾” 切换场景，§6.6 要求清空在 “Render 首个”。[ADR-006 第 3、5 项](ADR-006-audio-scene-devtools-details.md)允许晚注册的请求顺延并要求特定插件顺序。两种时序已在换序测试中出现。建议按以下规则修订。

## 决策建议

### 1. 各来源独立持有，core 统一决定是否推进

在每个 App 的 World 中放一份 SimulationControl。Time 保留时钟读数，去掉可任意写入的 paused 和 step_once。以下为拟议接口，名称用于评审。普通调用者只需读原因、改调试暂停或请求一次单步。

```rust
// trellia-core，UC-10、11、71
pub struct PauseReasons {
    pub debug: bool,
    pub scene: bool,
    pub focus: bool,
}
impl SimulationControl {
    pub fn reasons(&self) -> PauseReasons;
    pub fn is_paused(&self) -> bool;
    pub fn set_debug_paused(&mut self, paused: bool);
    pub fn pending_debug_pause(&self) -> Option<bool>;
    pub fn request_step(&mut self);
    pub fn step_pending(&self) -> bool;
    pub fn set_pause_on_focus_loss(&mut self, enabled: bool);
    // 仅供 ScenePlugin 发布提交后的汇总，无需 core 引用 SceneStack
    pub fn set_scene_policy(&mut self, freezes: bool, blocks_step: bool);
}
// trellia-scene，在 Scene 上新增一个有默认值的方法，UC-11、61
fn freezes_simulation(&self) -> bool { false }
```

| 来源 | 设置与解除 | 生效时点 |
|---|---|---|
| 调试 | 面板或程序调用 set_debug_paused。只改 debug，同批多次设置取最后值。按钮显示自身状态，另列所有生效原因 | 帧准备时消费先前请求。此后普通系统、面板发出的请求下一帧准备时生效 |
| 场景 | 两个示例的 PauseScene 返回 true。ScenePlugin 在最终栈上对 freezes_simulation 取任一为真，清空栈则为假 | Startup 首次提交后立即发布。普通提交后更新读数，影响下一次模拟决策。单批先弹后压不产生中间恢复 |
| 失焦 | 默认关闭。开启时以 B2 Input 的焦点为准，失焦置位，恢复或关闭策略只清 focus。失焦取消按住始终执行 | 准备时处理本批有序焦点变化。同帧失焦又恢复时以末态显示，开启策略时本帧丢弃跨越失焦的时差并拒绝单步 |

`is_paused = debug || scene || focus`。reasons 返回已生效的只读副本，待处理请求另存。pending_debug_pause() 仅用于展示与核对尚未消费的调试请求，None 表示没有新请求。面板不再每帧复制回写整份 Time。保留 time_scale 的现有范围和用法，0 倍速不授予调试单步权。场景在栈内保持冻结声明稳定，切换声明通过栈命令完成。在 with_stack 持有的栈上计算汇总，不在生命周期回调内重新借用已取出的 SceneStack。

保留三个独立维度。blocks_update_below 只截断下方的 fixed_update 和 update，blocks_draw_below 决定可见范围，freezes_simulation 才冻结全部固定系统。另将栈底以上任一阻挡下层更新的场景汇总为 blocks_step。即使该层不要求全局冻结，也禁止调试单步穿过该层。底层 Battle 自身默认阻挡不能禁止自己单步。此规则对多层可玩场景较保守，评审后应以专门用例锁定。无场景插件时两项均为假。

### 2. 每个外帧只裁决一次

先合并已提交的原因，再取走单步请求。同批多个请求合并为一次，无论执行还是拒绝都不重放。表中顺序从上到下，先匹配者生效。UI 禁用无效按钮只提供提示，core 仍要校验程序直接发出的请求。

| 准备完成时的条件 | 固定 tick 数 | 累加器与单步 |
|---|---:|---|
| 菜单冻结、策略性失焦或本帧跨越受保护的焦点切换 | 0 | 保留余量，拒绝单步 |
| debug 为真、有单步且无 blocks_step | 1 | 忽略墙钟和缩放，保留余量，保持 debug |
| debug 为真，其余情况 | 0 | 保留余量，拒绝被挡的请求 |
| 本次准备才解除最后一个暂停原因，或收到后端明确的休眠恢复信号 | 0 | 本次模拟增量为 0，保留余量，拒绝运行态单步 |
| 连续运行 | 0～5 | 即使有单步也按正常时差推进，消耗无效请求 |

同批“调试暂停 + 单步”可走一次，“调试恢复 + 单步”在没有其他原因时也不能强制走一步。Esc 仍在 Update，打开菜单前本帧已决定的 tick 不回滚，关闭菜单前的单步仍被挡住。若在准备时尚无菜单，之后 Update 才请求打开，本帧按准备时快照执行。任何固定系统发出的请求均不截断已经计划的多 tick 批次。

**区分时差的归属。** 进入准备时先保存上次场景提交后的有效状态，再施加本批调试和焦点请求。若这次从冻结变为运行，输入的 dt 横跨暂停期，整段不计入模拟。允许在没有精确解除时间戳时少算至多本次采样中恢复后的那部分。若菜单在上一帧 PostUpdate 已解除最后一个原因，当帧 dt 已在冻结分支丢弃，下一帧正常计时。不能按“上一帧零 tick”判断恢复，否则高刷新率会丢帧。没有暂停转换的系统休眠应由后端在明确的恢复通知上重置采样基点或标注一次时差中断。无信号时沿用普通过载处理，不用任意秒数猜测休眠。

- 正常累加 `max(real_dt, 0) × clamp(time_scale, 0, 4)`。保留 60 Hz、1e-5 秒容差与五次上限。按现有代码，第五步后若仍够整 tick 则舍弃全部剩余量，否则保留小数。5.5 tick 留 0.5，6.5 tick 清零。分别记录被舍弃的墙钟时差和过载丢弃的缩放后秒数。
- 冻结时不做全局 prev_pos 同步，不改 fixed_tick、累加余量、alpha、动画和战斗计时。每个获准 tick 沿用同步、计数、FixedUpdate、ECS 提交的顺序。时间只在调度处换算，FixedUpdate 不读真实时间。Update、UI 与绘制继续，保持 B2 的事件顺序、取消、UI 归属和下一次战斗 tick 消费意图的规则。
- 保留 ADR-003 第 6 项。`App::step_ticks(n)` 为纯模拟入口，首次仍执行 Startup，此后精确执行 n 个常规 tick，沿用场景派发规则。绕过帧暂停、单步请求、墙钟和五次上限，不消费待处理请求，不翻页输入或事件，不运行普通 PostUpdate、绘制与 UI，不改变 frame 和累加余量。不能用它实现面板 Step。

### 3. 固定引擎边界，保留普通系统注册顺序

建议 core 增加 `App::set_boundary(slot: FrameBoundary, system: System)`，沿用 `fn(&mut World)`。下表中五个具名位置各允许一个插件安装，缺席即跳过，重复安装在构建期明确报错。core 只负责调用，不引入 scene、gfx、egui 或 devtools 类型。普通 Stage 保持注册顺序和原有枚举，无需依赖图。

| 顺序 | 位置与责任 |
|---|---|
| 启动一次 | 保留 Startup 初始化批、初始 on_enter、初始栈策略发布和 Startup 末 ECS 提交。初始 on_enter 的新场景请求保留到首次常规提交。首次 step_ticks 也走初始化 |
| 帧准备 | 交换事件，写原始 real_dt 和 B2 输入。gfx 在 `PrepareInput` 更新视口和逻辑坐标一次。core 合并控制与焦点，决定本帧模拟预算。随后普通 First、PreUpdate 执行，不再临时改本帧预算 |
| 固定与可变更新 | 0～5 次 tick，计算 alpha，再执行 Update 和全部普通 PostUpdate。保留动画在需要读取其事件的固定系统之前注册的约束 |
| 场景提交 | scene 在 `CommitScenes` 一次取出队列，按 FIFO 执行并发布最终栈策略。随后统一应用本帧 ECS 命令，含生命周期回调生成的 ECS 命令。回调看不到尚未提交的延迟 ECS 变更。回调中新发的场景命令留给下一批 |
| 绘制开始 | gfx 在 `BeginRender` 清空一次 DrawList，随后执行全部普通 Render。场景与精灵保留提交次序，同层同 y 的顺序仍可受注册顺序影响 |
| 绘制结束 | devtools 在 `FinishDraw` 消费调试形状，然后在 `CollectStats` 读取最终命令数、实体数、栈与本帧实际执行的 tick 数。core 结束帧并递增 frame |
| 后端 | 窗口与无窗口读取同样的 DrawList 排序结果，沿用 layer、sort_y、seq，避免重复排序。随后运行 UI 钩子、消费音频。UI 的场景命令等下一次常规提交。egui 重排不重复模拟或重复消费单步 |

保留 Push 的下层 on_pause 与新层 on_enter，Pop 的 on_exit 与下层 on_resume，Replace 只退出旧顶并进入新顶，Clear 自上而下退出。批末空栈请求退出。切换回调是场景通知，不能再通过它们无条件恢复全局时间。场景 UI 在场景提交后运行，故 UI 继续请求仍能在下一帧零 tick 时提交。

建议 core 按本次 frame 的实际循环次数记账，避免两帧间的纯模拟调用污染 ticks/frame。面板 FPS 仍取最近 60 帧真实间隔，保持与后端 CPU 时间分开。冻结时继续 UI 更新，若以后改为按需重绘，需分别验证窗口输入唤醒、UI 动画、音频消费和恢复时差，本提案不改变原生重绘频率。

## 后果与迁移清单

开发期建议一次迁移可写布尔字段的所有仓内调用者。外部使用者需要按来源选择对应入口，旧布尔值没有足够的信息自动转换。以下各项均待批准。

| 顺序 | 受影响处与旧约定 | 迁移与验收 |
|---|---|---|
| 1 | SPEC §4.6、§4.11、§9，ADR-003 第 5 项 | 仅取代无条件单步和暂停写入规则。保留容差、上限、单步不改余量和第 6 项纯模拟。修改 core Time、App 和门面导出。原 paused_skips_fixed_update、step_once_runs_exactly_one_tick 走调试请求 |
| 2 | scene、lane_demo、sprites、devtools | 删除菜单 on_enter/on_exit 对 Time 的写入，改为冻结声明，保留其他生命周期逻辑。调试写入迁移到 set_debug_paused 和 request_step，读合并状态用 is_paused，读单个来源用 reasons。迁移 sprites 的 devtools_step_advances_one_tick_while_paused 及示例说明 |
| 3 | B3 暂停测试与策略验证 | 原测试写入助手改发请求，准备前检查请求已排队，准备后检查有效原因及执行后果。提供只读 step_pending() 供检查，不恢复可写字段。原先写入后立刻读 paused 的断言改为区分待生效与已生效。恢复 8 项目标，补同批请求换序、重复单步、只遮挡时拒绝单步、Replace/Clear、失焦开启及同帧恢复、无窗口与窗口对照 |
| 4 | SPEC §3.4、§4.1～4.3、§6.6、§8、§9、§11，ADR-003 第 2 项、ADR-005 的清屏顺序说明、ADR-006 第 3、5、6 项 | 将普通 First 的视口转换、普通 PostUpdate 的场景提交、普通 Render 的清空、调试消费和统计迁移到固定位置。晚注册的 PostUpdate 请求将提前一帧生效，依赖旧时序的系统应明确延迟入队。排序沿用后端读取。恢复 3 项换序目标，补首帧视口、ECS 可见性、纯模拟与统计混用、无可选插件的对照 |
| 5 | 全工作区与发布说明 | 批准实施后更新规格、ADR 状态、README 和接口示例。移除获批目标的 ignore，完成 Debug、Release 全量、B2 全部输入回归、确定性、原 golden、依赖边界及 A2 同口径对比。若有快照差异先定位首个分歧。Rootguard 单独排期 |

## 替代方案

- 菜单进入时保存旧 paused，退出时恢复。暂停期间调试操作与失焦变化会丢失，嵌套关系也难从旧值解释。
- 每个来源领取可释放的暂停令牌。需要额外管理重入、遗失、重复释放与诊断。当前三个来源都有明确所有者，场景栈足以推导嵌套状态。
- 靠插件注册说明或系统优先级约定清空与提交顺序。用户仍可在末尾添加系统，现有换序反例会重新出现。固定少数边界对普通系统的影响更容易验证。
