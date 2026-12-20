# Trellia 接口迁移

从 `24c4d71` 升级 · [引擎行为](engine-stage-1.md) · [原 SPEC](../SPEC.md)

**升级先查四处。** 替换旧鼠标事件构造，移除对 `Time.paused / step_once` 的访问，给手工片段补图集绑定，逐个检查 `AnimationEvent` 的注册及读写通道。最后一项可能编译通过、运行时才报错。

## 模块与接口

门面默认开启 `egui`、`devtools`，可各自关闭。关闭窗口功能后 scene、headless 仍使用 egui 类型。独立规则层直接依赖 `trellia-core`。`trellia::prelude` 新导出 `GameInputEvent`、`SimulationControl`、`PauseReasons`、`FrameBoundary`、`TickRecord`。只读图集从 `trellia::gfx` 导入，图片校验从 `trellia::assets` 导入，窗口能力和刷新策略从启用 egui 的 `trellia::egui_backend` 导入。`run_egui`、`RunConfig`、`run_headless` 保留。

## 从原规格查现行接口

[SPEC](../SPEC.md) 保留 v1 设计。下表按原章节列出已落地的变更，替代范围以对应决策为准。新增的独立包和工具单列，避免把设计提案当作可调用接口。

| 原章节 | 现行用法与决策 | 回归用例 |
|---|---|---|
| §4.9、6.1、11.2～3 输入 | [ADR-012](decisions/ADR-012-ordered-input.md) 保留事件位置与顺序，坐标转换时点见 ADR-014。[ADR-049](decisions/ADR-049-window-input-cancellation.md) 增加有序取消 | [混合输入与回放](../crates/trellia-headless/tests/b1_input.rs) |
| §3.4、4.6、4.11、6.6、8、9、11 调度 | [ADR-014](decisions/ADR-014-simulation-control-and-frame-order.md) 用 `SimulationControl` 管理暂停来源和单步，用 `FrameBoundary` 固定提交顺序 | [暂停](../crates/trellia-headless/tests/b3_pause.rs) · [帧边界](../crates/trellia-devtools/tests/b3_schedule.rs) |
| §4.5、6.5～6 事件 | [ADR-016](decisions/ADR-016-tick-event-lifetime.md) 保留双缓冲。动画事件改用固定步通道 | [生命周期](../crates/trellia-core/tests/tick_events.rs) · [跨帧回放](../crates/trellia-headless/tests/c1_lane.rs) |
| §5.1、6.3 图片与绘制 | [ADR-032](decisions/ADR-032-draw-and-image-lifetime.md) 句柄限所属表使用。同表同尺寸换图用 `replace_images`，缓存同时核对句柄与版本 | [图片版本](../crates/trellia-assets/tests/p2_images.rs) · [缓存释放](../crates/trellia-egui/src/p2_tests.rs) |
| §5.2、11.2 纹理 | [ADR-021](decisions/ADR-021-texture-preflight-and-fallback.md) 区分准备期预检失败与提交时降级 | [解码](../crates/trellia-assets/tests/d4_image.rs) · [提交](../crates/trellia-egui/tests/d3_textures.rs) · [预检](../crates/trellia-egui/src/d4_tests.rs) |
| §5、6、10 图集与逐帧片段 | [ADR-019](decisions/ADR-019-clip-atlas-binding-and-registration.md) 校验绑定后登记，原 RON 保持兼容。[ADR-023](decisions/ADR-023-readonly-layout-and-timing.md) 增加只读定义 | [绑定](../crates/trellia-gfx/tests/d1_assets.rs) · [只读解析](../crates/trellia-gfx/tests/d6_readonly.rs) · [整组预载](../crates/trellia-egui/src/d6_tests/group.rs) |
| §6.3 仿射绘制 | [ADR-029](decisions/ADR-029-affine-quads.md) 在普通精灵之外支持 `DrawKind::Affine`，相邻同纹理命令可合批 | [几何快照](../crates/trellia-headless/tests/affine.rs) · [窗口提交](../crates/trellia-egui/src/affine_tests.rs) |
| §7、11.2 音频 | [ADR-017](decisions/ADR-017-lane-facts-and-audio-delivery.md) 规定请求交付时点。[ADR-028](decisions/ADR-028-audio-output-device.md) 规定默认输出、诊断与有限重建 | [交付](../crates/trellia-audio/tests/delivery.rs) · [对局隔离](../crates/trellia-headless/tests/c3_audio.rs) · [设备恢复](../crates/trellia-egui/src/audio/link.rs) |
| §11.2 重绘与恢复 | [ADR-025](decisions/ADR-025-frozen-window-repaint.md) 默认持续重绘，可选冻结等待。[ADR-031](decisions/ADR-031-dialogue-reader.md) 增加 `clock_reset_applied()` 查询中断恢复 | [时钟](../crates/trellia-core/tests/e2_clock.rs) · [重绘](../crates/trellia-egui/src/e2_tests.rs) · [面板](../crates/trellia-devtools/tests/e2_panel.rs) |
| §11.2 字体 | [ADR-034](decisions/ADR-034-unicode-segmentation-and-font-preflight.md) 打开窗口前解析字体，失败返回 `FontIssue`。[中文长文本控件](ui/reader.md)通过 `trellia::ui` 提供，剧情宿主保留在示例包 | [启动检查](../crates/trellia-egui/src/lib.rs) · [对话与排版](../examples/hello_window/src/dialogue/tests.rs) |
| §3.2、12、14 验证 | [ADR-033](decisions/ADR-033-verification.md) 按用例身份和回放比较基线与候选，命令见[验证指南](verification.md) | [测试清单](../scripts/test_verify_cases.py) · [逐字节对照](../scripts/test_verify_g2.py) |

