//! 只编译到独立测量副本。保留 eframe 的重绘回调和原生事件循环。
use super::*;
use eframe::App as _;
use std::io::{BufWriter, Write};
use std::time::Duration;
use trellia_core::{Input, MouseButton, Time};
use trellia_scene::SceneStack;
const S: u64 = 1_000_000_000;

fn case() -> String {
    std::env::var("TRELLIA_E5_CASE").expect("use the E5 launcher")
}

pub(super) fn configure(app: &mut App) {
    #[cfg(e5_current)]
    {
        if matches!(case().as_str(), "wait" | "timer" | "manual-frozen") {
            app.insert_resource(RepaintPolicy::WhenFrozen);
        }
        if case() == "texture" {
            use trellia_assets::Handle;
            use trellia_gfx::{GfxPlugin, Layer, Rect};
            *app = App::new();
            let mut images = Assets::<Image>::default();
            let key = images.add(Image {
                width: 1025,
                height: 1,
                rgba: [213, 61, 137, 255].repeat(1025),
            });
            app.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)))
                .insert_resource(images)
                .insert_resource(key)
                .add_system(trellia_core::Stage::Render, |w| {
                    let k = *w.resources.expect::<Handle<Image>>();
                    w.resources.expect_mut::<DrawList>().sprite(
                        Layer::WORLD,
                        0.,
                        k,
                        Rect::from_min_size(Vec2::ZERO, Vec2::new(1025., 1.)),
                        Rect::from_min_size(Vec2::ZERO, Vec2::new(1280., 720.)),
                    );
                });
        }
    }
    #[cfg(not(e5_current))]
    let _ = app;
}

#[derive(Default)]
struct Row {
    ns: u64,
    previous: i64,
    logic: usize,
    passes: usize,
    ui_ns: u64,
    end_ui_ns: u64,
    frame: u64,
    tick: u64,
    scene: &'static str,
    commands: usize,
    turrets: i32,
    input: &'static str,
    injected_ns: u64,
    ingame: bool,
    edge: bool,
    x: f32,
    y: f32,
    focused: bool,
    visible: i8,
    w: f32,
    h: f32,
    ppp: f32,
    reported: usize,
    effective: usize,
    cache: usize,
    issues: usize,
    animation: u64,
    event_mask: u32,
    discarded: f32,
}

pub(super) struct Probe {
    inner: EguiApp,
    mode: String,
    path: std::path::PathBuf,
    epoch: Instant,
    dry_ns: Option<u64>,
    rows: Vec<Row>,
    real_limit: Option<usize>,
    shots: usize,
    asked: bool,
    clicks: usize,
    paused: bool,
    warm: Option<u64>,
    start: Option<u64>,
    finish: Option<u64>,
    recovered: usize,
    sequence: u64,
    done: bool,
    check_turrets: bool,
}

fn emit(label: &str, ns: u64) {
    println!("{label} {ns}");
    std::io::stdout().flush().expect("marker");
}

