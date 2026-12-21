//! # trellia-headless
//!
//! 职责：无窗口后端 `HeadlessRunner`：按默认或传入的 dt 驱动 `App`、直达注入或回放 egui 输入、
//! 记录排序后的 `DrawList` 与音频请求、生成可逐字节比较的 World 快照。
//!
//! 对应用例：UC-13、UC-40～42、UC-53、UC-73、UC-74、UC-87。
//!
//! 不负责：实际渲染与音频播放、输入录制与回放 UI。
//!
//! ```
//! use trellia_core::{App, Transform2D, Vec2};
//! use trellia_headless::HeadlessRunner;
//!
//! let mut app = App::new();
//! app.world_mut().spawn((Transform2D::new(Vec2::new(1.0, 2.0)),));
//! let mut runner = HeadlessRunner::new(app);
//! runner.frames(10);
//! assert!(!runner.snapshot().is_empty());
//! ```

#![forbid(unsafe_code)]

use std::any::TypeId;

use trellia_audio::{AudioQueue, AudioRequest};
use trellia_core::{
    App, Component, Entity, FrameInput, FrameOutput, Input, InputEvent, Key, MouseButton, Time,
    Transform2D, Vec2, World,
};
use trellia_gfx::{DrawCmd, DrawList, Viewport};

/// 参与确定性快照的组件（UC-13）。游戏层通常用 serde 或手写字节实现。
///
/// 实现必须只依赖组件自身的确定性状态，且写出的字节与平台无关（例如使用 `to_le_bytes`）。
pub trait Snapshot {
    /// 把组件序列化追加到 `out`。
    fn write(&self, out: &mut Vec<u8>);
}

impl Snapshot for Transform2D {
    fn write(&self, out: &mut Vec<u8>) {
        for f in [self.pos.x, self.pos.y, self.prev_pos.x, self.prev_pos.y] {
            out.extend(f.to_le_bytes());
        }
    }
}

type SnapshotWriter = fn(&World, &mut Vec<u8>);

fn write_component<T: Component + Snapshot>(world: &World, out: &mut Vec<u8>) {
    let mut rows: Vec<(u64, Vec<u8>)> = world
        .query::<(Entity, &T)>()
        .iter()
        .map(|(e, c)| {
            let mut bytes = Vec::new();
            c.write(&mut bytes);
            (e.to_bits().get(), bytes)
        })
        .collect();
    rows.sort_by_key(|(id, _)| *id);
    let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    out.extend(count.to_le_bytes());
    for (id, bytes) in rows {
        out.extend(id.to_le_bytes());
        out.extend(bytes);
    }
}

/// 无窗口后端：默认以 `real_dt = 1/60` 驱动 App，供单元 / 集成测试使用。
/// 对应 UC-13、UC-73、UC-74。
pub struct HeadlessRunner {
    app: App,
    egui_ctx: egui::Context,
    ui_time: f64,
    native_ppp: f32,
    window_size_px: (u32, u32),
    mouse_pos_px: Option<(f32, f32)>,
    snapshot_writers: Vec<(TypeId, SnapshotWriter)>,
    last_draw_list: Vec<DrawCmd>,
    small_snapshots: u8,
    audio_log: Vec<AudioRequest>,
    output: FrameOutput,
}

impl HeadlessRunner {
    /// 默认虚拟窗口尺寸（与 SPEC.md 设计分辨率一致，物理像素 = 逻辑坐标）。
    pub const DEFAULT_WINDOW_PX: (u32, u32) = (1280, 720);