### 角色动画与工具入口

| 需要做什么 | 使用哪个入口 | 回归用例 |
|---|---|---|
| 采样角色、播放单片段 | [ADR-030](decisions/ADR-030-character-runtime.md) 的 `Character` 与 `Player`。姿态由 [trellia-animation](../crates/trellia-animation/README.md) 求值，图片和绘制由宿主负责 | [单片段](../crates/trellia-animation/tests/runtime.rs) · [旧接口](../crates/trellia-animation/tests/g2_compat.rs) |
| 待机叠加单次回应 | [ADR-035](decisions/ADR-035-interactive-character-runtime.md) 的 `Performer::advance_with_pose` 一起提交时间、姿态与通知。静默回看用 `rehearse_with_pose` | [多片段](../crates/trellia-animation/tests/clips.rs) · [交互与失败重试](../crates/trellia-animation/tests/interactive.rs) |
| 加载和交付角色目录 1.0 | [ADR-036](decisions/ADR-036-character-directory-and-player.md) 的 [character_player](../examples/character_player/README.md) 提供 `check`、`replay`、`play`。前两项可关闭默认功能独立运行 | [目录](../examples/character_player/tests/directory.rs) · [回放](../examples/character_player/tests/replay.rs) · [命令行](../examples/character_player/tests/cli.rs) |
| 构建独立工作台 | [ADR-037](decisions/ADR-037-animator-host.md) 将 [Animator](../tools/animator/README.md) 纳入工作区，排除在默认成员之外。游戏与播放器均不依赖工具 | [包与功能边界](../scripts/test_verify_animator.py) |

## 输入和回放