impl Probe {
    pub(super) fn new(inner: EguiApp, gl: bool) -> Self {
        println!(
            "CONTEXT {} SILENT {} CASE {}",
            gl,
            inner.audio.is_silent(),
            case()
        );
        std::io::stdout().flush().expect("context");
        Self {
            inner,
            mode: case(),
            path: std::env::var_os("TRELLIA_E5_CSV").expect("CSV").into(),
            epoch: Instant::now(),
            dry_ns: None,
            rows: Vec::with_capacity(24000),
            real_limit: None,
            shots: 0,
            asked: false,
            clicks: 0,
            paused: false,
            warm: None,
            start: None,
            finish: None,
            recovered: 0,
            sequence: 0,
            done: false,
            check_turrets: false,
        }
    }
    fn now(&self) -> u64 {
        self.dry_ns
            .unwrap_or_else(|| self.epoch.elapsed().as_nanos() as u64)
    }
    fn idle(&self) -> bool {
        matches!(self.mode.as_str(), "pause" | "wait" | "timer")
    }
    fn manual(&self) -> bool {
        self.mode.starts_with("manual")
    }
    fn input(&mut self, raw: &mut egui::RawInput, ctx: &egui::Context, now: u64) -> &'static str {
        if self.manual() {
            return "-";
        }
        if self.mode == "texture" {
            if let Some(cap) = self.real_limit.filter(|c| *c >= 1025) {
                raw.max_texture_side = Some(if self.shots == 1 { 1024 } else { cap });
            }
            return "-";
        }
        let r = self.inner.app.world().resources.expect::<Time>();
        let tick = r.fixed_tick;
        if self.shots == 0 {
            return "-";
        }
        if self.mode != "sprites" && (self.clicks == 0 || (self.clicks == 1 && tick >= 399)) {
            let v = self.inner.app.world().resources.expect::<Viewport>();
            let px = v.logical_to_px(Vec2::new(150. + self.clicks as f32 * 100., 400.))
                / ctx.pixels_per_point();
            let pos = egui::pos2(px.x, px.y);
            raw.events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                raw.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            self.clicks += 1;
            return if self.clicks == 1 { "cell0" } else { "cell1" };
        }
        if self.mode == "battle" && self.warm.is_none() {
            self.warm = Some(now);
        }
        if self.idle() && !self.paused && tick >= 600 {
            self.paused = true;
            key(raw, egui::Key::Escape);
            return "esc";
        }
        if self.start.is_none() && self.warm.is_some_and(|w| now >= w + 10 * S) {
            self.start = Some(now);
            emit("START", now);
        }
        if let Some(start) = self.start {
            let period = if self.idle() { 60 * S } else { 30 * S };
            if self.finish.is_none() && now >= start + period {
                self.finish = Some(now);
                emit("END", now);
                if self.idle() {
                    key(raw, egui::Key::Space);
                    return "space";
                }
            }
        }
        "-"
    }
    fn shot(&mut self, raw: &egui::RawInput, now: u64) {
        for e in &raw.events {
            if let egui::Event::Screenshot { image, .. } = e {
                let (w, h) = (image.width(), image.height());
                let pixel = image[(w / 2, h / 3)].to_array();
                let colored = image
                    .pixels
                    .iter()
                    .any(|p| p.r() > 8 || p.g() > 8 || p.b() > 8);
                println!(
                    "PIXEL {now} {} {w} {h} {} {} {} {} {colored}",
                    self.shots, pixel[0], pixel[1], pixel[2], pixel[3]
                );
                std::io::stdout().flush().expect("shot");
                self.shots += 1;
                self.asked = false;
                if self.mode == "sprites" && self.warm.is_none() {
                    self.warm = Some(now);
                }
            }
        }
    }
    fn deadline(&mut self, ctx: &egui::Context, now: u64) {
        if !self.idle() || self.finish.is_some() {
            return;
        }
        if let Some(warm) = self.warm {
            let due = if let Some(start) = self.start {
                if self.mode == "timer" {
                    let seq = now.saturating_sub(start) / (S / 4);
                    self.sequence = seq;
                    let p = egui::pos2(34. + (seq % 8) as f32 * 10., 35.);
                    ctx.debug_painter()
                        .circle_filled(p, 4., egui::Color32::WHITE);
                    (start + (seq + 1) * (S / 4)).min(start + 60 * S)
                } else {
                    start + 60 * S
                }
            } else {
                warm + 10 * S
            };
            ctx.request_repaint_after(Duration::from_nanos(due.saturating_sub(now)));
        }
    }
}

fn key(raw: &mut egui::RawInput, key: egui::Key) {
    for pressed in [true, false] {
        raw.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        });
    }
}

