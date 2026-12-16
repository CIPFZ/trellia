//! 应用骨架：App、Plugin、Stage 与帧流程（SPEC.md 3.4 / 4.1 / 4.2）。

use crate::simulation::Advance;
use crate::{
    FrameInput, FrameOutput, GameInputEvent, GameRng, Input, Resource, SimulationControl, Time,
    Transform2D, World,
};

/// 系统：对 World 的一次批处理。不做参数注入，系统内部按字段分别借用
/// `world.entities` / `world.resources` / `world.events`。对应 UC-03、UC-10。
pub type System = fn(&mut World);

/// 一帧内系统执行的阶段，按声明顺序执行。对应 UC-10、UC-11、UC-42、UC-62。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stage {
    /// 仅第一帧（或首次 `step_ticks`）执行一次。
    Startup,
    /// 事件翻页、输入快照之后。
    First,
    /// 资产后处理、场景 on_enter 等。
    PreUpdate,
    /// 每 tick 执行，每帧 0 ～ 5 次。
    FixedUpdate,
    /// 每帧一次：视觉补间、场景 update。
    Update,
    /// 每帧一次，之后应用延迟命令。
    PostUpdate,
    /// 生成绘制命令。
    Render,
}

const STAGE_COUNT: usize = 7;

/// 插件独占的固定帧边界。普通系统仍在 Stage 内按注册顺序执行（UC-20、UC-42、UC-62、UC-70）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameBoundary {
    /// 原始输入就绪，普通 First 之前。
    PrepareInput,
    /// 全部 PostUpdate 之后，帧末 ECS 提交之前。
    CommitScenes,
    /// 普通 Render 开始前清空绘制列表。
    BeginRender,
    /// 普通 Render 结束后追加调试图形。
    FinishDraw,
    /// 绘制完成后采集本帧统计。
    CollectStats,
    /// 启动完成后、PrepareInput 之前清理上帧未消费的音频前缀（UC-53）。
    PrepareAudio,
    /// CollectStats 和帧事件回收之后标记待交付的音频前缀（UC-53）。
    SealAudio,
}

const BOUNDARY_COUNT: usize = FrameBoundary::SealAudio as usize + 1;

/// 引擎子系统与游戏功能的注册单元（UC-03、UC-73）。
pub trait Plugin: 'static {
    /// 插件名；同名插件重复添加时 panic。
    fn name(&self) -> &'static str;
    /// 向 App 注册资源、事件与系统。
    fn build(&self, app: &mut App);
}

/// 资源：置 `requested = true` 请求退出程序（ADR-003）。一旦置位保持为 true。
/// 对应 UC-60、UC-62。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppExit {
    /// 是否已请求退出。
    pub requested: bool,
}

/// 单帧最多执行的 tick 数（防止“死亡螺旋”）。
const MAX_TICKS_PER_FRAME: u32 = 5;
/// 累加器与 `fixed_dt` 比较的显式阈值（秒），见 ADR-003。
const ACCUMULATOR_EPSILON: f32 = 1e-5;

// 先校验原值，再钳制。只提交有限的结果，拒绝异常增量时原余量不变。
fn checked_accumulation(remainder: f32, real_dt: f32, scale: f32) -> Option<f32> {
    if !real_dt.is_finite() || !scale.is_finite() {
        return None;
    }
    let scaled = real_dt.max(0.0) * scale.clamp(0.0, 4.0);
    let next = remainder + scaled;
    (scaled.is_finite() && next.is_finite()).then_some(next)
}