    /// 包装 App。`Transform2D` 默认已登记快照。存在 `Viewport` 时虚拟窗口尺寸等于其逻辑尺寸
    /// （物理像素 = 逻辑坐标，ADR-004）。
    ///
    /// # Panics
    ///
    /// App 记录了启动期错误（如资产加载失败）时 panic，信息包含全部错误文本（ADR-004）。
    #[must_use]
    pub fn new(app: App) -> Self {
        assert!(
            app.startup_errors().is_empty(),
            "启动失败:\n{}",
            app.startup_errors().join("\n")
        );
        let window_size_px = app
            .world()
            .resources
            .get::<Viewport>()
            .map_or(Self::DEFAULT_WINDOW_PX, |v| {
                (v.logical_size.x as u32, v.logical_size.y as u32)
            });
        let mut runner = Self {
            app,
            egui_ctx: egui::Context::default(),
            ui_time: 0.0,
            native_ppp: 1.0,
            window_size_px,
            mouse_pos_px: None,
            snapshot_writers: Vec::new(),
            last_draw_list: Vec::new(),
            small_snapshots: 0,
            audio_log: Vec::new(),
            output: FrameOutput::default(),
        };
        runner.register_snapshot::<Transform2D>();
        runner
    }

    /// 借用 App。
    #[must_use]
    pub fn app(&self) -> &App {
        &self.app
    }

    /// 可变借用 App。
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// 以固定 `real_dt = 1/60` 推进一帧（因此恰好一个 tick，除非暂停或改变了时间缩放）。
    /// 鼠标位置沿用最近一次 [`click`](Self::click) 的位置。
    pub fn frame(&mut self) -> &FrameOutput {
        self.frame_events(Vec::new())
    }

    fn frame_events(&mut self, events: Vec<InputEvent>) -> &FrameOutput {
        let input = FrameInput {
            real_dt: Time::FIXED_DT,
            window_size_px: self.window_size_px,
            mouse_pos_px: self.mouse_pos_px,
            events,
        };
        self.frame_with(input)
    }

    /// 在逻辑坐标 `logical_pos` 处单击左键：同一帧内按下并释放，鼠标停留在该位置（ADR-006）。
    pub fn click(&mut self, logical_pos: Vec2) {
        let px = self
            .app
            .world()
            .resources
            .get::<Viewport>()
            .map_or(logical_pos, |v| v.logical_to_px(logical_pos));
        self.mouse_pos_px = Some((px.x, px.y));
        self.frame_events(vec![
            InputEvent::PointerButton {
                button: MouseButton::Left,
                pressed: true,
                pos_px: Some(px),
            },
            InputEvent::PointerButton {
                button: MouseButton::Left,
                pressed: false,
                pos_px: Some(px),
            },
        ]);
    }

    /// 按一次键：同一帧内按下并释放（ADR-006）。
    pub fn press_key(&mut self, key: Key) {
        self.frame_events(vec![
            InputEvent::KeyPressed(key),
            InputEvent::KeyReleased(key),
        ]);
    }

    /// 连续推进 `n` 帧。
    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// 直接注入引擎输入，按当帧尺寸和 dt 驱动 UI，不向控件发送原始操作。对应 UC-73、UC-74、UC-87。
    /// 回放时按原顺序保留 [`InputEvent::CancelHeld`]。这也会取消此前 UI 的按键和指针按住状态。
    pub fn frame_with(&mut self, input: FrameInput) -> &FrameOutput {
        let cancel_held = input.events.contains(&InputEvent::CancelHeld);
        if cancel_held {
            // 直达帧没有待交付的 UI 松开。侧键等不经游戏映射的按钮也要取消。
            self.egui_ctx.input_mut(|i| {
                i.keys_down.clear();
                i.pointer = Default::default();
            });
        }
        // 即使本帧又恢复了焦点，旧的 UI 操作也已经取消。普通直达操作仍只给游戏。
        let cancel_pointer = cancel_held
            || input
                .events
                .iter()
                .any(|event| matches!(event, InputEvent::Focused(false) | InputEvent::PointerGone));
        if cancel_pointer
            && let Some(plugin) = self.egui_ctx.plugin_opt::<trellia_scene::EguiInput>()
        {
            plugin.lock().cancel_pointer(&self.egui_ctx);
        }
        let dt = input.real_dt;
        self.advance(input);
        self.run_ui(egui::RawInput::default(), dt, false)
    }

