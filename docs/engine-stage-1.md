# 第一阶段结果与决策索引

[上手](../README.md) · [迁移](engine-stage-1-migration.md) · [验证](verification.md) · [原始规格](../SPEC.md)

2026-12-13。九个模块保持原依赖方向，规则层独立。ADR 001～011 是起点，涵盖 ECS 类型、依赖例外、插件、加载辅助、排序、字体和音乐。旧记录中的状态反映写作时点，后续裁决按下表取舍。

| 阶段 | 已交付行为及证据 | 裁决 |
|---|---|---|
| A | 固定规则层边界。A2 建立独立 Release 进程、帧时间分位数和内存基线 | [依赖细则](decisions/ADR-002-dependency-rules-clarification.md) |
| B2 | [输入顺序和归属](engine-stage-1-b1.md)，补齐混合回放失焦恢复和按钮捕获取消 | [012](decisions/ADR-012-ordered-input.md) |
| B4 | [多来源暂停、单步和统计](engine-stage-1-b3.md)，视口更新提前到 First 前 | 013 提案以 [014](decisions/ADR-014-simulation-control-and-frame-order.md) 为准 |
| <a id="c2"></a>C2 | [事件有效期](engine-stage-1-c2.md)，保留两页通道，动画切换到固定步 | 015 由 [016](decisions/ADR-016-tick-event-lifetime.md) 和 017 分别裁决 |
| <a id="c3"></a>C3 | [战斗事实与音效](engine-stage-1-c1.md)，封存和首遍消费补充 014 | [017](decisions/ADR-017-lane-facts-and-audio-delivery.md) |
| <a id="d1"></a>D1 / <a id="d2"></a>D2 | [图集绑定和失败登记](engine-stage-1-d1.md) | 018 提案由 [019](decisions/ADR-019-clip-atlas-binding-and-registration.md) 收敛 |
| <a id="d3"></a>D3 / <a id="d4"></a>D4 | [纹理限制与预检](engine-stage-1-d3.md) | 020 提案以 [021](decisions/ADR-021-texture-preflight-and-fallback.md) 为准 |
| <a id="d6"></a>D5 / D6 | [像素生命周期和分组准备](engine-stage-1-d5.md) | 022 的只读方案按 [023](decisions/ADR-023-readonly-layout-and-timing.md) 实施 |
| <a id="e2"></a>E1 / E2 | [冻结时等待和中断恢复](engine-stage-1-e1.md) | 024 的等待方案按 [025](decisions/ADR-025-frozen-window-repaint.md) 实施 |
| <a id="e4"></a>E3 / E4 | [分配及网格试验](engine-stage-1-e3.md)，生产路径保持试验前版本 | 026 其余建议未实施，[027](decisions/ADR-027-sprite-mesh-reservation.md) 仅批准试验，候选撤下 |

## 原生实测边界

E5 的 Mac 原生自动组按 12 组首测和 5 组补测合并，排除首次受干扰的进程。Apple M6、macOS 27.2.1、Glow，活动组每轮预热至少 10 秒，采集至少 30 秒，以下均为历史数据。帧耗时取下一次回调返回的上次 CPU 提交时间，各轮 p99 取中位数。

| 活动场景 | 当前帧数 | 原版 / 当前 p99（ms） | 当前最大（ms） | 当前达到参考值 |
|---|---:|---:|---:|---:|
| 1,000 精灵 | 9,807 | 1.166 / 1.139 | 1.626 | 0 帧 ≥ 4 ms |
| 种子 42 战斗 | 9,470 | 1.009 / 1.049 | 1.855 | 0 帧 ≥ 2 ms |

战斗 p99 略升，前台和轮次有差异，不推断普遍提速。持续、静态、250 ms 定时暂停各测约 60 秒，单核 CPU 分别为 10.458%、0.745%、2.788%，进程中断唤醒 3,646、26、935 次。静态 4 个根 UI 帧含采样起点，定时 240 个周期齐全。每种策略各一轮。真实纹理上限报告 16,384，合成收紧至 1,024 再恢复，三次色块读回符合预期。

E5.1 三次正常退出，共 69,281 条记录，其中 16 条仅执行 logic。三次调试单步各走一步。Esc 恢复首帧停在 tick 404，两次明确隐藏后的首帧均未补时。塔防两次失败重开未穿透 UI。两次超时已排除。可听体验、胜利重开和其他设备见[缺测清单](progress.md)。

## 交接边界

E6 从 943 文件快照复建，另用 115 个源码、说明、素材和测试输入单独构建。原快照含 37 个当时未跟踪的输入。E7 保留六个新增生产模块、31 个新增测试及辅助文件和旧输入映射删除。历史快照及原始散列留在本机，当前回归独立于历史包。原 SPEC 和既有 ADR 保持原文。