- 自建后端把 `MousePressed / MouseReleased` 改成 `InputEvent::PointerButton { button, pressed, pos_px }`。传事件发生时的物理位置，未知用 `None`。补齐 `PointerGone`、`Focused(bool)` 的匹配。离窗取消鼠标，失焦取消所有按住，恢复不补按。按住和单次查询继续可用，帧末 `mouse_pos` 适合悬停。
- 升级到 [UC-87](decisions/ADR-049-window-input-cancellation.md) 时，旧穷举匹配会报 Rust E0004。后端与录制器显式处理 `InputEvent::CancelHeld`，保留过滤、分流后的完整 `FrameInput` 及事件顺序。帧字面量无需新字段。旧记录缺少取消时无法补推。
- 游戏收到 `GameInputEvent::CancelHeld` 时终止拖动、蓄力或待确认交互，保留已完成的操作。取消本身不产生释放。检查只看 `just_released` 就确认的路径，失焦和离窗仍可能设置这一标记。需松开确认时，检查配对的 `KeyReleased` 或 `PointerButton { pressed: false, .. }`。
- 根窗口明确隐藏后，首个恢复批次中的新操作也可能丢失。按住的同键须由原窗口观察到松开。在其他窗口松开后可能需要再按一次。
- 用 `Input::events()` 逐条解释键鼠混合顺序。只关心有效点击时用 `input.presses(MouseButton::Left)`。core 原始单位为像素，有 gfx 时从 First 起位置已转逻辑坐标，黑边和右下开边界没有有效落点。每外帧收一次命令，跨零步排队，在目标 tick 消费一次。
- [EguiInput](../crates/trellia-scene/src/input_map.rs) 由两后端共用。UI 按下决定跨帧归属。首帧、尺寸或缩放变化帧先建立布局，新游戏按下被拦截。失焦、离窗撤销捕获，跨入口正常持有仍可释放。多遍布局只推进一次 App，UI 业务副作用仍要防重复。
- `HeadlessRunner::click` 接受逻辑位置，`press_key` 与它都直达游戏。`frame_with(FrameInput)` 使用物理像素。验证控件走 `frame_ui(raw, dt)` 的 egui 点坐标并跨帧按下、移动、松开。虚拟时间按传入 dt 累加。[输入回归](../crates/trellia-headless/tests/b1_input.rs)

## 模拟、场景与统计

- 用 `SimulationControl::is_paused()` 和 `reasons()` 查询调试、场景、失焦。`set_debug_paused(bool)` 只改自身，下一次准备生效。失焦暂停通过 `set_pause_on_focus_loss(true)` 选择，默认关闭。菜单实现 `fn freezes_simulation(&self) -> bool { true }`，默认 false。最终场景栈中任一层冻结即停止全局模拟。`blocks_update_below` 和 `blocks_draw_below` 只影响向下派发。
- `request_step()` 合并一次。准备时需调试暂停且无场景冻结、失焦阻挡或阻止下层更新的覆盖层。拒绝也清掉请求。`step_pending()`、`can_step()` 分别反映待办和当前许可。零倍速不授予单步权。`step_ticks(n)` 仍直接驱动纯模拟，保留 Startup，不消费调试请求或改帧内统计。
- 保留 60 Hz、单帧最多五步。准备时解除最后暂停原因，跳过跨暂停增量，保留插值余量。上帧末已提交退出菜单则下帧照常计时。用 `ticks_this_frame` 统计外帧实际步数，`fixed_tick` 包含纯模拟。区分 `discarded_real_dt` 未缩放中断与 `dropped_simulation_dt` 已缩放过载。更新手写 `Time` 字面量，优先使用默认值。[控制示例](crates/trellia-core.md)

[App::frame](../crates/trellia-core/src/app.rs) 首次运行 Startup 并独立提交。插件用 `App::set_boundary` 登记独占位置，重复占用报错。普通系统仍按注册顺序执行。自定义穷举匹配应覆盖以下全部七个槽位。

| 顺序 | 责任 |
|---|---|
| PrepareAudio、原始输入、PrepareInput | 清旧音频前缀，旧事件翻页，更新本帧输入和视口，然后裁决模拟预算 |
| First、PreUpdate、FixedUpdate、Update、PostUpdate | 固定步零至五次，结束后发布当帧事件批次 |
| CommitScenes、延迟 ECS 提交 | 所有普通 PostUpdate 的命令可本帧生效，生命周期内新命令等下一批，UI 发起的切换等下一帧 |
| BeginRender、Render、FinishDraw、CollectStats | 清空一次、普通绘制、追加调试图形、统计最终命令和本帧步数 |
| 事件回收、SealAudio、返回后运行后端 UI | 标记队列范围，首遍 UI 结束交付一次音频 |

## 命令、事实和声音