impl eframe::App for Probe {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            self.inner.raw_input_hook(ctx, raw);
            return;
        }
        let now = self.now();
        self.real_limit = raw.max_texture_side.or(self.real_limit);
        let mut mask = 0;
        for event in &raw.events {
            mask |= match event {
                egui::Event::PointerButton { pressed: true, .. } => 1,
                egui::Event::Key {
                    pressed: true, key, ..
                } => match key {
                    egui::Key::F1 => 2,
                    egui::Key::F2 => 4,
                    egui::Key::Escape => 8,
                    egui::Key::Space => 16,
                    _ => 32,
                },
                _ => 0,
            };
        }
        self.shot(raw, now);
        let input = self.input(raw, ctx, now);
        self.rows.push(Row {
            ns: now,
            previous: -1,
            turrets: -1,
            scene: "LogicOnly",
            input,
            injected_ns: if input == "-" { 0 } else { self.now() },
            focused: raw.focused,
            visible: raw.viewport().visible().map_or(-1, i8::from),
            reported: self.real_limit.unwrap_or(0),
            event_mask: mask,
            ..Default::default()
        });
        self.inner.raw_input_hook(ctx, raw);
    }
    fn logic(&mut self, ctx: &egui::Context, f: &mut eframe::Frame) {
        if let Some(row) = self.rows.last_mut() {
            row.logic += 1;
            row.previous = f
                .info()
                .cpu_usage
                .map_or(-1, |t| (f64::from(t) * 1e9).round() as i64);
        }
        self.inner.logic(ctx, f);
    }
    fn ui(&mut self, ui: &mut egui::Ui, f: &mut eframe::Frame) {
        let t = Instant::now();
        self.inner.ui(ui, f);
        let elapsed = t.elapsed().as_nanos() as u64;
        let ctx = ui.ctx();
        let now = self.now();
        let first = ctx.current_pass_index() == 0;
        let texture = self.mode == "texture";
        let manual = self.manual();
        let idle = self.idle();
        let r = &self.inner.app.world().resources;
        let time = r.expect::<Time>();
        let scene = r
            .get::<SceneStack>()
            .and_then(|s| s.top_name())
            .unwrap_or("Texture");
        let v = r.expect::<Viewport>();
        let row = self.rows.last_mut().expect("root input");
        row.passes += 1;
        row.ui_ns += elapsed;
        row.end_ui_ns = now;
        row.frame = time.frame;
        row.tick = time.fixed_tick;
        row.scene = scene;
        row.commands = r.expect::<DrawList>().len();
        row.ppp = ctx.pixels_per_point();
        row.w = v.window_size_px.x;
        row.h = v.window_size_px.y;
        let i = r.expect::<Input>();
        if first {
            row.edge = i.mouse_just_pressed(MouseButton::Left);
            #[cfg(e5_current)]
            {
                row.ingame = i.presses(MouseButton::Left).next().is_some();
            }
            #[cfg(not(e5_current))]
            {
                row.ingame = row.edge;
            }
            let p = i.mouse_pos.unwrap_or(Vec2::splat(-1.));
            row.x = p.x;
            row.y = p.y;
            if self.rows.len() == 1 {
                emit("UI", now);
            }
        }
        let row = self.rows.last_mut().expect("root input");
        let cap = ctx.input(|i| i.max_texture_side);
        #[cfg(e5_current)]
        {
            row.discarded = time.discarded_real_dt;
            row.effective = self.inner.window.limits(cap).effective_max_side;
            row.issues = r.expect::<TextureDiagnostics>().iter().count();
            row.cache = self.inner.textures.requested.len();
        }
        #[cfg(not(e5_current))]
        {
            row.effective = cap;
            row.cache = self.inner.textures.len();
        }
        if first && !self.check_turrets && self.clicks == 2 && time.fixed_tick >= 500 {
            row.turrets = ctx.graphics(|g| {
                g.get(ui.painter().layer_id())
                    .into_iter()
                    .flat_map(|l| l.all_entries())
                    .filter(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="T"))
                    .count() as i32
            });
            self.check_turrets = true;
        }
        if idle && self.warm.is_none() && scene == "Paused" {
            self.warm = Some(now);
        }
        if !self.asked && self.shots < if texture { 3 } else { 1 } && first {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            self.asked = true;
        }
        self.deadline(ctx, now);
        self.rows.last_mut().expect("row").animation = self.sequence;
        if first && self.finish.is_some() {
            self.recovered += 1;
        }
        if !manual
            && !self.done
            && ((texture && self.shots >= 3) || self.recovered >= if idle { 62 } else { 2 })
        {
            self.done = true;
            emit("DONE", now);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if let Err(e) = self.write() {
            eprintln!("E5 output: {e}");
        }
    }
}
impl Probe {
    fn write(&self) -> std::io::Result<()> {
        let mut f = BufWriter::new(
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&self.path)?,
        );
        writeln!(
            f,
            "id,ns,prev_cpu_ns,logic,passes,ui_ns,frame,tick,scene,commands,input,injected_ns,game_click,x,y,focus,visible,w,h,ppp,reported,effective,cache,issues,animation,event_mask,turrets,discarded,end_ui_ns,button_edge"
        )?;
        for (i, r) in self.rows.iter().enumerate() {
            writeln!(
                f,
                "{i},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.ns,
                r.previous,
                r.logic,
                r.passes,
                r.ui_ns,
                r.frame,
                r.tick,
                r.scene,
                r.commands,
                r.input,
                r.injected_ns,
                r.ingame as u8,
                r.x,
                r.y,
                r.focused as u8,
                r.visible,
                r.w,
                r.h,
                r.ppp,
                r.reported,
                r.effective,
                r.cache,
                r.issues,
                r.animation,
                r.event_mask,
                r.turrets,
                r.discarded,
                r.end_ui_ns,
                r.edge as u8
            )?;
        }
        f.flush()
    }
}