    /// 在同一个 egui 上下文中回放原始事件、映射游戏输入和绘制 UI。对应 UC-40～42、UC-74。
    ///
    /// 位置与 screen_rect 使用 egui 点，缩放来自 native_pixels_per_point。
    /// 与直达输入交替时，以游戏最近收到的焦点为准，显式焦点事件保持原顺序。
    /// 虚拟时间按 dt 累加，忽略 raw.time。首次或布局变化时先送一帧无按下的输入建立命中区域。
    pub fn frame_ui(&mut self, raw: egui::RawInput, dt: f32) -> &FrameOutput {
        self.egui_ctx
            .plugin_or_default::<trellia_scene::EguiInput>()
            .lock()
            .sync_focus(self.app.world().resources.expect::<Input>());
        self.run_ui(raw, dt, true)
    }

    fn advance(&mut self, input: FrameInput) {
        self.window_size_px = input.window_size_px;
        self.mouse_pos_px = input.mouse_pos_px;
        self.output = self.app.frame(input).clone();
        // 快照独立于 World 中的 DrawList，后者缩容不会归还此处的峰值（ADR-032）。
        let len = self.last_draw_list.len();
        self.last_draw_list.clear();
        let capacity = self.last_draw_list.capacity();
        if capacity > 2048 && len <= capacity / 4 {
            self.small_snapshots += 1;
            if self.small_snapshots == 64 {
                self.last_draw_list.shrink_to(2048.max(2 * len));
                self.small_snapshots = 0;
            }
        } else {
            self.small_snapshots = 0;
        }
        if let Some(list) = self.app.world_mut().resources.get_mut::<DrawList>() {
            self.last_draw_list.extend_from_slice(list.sorted());
        }
    }