旧 `register / send / get / get_mut` 仍是两页模型，`iter` 可看到两页，`drain` 独占取走，纯模拟不翻页。游戏命令由游戏持久排队。固定步事实在构建时 `register_tick::<T>()`，只在 FixedUpdate 用 `emit_tick(value)` 产生。两类通道分开注册。未注册读写和越阶段写入会 panic，已注册但越窗口读返回空切片。

- `GfxPlugin` 只注册固定步 `AnimationEvent`。同一步读者注册在动画生产者之后，读 `world.events.this_tick::<AnimationEvent>()`。Update 至 CollectStats 读 `frame_batch::<AnimationEvent>()`。记录含 `tick`、同类型本步从零开始的 `ordinal` 和 `value`。多读者不取走数据，不合并重复值，跨类型全序用同一枚举。后端 UI 与帧后读取已为空。
- 纯模拟需要观察时用 `app.step_ticks_with(n, |world| { /* 读 this_tick */ })`，每步 ECS 提交后读一次，随即回收。不得积压到恢复帧。详见 [固定步事件](crates/trellia-core.md)。
- lane_demo 以对局标识隔离发射与命中事实。切局提交后由 Render 转当前局瞬态音效，保留同局最后一击与重复请求。音乐继续由生命周期管理。`AudioQueue` 首遍 UI 后由后端独占 drain，重排新增请求留到下帧。下次 PrepareAudio 仅丢弃未取走的封存前缀。无窗口长测定期 `take_audio_log()`。自建后端沿用 [C3 的消费时点](crates/trellia-audio.md)。
- `AudioRequest` 新增 `RetryOutput`，穷尽匹配需补分支。`AudioBackend::maintain` 有默认实现。窗口后端在蓝牙等设备上不再因固定缓冲失败，设备恢复后续播最新循环音乐。[音频设备](decisions/ADR-028-audio-output-device.md)

## 资产、纹理和等待

1. `load_atlas / load_clip` 和各自 `_into` 入口保留。新图通过完整图集校验后才登记，共享图片不因失败被移除。片段同相对键只允许同图集命中。换图集请分键，冲突或已有未绑定同名片段返回 `AssetError::Validation`。手工 `AnimationClip` 增加 `atlas: Some(handle)`，自行保证索引并仅按句柄播放可填 `None`。`Assets::path_by_handle` 可反查具名资源。句柄限原表，跨 World 重新获取。[动画绑定](crates/trellia-gfx.md)
2. 继续全载，或以 `read_atlas_layout(server, rel)` 和 `read_clip_timing(server, &layout, rel)` 读取 `AtlasLayout / ClipTiming`。只解析 RON，不读 PNG、不登记。用 `validate_bounds(width, height)` 核对给定尺寸。菜单或准备期严格加载并核对根、键、帧序、整数矩形、锚点、事件与绑定。整组就绪才切换，保留原可用组。[组装测试](../crates/trellia-egui/src/d6_tests/group.rs) 供参考，应用持有组和选择状态。没有第二播放器、自动淘汰或像素释放。
3. CPU 校验可用 `checked_rgba8_len`、`validate_image`、`AssetServer::load_image_with_limit`。旧 `load_image` 仍可用。窗口提供 `TextureLimits`，未知真实值时用 egui 当前有效值，已知取更小者，明确低于 1024 终止。可选 `TexturePreflight` 在首帧前、能力变化或 `TexturePreflight::request(world)` 后的帧前执行。用 `limits.check(images, handle)` 遍历已准备组，必需项失败返回 `TextureIssue`，可选项整体降级。禁止在预检、固定步、战斗绘制和 UI 重排里解码。独立坏图绘制占位，查 `TextureDiagnostics`。缓存只代表请求交给 egui，无法确认驱动完成。[纹理检查](crates/trellia-egui.md)
4. Glow 和默认垂直同步保留。默认 `Continuous`。显式 `app.insert_resource(trellia::egui_backend::RepaintPolicy::WhenFrozen)` 后仅冻结且无待办可等待。调试、命令、音频、延后指针与纹理重选等由后端检查。自定义动画每遍重新 `request_repaint()`，离散动画按绝对期限剩余时间 `request_repaint_after`，后台先入队再通知。根窗口明确隐藏且只有 logic 的中断在恢复首遍发一次 `request_clock_reset()`，跳过普通累加。模拟之外的阅读或动画时钟用 `SimulationControl::clock_reset_applied()` 识别该外帧并重设基准。未知、单独失焦或长间隔不推断休眠。无窗口仍显式驱动。[重绘策略](crates/trellia-egui.md)