// 独立自检只走 egui 与实际后端，不产生原生首帧、驱动读回或时钟测量。
pub(super) fn dry(app: App, title: String) {
    let ctx = egui::Context::default();
    #[cfg(e5_current)]
    ctx.add_plugin(trellia_scene::EguiInput::default());
    let mut frame = eframe::Frame::_new_kittest();
    let mut probe = Probe::new(EguiApp::new(app, title), false);
    assert!(probe.inner.audio.is_silent());
    #[cfg(e5_current)]
    if probe.mode == "manual-frozen" {
        controls(&mut probe, &ctx, &mut frame);
        return;
    }
    let mut now = 0;
    let mut requests = 0;
    for n in 0..3600 {
        if n == 1 || (probe.mode == "texture" && (n == 2 || n == 3)) {
            probe.shots += 1;
            if probe.mode == "sprites" {
                probe.warm = Some(now);
            }
        }
        probe.dry_ns = Some(now);
        let mut raw = egui::RawInput {
            time: Some(now as f64 / S as f64),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000., 720.),
            )),
            max_texture_side: Some(2048),
            focused: true,
            ..Default::default()
        };
        probe.raw_input_hook(&ctx, &mut raw);
        probe.inner.last_frame = Some(Instant::now() - Duration::from_secs_f64(1. / 60.));
        let mut out = ctx.run_ui(raw, |ui| {
            probe.logic(&ctx, &mut frame);
            probe.ui(ui, &mut frame);
        });
        if probe.mode == "texture" && n < 3 {
            let cross = out
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::LineSegment { .. }))
                .count();
            let meshes = out
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::Mesh(_)))
                .count();
            assert_eq!((cross, meshes), if n == 1 { (2, 0) } else { (0, 1) });
        }
        requests += out
            .textures_delta
            .set
            .keys()
            .filter(|id| **id != egui::TextureId::default())
            .count();
        out.textures_delta.clear();
        if probe.done {
            break;
        }
        now += if probe.finish.is_none() && probe.warm.is_some() && probe.idle() {
            if probe.start.is_none() {
                10 * S
            } else if probe.mode == "timer" {
                S / 4
            } else {
                60 * S
            }
        } else {
            16_666_667
        };
    }
    assert!(probe.done);
    if probe.mode == "texture" {
        assert_eq!(
            probe
                .rows
                .iter()
                .take(3)
                .map(|r| r.issues)
                .collect::<Vec<_>>(),
            [0, 1, 0]
        );
        assert_eq!(requests, 1);
    }
    println!("DRY requests={requests} rows={}", probe.rows.len());
}