/// 应用：持有 World 与各阶段系统，由后端每帧驱动。对应 UC-10、UC-11、UC-13、UC-73、UC-74。
pub struct App {
    world: World,
    systems: [Vec<System>; STAGE_COUNT],
    boundaries: [Option<System>; BOUNDARY_COUNT],
    plugins: Vec<&'static str>,
    startup_errors: Vec<String>,
    started: bool,
    accumulator: f32,
    warned_invalid_time: bool,
    output: FrameOutput,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// 创建 App。World 持有 `SimulationControl`，另插入 `Time`、`Input`、`GameRng`（种子 0）、`AppExit`。
    #[must_use]
    pub fn new() -> Self {
        let mut world = World::new();
        world.resources.insert(Time::default());
        world.resources.insert(Input::default());
        world.resources.insert(GameRng::from_seed(0));
        world.resources.insert(AppExit::default());
        Self {
            world,
            systems: Default::default(),
            boundaries: [None; BOUNDARY_COUNT],
            plugins: Vec::new(),
            startup_errors: Vec::new(),
            started: false,
            accumulator: 0.0,
            warned_invalid_time: false,
            output: FrameOutput::default(),
        }
    }

    /// 添加插件并立即调用其 `build`。
    ///
    /// # Panics
    ///
    /// 同名插件重复添加时 panic，信息包含插件名。
    pub fn add_plugin<P: Plugin>(&mut self, plugin: P) -> &mut Self {
        let name = plugin.name();
        assert!(!self.plugins.contains(&name), "插件重复添加: {name}");
        self.plugins.push(name);
        plugin.build(self);
        self
    }

    /// 在 `stage` 末尾追加系统；同一阶段内按注册顺序执行。
    pub fn add_system(&mut self, stage: Stage, system: System) -> &mut Self {
        self.systems[stage as usize].push(system);
        self
    }

    /// 为插件安装独占的固定边界系统。未安装的边界跳过（UC-20、UC-62、UC-70）。
    ///
    /// # Panics
    ///
    /// 位置已被占用时立即报告冲突的边界名称。
    pub fn set_boundary(&mut self, slot: FrameBoundary, system: System) -> &mut Self {
        let entry = &mut self.boundaries[slot as usize];
        assert!(entry.is_none(), "帧边界重复安装: {slot:?}");
        *entry = Some(system);
        self
    }

    fn run_boundary(&mut self, slot: FrameBoundary) {
        if let Some(system) = self.boundaries[slot as usize] {
            system(&mut self.world);
        }
    }

    /// 插入（或替换）资源。
    pub fn insert_resource<R: Resource>(&mut self, res: R) -> &mut Self {
        self.world.resources.insert(res);
        self
    }

    /// 记录启动期可恢复错误（例如 `Plugin::build` 中资产加载失败，UC-32，ADR-004）。
    /// 错误文本应包含文件路径与原因。后端在第一帧前检查并终止启动。
    pub fn record_startup_error(&mut self, err: impl std::fmt::Display) {
        let text = err.to_string();
        log::error!("启动失败: {text}");
        self.startup_errors.push(text);
    }

    /// 已记录的启动期错误；非空时后端不得开始运行（ADR-004）。
    #[must_use]
    pub fn startup_errors(&self) -> &[String] {
        &self.startup_errors
    }

    /// 借用 World。
    #[must_use]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// 可变借用 World。
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// 后端每帧调用一次。返回本帧产出，由后端消费（SPEC.md 3.4）。
    pub fn frame(&mut self, input: FrameInput) -> &FrameOutput {
        self.startup();
        self.run_boundary(FrameBoundary::PrepareAudio);

        // 帧准备：翻页事件，写入时间与输入，再确定本帧的固定更新预算。
        self.world.events.swap_all();
        self.world.resources.expect_mut::<Time>().real_dt = input.real_dt;
        if self
            .world
            .resources
            .expect_mut::<Input>()
            .begin_frame(&input)
        {
            self.world.resources.expect_mut::<AppExit>().requested = true;
        }
        self.run_boundary(FrameBoundary::PrepareInput);
        let ticks = self.prepare_ticks();
        self.run_stage(Stage::First);
        self.run_stage(Stage::PreUpdate);
        self.run_fixed_update(ticks);
        self.world.events.publish_frame();
        self.run_stage(Stage::Update);
        self.run_stage(Stage::PostUpdate);
        self.run_boundary(FrameBoundary::CommitScenes);
        self.world.apply_commands();
        self.run_boundary(FrameBoundary::BeginRender);
        self.run_stage(Stage::Render);
        self.run_boundary(FrameBoundary::FinishDraw);
        self.run_boundary(FrameBoundary::CollectStats);
        self.world.events.clear_batch();
        self.run_boundary(FrameBoundary::SealAudio);

        self.world.resources.expect_mut::<Time>().frame += 1;
        self.output.exit_requested = self.world.resources.expect::<AppExit>().requested;
        &self.output
    }