## Rootguard

以下核对仅适用于游戏仓库的 `75043f1` 快照。表内路径相对于游戏。复用这些用例前先核对目标版本并隔离存档。

| 次序和成本 | 调用位置 | 迁移动作与验收 |
|---|---|---|
| 先隔离，跨场景 | `rootguard-app/src/lib.rs` 的 CliArgs、build_app_with、build_app_full，scenes/battle.rs 的 finish，save.rs | 先给演示、直达、测试和回放安排独立 `ROOTGUARD_SAVE_DIR` 或临时会话，禁止写正式进度。验证未来版本、损坏、取消覆盖、重试、胜利和重启 |
| 必改，机械 | 根 Cargo.toml 第 18～20 行及 Cargo.lock | `trellia`、`trellia-core`、`trellia-assets` 都指向原版 `24c4d71`。分别供 app、core、content 使用。同时更新三处，核对锁中九个引擎包同源、无双版本。门面关闭默认，app 显式 egui，默认 devtools 转发，发布另测关闭 devtools |
| 必改，编译 | `rootguard-app/src/skin.rs` 测试助手 clip 第 440 行 | 手工字面量缺 atlas，纯索引测试可填 `atlas: None`。真实加载保留 `load_atlas_into / load_clip_into`，核查同路径异图集冲突 |
| 必改，运行时 | lib.rs 的 GamePlugin、render.rs 的 track_visuals / emit_anim_events、fx.rs 第 271 行、sfx.rs 第 318 行 | 新 GfxPlugin 只注册固定步通道。游戏仍在 Update 用旧 send、get 和 drain，未发现另行注册。旧队列未注册时会 panic，包括无事件的读取。最小过渡是在构建时显式 `world.events.register::<AnimationEvent>()` 保留游戏自发的旧通知和原读取顺序。引擎 Animator 不向它复制事件。不可在 Update 直接改用 emit_tick |
| 行为回归，中 | scenes/battle.rs 的 translate_input、scenes/mod.rs、`rootguard-core/src/systems/input.rs` | 现按键表及帧末位置判断，使用已提交选卡。按事件位置和顺序生成意图，保留 UiInbox 跨零步，规则端依序解释同帧选卡和落子。核验双击、黑边、失焦、暂停不穿透和露水与卡槽重叠点 (310,40) |
| 行为回归，中 | scenes/pause.rs、battle.rs、render.rs、fx.rs | 未发现旧 Time 暂停字段调用。PauseScene 只遮挡仍会推进全局 fixed_tick，需显式冻结。验证嵌套设置、调试单步、插值、特效年龄和恢复，区分 UI 的 real_dt |
| 后续设计，跨层 | core 的 battle、combat、damage、waves、economy 与 app 的 fx、sfx、render | 暂留旧顺序，后续将真实固定步事实与呈现层动画通知分开，多读者独立读。补跨局标识、最后一击、同类多击、换序、失败与胜利重开、音乐淡化。旧双缓冲的游戏事件无需一次性全部迁移 |
| 可选，按平台收益 | `Skins::load_all`、`Painter::for_events`、main.rs、examples/perf_1_10.rs | 可先保留双套全载和持续刷新。建议先给已加载组补预检，按 2048、4096、未知和收紧恢复验证整组回退。再考虑分离动画时序和菜单预载，保持花园事件。冻结等待需逐遍续约动画。性能脚本核实实际皮肤并取走音频日志 |

游戏 crate 路径均在 `crates/` 下。后续先保留十关脚本和游戏两套 golden，另验 1-1 全链路、1-9 与 1-10 高负载、20 次重开、暂停 60 秒及双皮肤。规则回放和真实键鼠分开。