    fn run_ui(&mut self, mut raw: egui::RawInput, dt: f32, replay: bool) -> &FrameOutput {
        self.ui_time += f64::from(dt.max(0.0));
        raw.time = Some(self.ui_time);
        let ctx = self.egui_ctx.clone();
        let native = raw
            .viewports
            .entry(raw.viewport_id)
            .or_default()
            .native_pixels_per_point
            .get_or_insert(self.native_ppp);
        self.native_ppp = *native;
        if raw.screen_rect.is_none() {
            let (w, h) = self.window_size_px;
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32, h as f32) / (self.native_ppp * ctx.zoom_factor()),
            ));
        }
        let mut out = ctx.run_ui(raw, |ui| {
            let first = ui.ctx().current_pass_index() == 0;
            if replay && first {
                let input = trellia_scene::EguiInput::collect(ui.ctx(), dt);
                trellia_gfx::SpritePickingPlugin::prepare_hover(self.app.world_mut(), || {
                    trellia_scene::EguiInput::blocks_hover(ui.ctx())
                });
                self.advance(input);
            }
            trellia_scene::run_ui_hooks(self.app.world_mut(), ui.ctx());
            // 与窗口一致。重排遍新增的请求留给下个外帧的首遍 UI。
            if first && let Some(queue) = self.app.world_mut().resources.get_mut::<AudioQueue>() {
                self.audio_log.extend(queue.drain());
            }
        });
        out.textures_delta.clear();
        &self.output
    }

    /// 自上次调用以来全部音频请求（每帧从 `AudioQueue` 累积，UC-53）。
    pub fn take_audio_log(&mut self) -> Vec<AudioRequest> {
        std::mem::take(&mut self.audio_log)
    }

    /// 上一帧排序后的 `DrawList` 快照（UC-27、UC-73）。
    #[must_use]
    pub fn last_draw_list(&self) -> &[DrawCmd] {
        &self.last_draw_list
    }

    /// 登记参与快照的组件类型；快照按登记顺序逐类型写出。重复登记被忽略。
    pub fn register_snapshot<T: Component + Snapshot>(&mut self) -> &mut Self {
        let id = TypeId::of::<T>();
        if !self.snapshot_writers.iter().any(|(t, _)| *t == id) {
            self.snapshot_writers.push((id, write_component::<T>));
        }
        self
    }

    /// World 的可比较快照：按登记顺序逐类型，类型内按 `Entity` 升序写出
    /// `[实体数 u32][(实体 id u64, 组件字节)…]`，全部小端序。
    #[must_use]
    pub fn snapshot(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (_, writer) in &self.snapshot_writers {
            writer(self.app.world(), &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trellia_core::{Stage, Vec2};

    struct Hp(u16);
    impl Snapshot for Hp {
        fn write(&self, out: &mut Vec<u8>) {
            out.extend(self.0.to_le_bytes());
        }
    }

    fn drift(world: &mut World) {
        for t in world.entities.query_mut::<&mut Transform2D>() {
            t.pos.x += 0.5;
        }
    }

    fn runner() -> HeadlessRunner {
        let mut app = App::new();
        app.add_system(Stage::FixedUpdate, drift);
        app.world_mut()
            .spawn((Transform2D::new(Vec2::new(1.0, 2.0)), Hp(3)));
        app.world_mut().spawn((Hp(9),));
        let mut runner = HeadlessRunner::new(app);
        runner.register_snapshot::<Hp>().register_snapshot::<Hp>();
        runner
    }

    #[test]
    fn frame_runs_exactly_one_tick() {
        let mut r = runner();
        r.frames(3);
        let time = r.app().world().resources.expect::<Time>();
        assert_eq!((time.fixed_tick, time.frame), (3, 3));
    }

    #[test]
    fn snapshot_layout_and_determinism() {
        let mut a = runner();
        let mut b = runner();
        a.frames(10);
        b.frames(10);
        let snap = a.snapshot();
        assert_eq!(snap, b.snapshot());
        // Transform2D：1 个实体 × (8 + 16) 字节；Hp：2 个实体 × (8 + 2) 字节；重复登记被忽略
        assert_eq!(snap.len(), 4 + 24 + 4 + 2 * 10);
        b.frames(1);
        assert_ne!(snap, b.snapshot());
    }

    #[test]
    #[should_panic(expected = "missing.png")]
    fn startup_errors_abort_construction() {
        let mut app = App::new();
        app.record_startup_error("读取失败 /assets/missing.png: not found");
        let _ = HeadlessRunner::new(app);
    }
}

#[cfg(test)]
mod p2_tests {
    use super::*;
    use trellia_gfx::{Color, DrawKind, Layer};
    #[test]
    fn snapshot_keeps_text_independent_and_returns_capacity_after_burst() {
        let mut app = App::new();
        let mut list = DrawList::default();
        for _ in 0..32768 {
            list.circle(Layer::WORLD, Vec2::ZERO, 1., Color::WHITE);
        }
        app.insert_resource(list);
        let mut runner = HeadlessRunner::new(app);
        runner.frame();
        assert_eq!(runner.last_draw_list().len(), 32768);
        let list = runner
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<DrawList>();
        list.clear();
        list.text_sorted(Layer::WORLD, 1., Vec2::ZERO, "last", 12., Color::WHITE);
        list.text_sorted(Layer::WORLD, -1., Vec2::ZERO, "first", 12., Color::WHITE);
        runner.frame();
        assert!(runner.last_draw_list.capacity() >= 32768);
        runner.frames(128);
        runner.app_mut().world_mut().resources.remove::<DrawList>();
        assert!(
            matches!(&runner.last_draw_list()[0].kind, DrawKind::Text{text,..} if text=="first")
        );
        assert_eq!(runner.last_draw_list()[1].seq, 0);
        assert_eq!(runner.last_draw_list.capacity(), 2048);
        runner.frame();
        assert!(runner.last_draw_list().is_empty());
    }
}