    /// 仅推进 `n` 个固定 tick，不经过真实时间累加、不处理输入、不消费模拟控制请求，不受暂停限制（headless 测试用）。
    pub fn step_ticks(&mut self, n: u32) {
        self.step_ticks_with(n, |_| {});
    }

    /// 按 [`Self::step_ticks`] 纯模拟，每次 ECS 提交后、事件回收前只读观察一次（UC-11、74）。
    /// 通过 [`crate::EventBus::this_tick`] 读取完整记录。零步仍执行首次启动，不调用观察者。
    pub fn step_ticks_with(&mut self, n: u32, mut after_tick: impl FnMut(&World)) {
        self.startup();
        for _ in 0..n {
            self.run_tick();
            after_tick(&self.world);
            self.world.events.clear_batch();
        }
    }

    fn startup(&mut self) {
        if !self.started {
            self.started = true;
            self.run_stage(Stage::Startup);
            self.world.apply_commands();
        }
    }

    fn run_stage(&mut self, stage: Stage) {
        for system in &self.systems[stage as usize] {
            system(&mut self.world);
        }
    }

    fn prepare_ticks(&mut self) -> u32 {
        let input = self.world.resources.expect::<Input>();
        let focused = input.focused();
        let lost_focus = input.events().contains(&GameInputEvent::Focused(false));
        let advance = self
            .world
            .resources
            .expect_mut::<SimulationControl>()
            .prepare(focused, lost_focus);
        let time = self.world.resources.expect_mut::<Time>();
        time.ticks_this_frame = 0;
        time.dropped_simulation_dt = 0.0;
        time.fixed_dt = Time::FIXED_DT;
        let next = checked_accumulation(self.accumulator, time.real_dt, time.time_scale);
        if next.is_none() && !self.warned_invalid_time {
            log::warn!(
                "忽略异常模拟增量（每个 App 仅报告一次）: frame={}, real_dt={}, time_scale={}, remainder={}",
                time.frame,
                time.real_dt,
                time.time_scale,
                self.accumulator
            );
            self.warned_invalid_time = true;
        }
        time.discarded_real_dt = if time.real_dt.is_finite() {
            time.real_dt.max(0.0)
        } else {
            0.0
        };
        match advance {
            Advance::Freeze => return 0,
            Advance::Step => return 1,
            Advance::Accumulate => time.discarded_real_dt = 0.0,
        }

        let Some(next) = next else { return 0 };
        self.accumulator = next;
        let fixed_dt = Time::FIXED_DT;
        let mut n = 0;
        while n < MAX_TICKS_PER_FRAME && self.accumulator + ACCUMULATOR_EPSILON >= fixed_dt {
            self.accumulator = (self.accumulator - fixed_dt).max(0.0);
            n += 1;
        }
        if self.accumulator + ACCUMULATOR_EPSILON >= fixed_dt {
            time.dropped_simulation_dt = self.accumulator;
            self.accumulator = 0.0;
        }
        n
    }