// 当前版额外输入对照，独立于测试帧计时。
#[cfg(e5_current)]
fn controls(probe: &mut Probe, ctx: &egui::Context, frame: &mut eframe::Frame) {
    use trellia_core::SimulationControl;
    trellia_scene::add_ui_hook(&mut probe.inner.app, |_, ctx| {
        egui::Area::new("capture".into())
            .fade_in(false)
            .fixed_pos(egui::pos2(400., 200.))
            .show(ctx, |ui| {
                ui.allocate_response(egui::vec2(90., 90.), egui::Sense::click());
            });
    });
    for n in 0..16 {
        probe.dry_ns = Some(n * 16_666_667);
        let mut raw = egui::RawInput {
            time: Some(n as f64 / 60.),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960., 360.),
            )),
            max_texture_side: Some(2048),
            focused: n != 10,
            ..Default::default()
        };
        let viewport = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        viewport.native_pixels_per_point = Some(2.);
        viewport.minimized = Some(n == 12);
        if let Some(pos) = match n {
            2 => Some(egui::pos2(480., 180.)),
            3 => Some(egui::pos2(50., 180.)),
            4 => Some(egui::pos2(420., 220.)),
            _ => None,
        } {
            raw.events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                raw.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
        }
        let c = probe
            .inner
            .app
            .world_mut()
            .resources
            .expect_mut::<SimulationControl>();
        match n {
            5 => c.set_debug_paused(true),
            6 => c.request_step(),
            8 => c.set_debug_paused(false),
            10 => raw.events.push(egui::Event::WindowFocused(false)),
            11 => raw.events.push(egui::Event::WindowFocused(true)),
            15 => raw
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close),
            _ => {}
        }
        probe.raw_input_hook(ctx, &mut raw);
        if n == 12 {
            let _ = ctx.run_logic(&raw, |c| probe.logic(c, frame));
            continue;
        }
        probe.inner.last_frame = Some(
            Instant::now()
                - if n == 13 {
                    Duration::from_secs(8)
                } else {
                    Duration::from_secs_f64(1. / 60.)
                },
        );
        let mut out = ctx.run_ui(raw, |ui| {
            probe.logic(ctx, frame);
            probe.ui(ui, frame);
        });
        if n == 15 {
            assert!(
                out.viewport_output[&egui::ViewportId::ROOT]
                    .commands
                    .contains(&egui::ViewportCommand::Close)
            );
        }
        out.textures_delta.clear();
    }
    let r = &probe.rows;
    assert_eq!((r[2].w, r[2].h, r[2].ppp), (1920., 720., 2.));
    assert!(r[2].ingame && r[3].edge && !r[3].ingame && !r[4].edge);
    assert_eq!((r[2].x, r[2].y, r[3].x, r[3].y), (640., 360., -220., 360.));
    assert_eq!(r[5].tick, r[4].tick);
    assert_eq!(r[6].tick, r[5].tick + 1);
    assert_eq!(r[7].tick, r[6].tick);
    assert_eq!(r[12].passes, 0);
    assert!(r[13].discarded >= 8. && r[13].tick == r[11].tick && r[14].tick > r[13].tick);
    println!("DRY controls close=true");
}