    fn run_fixed_update(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.run_tick();
        }
        let time = self.world.resources.expect_mut::<Time>();
        time.ticks_this_frame = ticks;
        time.fixed_dt = Time::FIXED_DT;
        time.alpha = (self.accumulator / Time::FIXED_DT).clamp(0.0, 1.0 - f32::EPSILON);
    }

    fn run_tick(&mut self) {
        for t in self.world.entities.query_mut::<&mut Transform2D>() {
            t.prev_pos = t.pos;
        }
        let time = self.world.resources.expect_mut::<Time>();
        time.fixed_tick += 1;
        self.world.events.begin_tick(time.fixed_tick);
        self.run_stage(Stage::FixedUpdate);
        self.world.apply_commands();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, InputEvent, Key, MouseButton, Timer, Vec2};

    fn frame_dt(app: &mut App, dt: f32) {
        app.frame(FrameInput {
            real_dt: dt,
            ..FrameInput::default()
        });
    }

    fn time(app: &App) -> Time {
        *app.world().resources.expect::<Time>()
    }

    fn control(app: &mut App) -> &mut SimulationControl {
        app.world_mut().resources.expect_mut::<SimulationControl>()
    }

    #[test]
    fn finite_sum_overflow_is_rejected() {
        // 正常余量小于一步，单独用极值覆盖加法防线。
        assert!(checked_accumulation(f32::MAX, f32::MAX, 1.0).is_none());
    }

    #[test]
    fn overloaded_frame_records_only_discarded_scaled_seconds() {
        for (ticks, alpha, discard) in [(5.5, 0.5, 0.0), (6.5, 0.0, 1.5)] {
            let mut app = App::new();
            app.world_mut().resources.expect_mut::<Time>().time_scale = 2.0;
            frame_dt(&mut app, Time::FIXED_DT * ticks / 2.0);
            let t = time(&app);
            assert_eq!(t.ticks_this_frame, 5);
            assert!((t.alpha - alpha).abs() < 1e-5);
            assert!((t.dropped_simulation_dt - discard * t.fixed_dt).abs() < 1e-6);
            assert!(t.discarded_real_dt.abs() < 1e-6);
            app.step_ticks(7);
            assert_eq!(time(&app).ticks_this_frame, 5);
            assert_eq!(time(&app).fixed_tick, 12);
            frame_dt(&mut app, 0.0);
            assert_eq!(time(&app).ticks_this_frame, 0);
            assert!(time(&app).dropped_simulation_dt.abs() < 1e-6);
        }
    }

    #[test]
    fn coalesce_requests_and_keep_zero_scale_separate_from_pause() {
        let mut app = App::new();
        app.world_mut().resources.expect_mut::<Time>().time_scale = 0.0;
        control(&mut app).request_step();
        frame_dt(&mut app, 1.0);
        assert_eq!(time(&app).fixed_tick, 0);
        assert!(!control(&mut app).step_pending());
        let c = control(&mut app);
        c.request_step();
        c.set_debug_paused(false);
        c.set_debug_paused(true);
        c.request_step();
        app.step_ticks(0);
        assert_eq!(control(&mut app).pending_debug_pause(), Some(true));
        assert!(control(&mut app).step_pending());
        frame_dt(&mut app, 0.0);
        assert_eq!(time(&app).fixed_tick, 1);
        assert_eq!(control(&mut app).pending_debug_pause(), None);
        assert!(!control(&mut app).step_pending());
        frame_dt(&mut app, 1.0);
        assert_eq!(time(&app).fixed_tick, 1);
        assert!((time(&app).discarded_real_dt - 1.0).abs() < 1e-6);
        control(&mut app).set_debug_paused(false);
        control(&mut app).request_step();
        frame_dt(&mut app, 0.0);
        assert_eq!(time(&app).fixed_tick, 1);
        assert!(!control(&mut app).is_paused());
    }

    #[test]
    fn first_and_fixed_requests_only_affect_next_frame() {
        let mut app = App::new();
        app.add_system(Stage::First, |w| {
            if w.resources.expect::<Time>().frame == 0 {
                w.resources
                    .expect_mut::<SimulationControl>()
                    .set_debug_paused(true);
            }
        })
        .add_system(Stage::FixedUpdate, |w| {
            if w.resources.expect::<Time>().fixed_tick == 1 {
                w.resources.expect_mut::<SimulationControl>().request_step();
            }
        });
        frame_dt(&mut app, Time::FIXED_DT * 3.0);
        assert_eq!(time(&app).fixed_tick, 3);
        assert!(!control(&mut app).is_paused());
        assert!(control(&mut app).step_pending());
        frame_dt(&mut app, 0.0);
        assert_eq!(time(&app).fixed_tick, 4);
        assert!(control(&mut app).is_paused());
        frame_dt(&mut app, Time::FIXED_DT);
        assert_eq!(time(&app).fixed_tick, 4);
    }

    #[test]
    fn fixed_step_accumulates() {
        let mut app = App::new();
        frame_dt(&mut app, 1.0 / 30.0);
        assert_eq!(time(&app).fixed_tick, 2);

        let mut app = App::new();
        frame_dt(&mut app, 1.0);
        assert_eq!(time(&app).fixed_tick, 5);
        // 超出部分被丢弃：下一帧不会补跑
        frame_dt(&mut app, 0.0);
        assert_eq!(time(&app).fixed_tick, 5);

        // 长时间运行不漂移
        let mut app = App::new();
        for _ in 0..1000 {
            frame_dt(&mut app, 1.0 / 30.0);
        }
        assert_eq!(time(&app).fixed_tick, 2000);
    }

    #[test]
    fn alpha_is_fraction_of_fixed_dt() {
        let mut app = App::new();
        frame_dt(&mut app, Time::FIXED_DT * 1.5);
        let t = time(&app);
        assert_eq!(t.fixed_tick, 1);
        assert!((t.alpha - 0.5).abs() < 1e-3);
    }

    #[test]
    fn time_scale_doubles_ticks() {
        let mut app = App::new();
        app.world_mut().resources.expect_mut::<Time>().time_scale = 2.0;
        frame_dt(&mut app, 1.0 / 60.0);
        assert_eq!(time(&app).fixed_tick, 2);
    }

    #[test]
    fn paused_skips_fixed_update() {
        let mut app = App::new();
        app.world_mut()
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(true);
        for _ in 0..3 {
            frame_dt(&mut app, 1.0 / 60.0);
        }
        let t = time(&app);
        assert_eq!(t.fixed_tick, 0);
        assert_eq!(t.frame, 3);
    }

    #[test]
    fn step_once_runs_exactly_one_tick() {
        let mut app = App::new();
        {
            let c = app.world_mut().resources.expect_mut::<SimulationControl>();
            c.set_debug_paused(true);
            c.request_step();
            assert!(!c.is_paused());
            assert!(c.step_pending());
        }
        frame_dt(&mut app, 1.0 / 60.0);
        assert_eq!(time(&app).fixed_tick, 1);
        assert!(
            !app.world()
                .resources
                .expect::<SimulationControl>()
                .step_pending()
        );
        frame_dt(&mut app, 1.0 / 60.0);
        assert_eq!(time(&app).fixed_tick, 1);
    }

    #[derive(Debug, Clone)]
    struct Ping;

    #[derive(Default)]
    struct PingLog {
        send_on_frame: u64,
        visible: Vec<usize>,
    }

    fn send_ping(world: &mut World) {
        let frame = world.resources.expect::<Time>().frame;
        if frame == world.resources.expect::<PingLog>().send_on_frame {
            world.events.send(Ping);
        }
    }

    fn record_pings(world: &mut World) {
        let n = world.events.get::<Ping>().iter().count();
        world.resources.expect_mut::<PingLog>().visible.push(n);
    }

    #[test]
    fn events_live_two_frames() {
        let mut app = App::new();
        app.world_mut().events.register::<Ping>();
        app.insert_resource(PingLog {
            send_on_frame: 2,
            visible: Vec::new(),
        })
        .add_system(Stage::Update, send_ping)
        .add_system(Stage::Render, record_pings);
        for _ in 0..5 {
            frame_dt(&mut app, 1.0 / 60.0);
        }
        // 帧 0、1 无事件；第 2 帧发送，第 2、3 帧可读；第 4 帧已丢弃
        assert_eq!(
            app.world().resources.expect::<PingLog>().visible,
            vec![0, 0, 1, 1, 0]
        );
    }

    #[derive(Default)]
    struct CountLog(Vec<usize>);

    fn spawn_one(world: &mut World) {
        world.commands.spawn((1_u32,));
        let n = world.entity_count();
        world.resources.expect_mut::<CountLog>().0.push(n);
    }

    fn observe_count(world: &mut World) {
        let n = world.entity_count();
        world.resources.expect_mut::<CountLog>().0.push(n);
    }

    #[test]
    fn commands_apply_at_tick_end() {
        let mut app = App::new();
        app.insert_resource(CountLog::default())
            .add_system(Stage::FixedUpdate, spawn_one)
            .add_system(Stage::FixedUpdate, observe_count);
        app.step_ticks(1);
        assert_eq!(app.world().resources.expect::<CountLog>().0, vec![0, 0]);
        assert_eq!(app.world().entity_count(), 1);
        app.step_ticks(1);
        assert_eq!(
            app.world().resources.expect::<CountLog>().0,
            vec![0, 0, 1, 1]
        );
        assert_eq!(app.world().entity_count(), 2);
    }

    struct LastPos(Option<Vec2>);
    struct PrevOk(bool);

    fn check_prev_then_move(world: &mut World) {
        let last = world.resources.expect::<LastPos>().0;
        let mut ok = true;
        let mut new_pos = None;
        for t in world.entities.query_mut::<&mut Transform2D>() {
            if let Some(last) = last {
                ok &= t.prev_pos == last;
            }
            t.pos += Vec2::new(1.0, 2.0);
            new_pos = Some(t.pos);
        }
        world.resources.expect_mut::<LastPos>().0 = new_pos;
        world.resources.expect_mut::<PrevOk>().0 &= ok;
    }

    #[test]
    fn transform_prev_synced_each_tick() {
        let mut app = App::new();
        app.insert_resource(LastPos(None))
            .insert_resource(PrevOk(true))
            .add_system(Stage::FixedUpdate, check_prev_then_move);
        let e = app.world_mut().spawn((Transform2D::new(Vec2::ZERO),));
        for _ in 0..10 {
            frame_dt(&mut app, 1.0 / 60.0);
        }
        assert!(app.world().resources.expect::<PrevOk>().0);
        let t = *app.world().get::<Transform2D>(e).expect("实体存在");
        assert_eq!(t.pos, Vec2::new(10.0, 20.0));
        assert_eq!(t.prev_pos, Vec2::new(9.0, 18.0));
    }

    #[test]
    fn input_just_pressed_single_frame() {
        let mut app = App::new();
        app.frame(FrameInput {
            real_dt: 1.0 / 60.0,
            window_size_px: (1280, 720),
            mouse_pos_px: Some((10.0, 20.0)),
            events: vec![
                InputEvent::PointerButton {
                    button: MouseButton::Left,
                    pressed: true,
                    pos_px: Some(Vec2::new(10.0, 20.0)),
                },
                InputEvent::KeyPressed(Key::Space),
            ],
        });
        {
            let input = app.world().resources.expect::<Input>();
            assert!(input.mouse_just_pressed(MouseButton::Left));
            assert!(input.mouse_down(MouseButton::Left));
            assert!(input.key_just_pressed(Key::Space));
            assert!(!input.key_just_pressed(Key::Escape));
            assert_eq!(input.mouse_pos, Some(Vec2::new(10.0, 20.0)));
        }
        frame_dt(&mut app, 1.0 / 60.0);
        {
            let input = app.world().resources.expect::<Input>();
            assert!(!input.mouse_just_pressed(MouseButton::Left));
            assert!(input.mouse_down(MouseButton::Left));
            assert!(!input.key_just_pressed(Key::Space));
            assert!(input.key_down(Key::Space));
            assert_eq!(input.mouse_pos, None);
        }
        app.frame(FrameInput {
            real_dt: 1.0 / 60.0,
            events: vec![InputEvent::PointerButton {
                button: MouseButton::Left,
                pressed: false,
                pos_px: None,
            }],
            ..FrameInput::default()
        });
        let input = app.world().resources.expect::<Input>();
        assert!(input.mouse_just_released(MouseButton::Left));
        assert!(!input.mouse_down(MouseButton::Left));
    }

    #[test]
    fn close_requested_sets_exit() {
        let mut app = App::new();
        assert!(!app.frame(FrameInput::default()).exit_requested);
        let out = app.frame(FrameInput {
            events: vec![InputEvent::CloseRequested],
            ..FrameInput::default()
        });
        assert!(out.exit_requested);
    }

    struct Named;
    impl Plugin for Named {
        fn name(&self) -> &'static str {
            "Named"
        }
        fn build(&self, _app: &mut App) {}
    }

    #[test]
    #[should_panic(expected = "Named")]
    fn duplicate_plugin_panics_with_name() {
        let mut app = App::new();
        app.add_plugin(Named).add_plugin(Named);
    }

    #[test]
    fn startup_errors_are_recorded() {
        let mut app = App::new();
        assert!(app.startup_errors().is_empty());
        app.record_startup_error("读取失败 /x/y.png: not found");
        assert_eq!(app.startup_errors(), ["读取失败 /x/y.png: not found"]);
    }

    // ---- determinism_smoke：RNG + Timer + commands 的小型系统集合 ----

    #[derive(Clone, Copy)]
    struct Velocity(Vec2);
    #[derive(Clone, Copy)]
    struct Life(Timer);
    struct Spawner(Timer);

    fn spawner_system(world: &mut World) {
        if !world.resources.expect_mut::<Spawner>().0.tick() {
            return;
        }
        let rng = world.resources.expect_mut::<GameRng>();
        let count = rng.gen_range(1..4);
        for _ in 0..count {
            let pos = Vec2::new(rng.gen_range(0.0..1280.0), rng.gen_range(0.0..720.0));
            let vel = Vec2::new(rng.gen_range(-2.0..2.0), rng.gen_range(-2.0..2.0));
            let life = Timer::once(rng.gen_range(20..120));
            world
                .commands
                .spawn((Transform2D::new(pos), Velocity(vel), Life(life)));
        }
    }

    fn movement_system(world: &mut World) {
        for (t, v) in world.entities.query_mut::<(&mut Transform2D, &Velocity)>() {
            t.pos += v.0;
        }
    }

    fn lifetime_system(world: &mut World) {
        for (e, life) in world.entities.query_mut::<(Entity, &mut Life)>() {
            if life.0.tick() {
                world.commands.despawn(e);
            }
        }
    }

    fn world_snapshot(world: &World) -> Vec<u8> {
        let mut rows: Vec<(u64, Vec<u8>)> = world
            .query::<(Entity, &Transform2D, &Life)>()
            .iter()
            .map(|(e, t, l)| {
                let mut bytes = Vec::new();
                for f in [t.pos.x, t.pos.y, t.prev_pos.x, t.prev_pos.y] {
                    bytes.extend(f.to_le_bytes());
                }
                bytes.extend(l.0.remaining.to_le_bytes());
                (e.to_bits().get(), bytes)
            })
            .collect();
        rows.sort_by_key(|(id, _)| *id);
        let mut out = Vec::new();
        for (id, bytes) in rows {
            out.extend(id.to_le_bytes());
            out.extend(bytes);
        }
        out
    }

    fn run_smoke(seed: u64) -> (Vec<u8>, usize) {
        let mut app = App::new();
        app.insert_resource(GameRng::from_seed(seed))
            .insert_resource(Spawner(Timer::repeating(7)))
            .add_system(Stage::FixedUpdate, spawner_system)
            .add_system(Stage::FixedUpdate, movement_system)
            .add_system(Stage::FixedUpdate, lifetime_system);
        app.step_ticks(600);
        (world_snapshot(app.world()), app.world().entity_count())
    }

    #[test]
    fn determinism_smoke() {
        let (a, count) = run_smoke(7);
        let (b, _) = run_smoke(7);
        assert!(count > 0, "快照应包含实体");
        assert_eq!(a, b);
        let (c, _) = run_smoke(8);
        assert_ne!(a, c);
    }
}
