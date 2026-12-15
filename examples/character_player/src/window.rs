//! 窗口播放（G3.6）：整只角色共用根深度，点击按最近画面拾取，UI 优先（ADR-012、ADR-036）。
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{LineWriter, Write as _};
use std::path::{Path, PathBuf};

use trellia::{egui, prelude::*};
use trellia_animation::{Affine2, Control, Cue, Event, Op, Performer, Phase, Verdict};

use crate::output::{self, Created, Reserved};
use crate::{INSTANCE, Package};

/// 逻辑画面尺寸。
pub const SIZE: Vec2 = Vec2::new(960., 640.);
const ROOT: Vec2 = Vec2::new(480., 540.);
const SCALE: f32 = 2.;
/// 整只角色共用的排序深度，插槽顺序由提交顺序保持。
const DEPTH: f32 = 540.;
/// 提示在画面上停留的演出时间。
const FLASH: u64 = 3600;
/// 常驻日志上限。满时丢弃较早的一半，容量保持不变；完整记录用 `--log` 流式写出。
pub const LOG_CAP: usize = 64;
/// 推进失败后等待重试的控制上限，超出时丢弃最早的。
pub const RETRY_CAP: usize = 32;
/// 诊断面板显示的最近记录条数。
const RECENT: usize = 6;

/// 窗口选项。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// 追加的回退字体，用于显示中文名称。缺省只显示 ASCII 文字。
    pub font: Option<PathBuf>,
    /// 截图验收：按固定脚本推进、截图并写日志后自动关闭。目录中的输出文件须尚不存在。
    pub capture: Option<PathBuf>,
    /// 完整记录逐行写入的新文件，已存在时拒绝启动。截图模式缺省写到输出目录的 log.txt。
    pub log: Option<PathBuf>,
}
impl Options {
    /// 解析 `--font`、`--capture`、`--log`。
    ///
    /// # Errors
    /// 未知参数、重复参数或缺少值。
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self::default();
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let slot = match flag.as_str() {
                "--font" => &mut o.font,
                "--capture" => &mut o.capture,
                "--log" => &mut o.log,
                _ => return Err(format!("未知参数 {flag}")),
            };
            if slot.is_some() {
                return Err(format!("{flag} 重复"));
            }
            let value = it
                .next()
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{flag} 缺少参数"))?;
            *slot = Some(PathBuf::from(value));
        }
        Ok(o)
    }
}

/// 已交付事实的累计计数，不随常驻日志截断。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// 已交付的控制回执。
    pub acks: u64,
    /// 其中生效的。
    pub accepted: u64,
    /// 已交付的标记。
    pub markers: u64,
    /// 已交付的完成。
    pub completes: u64,
    /// 未提交的推进次数。
    pub failures: u64,
    /// 未提交即作废的控制：等待重试过久，或被随后的重置取代。
    pub dropped: u64,
}

/// 播放中的唯一角色及宿主状态。
pub struct Show {
    performer: Performer,
    sprites: BTreeMap<u32, (Handle<Image>, Rect)>,
    title: String,
    cues: BTreeMap<u32, String>,
    trigger: Option<u32>,
    cjk: bool,
    seq: u64,
    /// 诊断面板登记、交给下一次推进的控制。
    pending: Vec<Control>,
    /// 已编号、尚未成功提交的控制，失败后携原序号重试。
    retry: Vec<Op>,
    log: Vec<String>,
    journal: Option<LineWriter<File>>,
    tally: Tally,
    flash: Option<(u64, String)>,
    error: Option<String>,
    diag: bool,
}
impl Show {
    /// 当前演出状态。
    #[must_use]
    pub fn performer(&self) -> &Performer {
        &self.performer
    }
    /// 最近的提示、回执与失败记录，至多 [LOG_CAP] 条。
    #[must_use]
    pub fn log(&self) -> &[String] {
        &self.log
    }
    /// 常驻日志的缓冲容量。
    #[must_use]
    pub fn log_capacity(&self) -> usize {
        self.log.capacity()
    }
    /// 已交付事实的累计计数。
    #[must_use]
    pub fn tally(&self) -> Tally {
        self.tally
    }
    /// 正在显示的提示。
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        let time = self.performer.status().time;
        self.flash
            .as_ref()
            .filter(|(until, _)| time < *until)
            .map(|(_, text)| text.as_str())
    }
    /// 最近一次推进失败的原因，成功或重置后清除。
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// 等待重试的控制数。
    #[must_use]
    pub fn retrying(&self) -> usize {
        self.retry.len()
    }
    /// 诊断面板是否打开。
    #[must_use]
    pub fn diagnostics(&self) -> bool {
        self.diag
    }
    /// 角色根的放置变换。
    #[must_use]
    pub fn placement() -> Affine2 {
        Affine2::from_scale_angle_translation(Vec2::splat(SCALE), 0., ROOT)
    }
    /// 按最近一次提交的画面拾取，返回命中的插槽。
    #[must_use]
    pub fn hit(&self, p: Vec2) -> Option<u32> {
        let pose = self.performer.pose();
        pose.hit(p).map(|(i, _)| pose.parts()[i].slot)
    }

    fn name(&self, id: u32) -> String {
        match self.cues.get(&id) {
            Some(n) if self.cjk && !n.is_empty() => n.clone(),
            _ => format!("cue {id}"),
        }
    }

    /// 记一行：常驻日志有上限，完整记录按需流式写出。
    fn record(&mut self, line: String) {
        if let Some(j) = &mut self.journal
            && let Err(e) = writeln!(j, "{line}")
        {
            eprintln!("日志写入失败，停止记录：{e}");
            self.journal = None;
        }
        if self.log.len() == LOG_CAP {
            self.log.drain(..LOG_CAP / 2);
        }
        self.log.push(line);
    }

    /// 宿主每个外帧提交一次增量和本帧控制，并在候选状态上求画面。
    /// 失败时时钟、通知与画面都不提交，控制保留原序号下次重试。
    fn advance(&mut self, dt: u64, controls: &[Control]) {
        let at = self.performer.status().time;
        // 同刻控制中重置优先（ADR-035），排在重置之前、尚未提交的输入随之作废，免得重置后又被触发。
        let start = controls.iter().rposition(|c| *c == Control::Reset);
        if let Some(k) = start {
            self.tally.dropped += (self.retry.len() + k) as u64;
            self.retry.clear();
        }
        for &control in &controls[start.unwrap_or(0)..] {
            self.seq += 1;
            self.retry.push(Op {
                instance: INSTANCE,
                seq: self.seq,
                at,
                expect: None,
                control,
            });
        }
        if self.retry.len() > RETRY_CAP {
            let n = self.retry.len() - RETRY_CAP;
            self.retry.drain(..n);
            self.tally.dropped += n as u64;
        }
        let mut lines = Vec::new();
        let mut markers: Vec<Cue> = Vec::new();
        let mut reset = false;
        match self
            .performer
            .advance_with_pose(dt, &self.retry, Self::placement())
        {
            Ok(out) => {
                for a in out.acks {
                    self.tally.acks += 1;
                    if a.verdict == Verdict::Accepted {
                        self.tally.accepted += 1;
                        reset |= self
                            .retry
                            .iter()
                            .any(|o| o.seq == a.seq && o.control == Control::Reset);
                    }
                    lines.push(format!("op {} {:?}", a.seq, a.verdict));
                }
                for c in out.cues {
                    let text = match c.event {
                        Event::Marker(id) => {
                            self.tally.markers += 1;
                            markers.push(*c);
                            format!("t={} marker {id}", c.time)
                        }
                        Event::Complete => {
                            self.tally.completes += 1;
                            format!("t={} clip {} complete", c.time, c.clip)
                        }
                    };
                    lines.push(text);
                }
                self.retry.clear();
                self.error = None;
            }
            Err(e) => {
                self.tally.failures += 1;
                let message = e.to_string();
                // 持续失败时只在原因变化时记一行。
                if self.error.as_ref() != Some(&message) {
                    lines.push(format!("advance failed: {message}"));
                }
                self.error = Some(message);
            }
        }
        if reset {
            // 重置成功：旧提示与面板登记的旧输入作废，已交付的记录与计数保留。
            self.flash = None;
            self.pending.clear();
            let s = self.performer.status();
            markers.retain(|c| {
                c.layer == trellia_animation::Layer::Idle && c.generation == s.idle_generation
            });
        }
        if let Some(c) = markers.last()
            && let Event::Marker(id) = c.event
        {
            self.flash = Some((c.time + FLASH, self.name(id)));
        }
        for line in lines {
            self.record(line);
        }
    }
}

/// 把已打开的目录装配成窗口 App。测试可用无窗口运行器驱动同一个 App。
///
/// # Errors
/// 角色没有交互预设。
pub fn app(pkg: Package, options: &Options) -> Result<App, String> {
    let mut performer =
        Performer::new(pkg.character.clone(), INSTANCE).map_err(|e| e.to_string())?;
    // 首帧之前的画面；失败时显示原因，首次成功推进后补上。
    let error = performer
        .evaluate(Show::placement())
        .err()
        .map(|e| e.to_string());
    let mut images = Assets::default();
    let handles: Vec<_> = pkg
        .pictures
        .into_iter()
        .map(|p| {
            let src = Rect::from_min_size(
                Vec2::ZERO,
                Vec2::new(p.image.width as f32, p.image.height as f32),
            );
            (images.add(p.image), src)
        })
        .collect();
    let sprites = pkg
        .attachments
        .iter()
        .map(|(&a, &i)| (a, handles[i]))
        .collect();
    let show = Show {
        performer,
        sprites,
        title: if options.font.is_some() {
            pkg.name
        } else {
            format!("Character {}", pkg.character.id())
        },
        cues: pkg.cues,
        trigger: pkg.triggers.first().map(|t| t.0),
        cjk: options.font.is_some(),
        seq: 0,
        pending: Vec::new(),
        retry: Vec::with_capacity(RETRY_CAP + 4),
        log: Vec::with_capacity(LOG_CAP),
        journal: None,
        tally: Tally::default(),
        flash: None,
        error,
        diag: false,
    };
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(SIZE))
        .insert_resource(images)
        .insert_resource(show)
        .add_system(Stage::Update, update)
        .add_system(Stage::Render, draw);
    trellia::scene::add_ui_hook(&mut app, panel);
    // 输出文件放在最后独占新建，之前的任何失败都不会在磁盘上留下东西。
    let created = outputs_into(&mut app, options)?;
    if let Some(dir) = &options.capture
        && let Err(e) = capture::enable(&mut app)
    {
        drop(app);
        for c in &created {
            let _ = c.remove_if_untouched();
        }
        return Err(format!("{}：{e}", dir.display()));
    }
    Ok(app)
}

/// 本次启动新建的输出文件，供启动失败时撤销。
struct Outputs(Vec<Created>);

/// 本次启动新建的输出文件。
#[must_use]
pub fn outputs(app: &App) -> Vec<Created> {
    app.world()
        .resources
        .get::<Outputs>()
        .map(|o| o.0.clone())
        .unwrap_or_default()
}

/// 预留截图与日志文件：全部独占新建成功才返回，否则撤销本次已建的。
fn outputs_into(app: &mut App, options: &Options) -> Result<Vec<Created>, String> {
    let mut reserved = match &options.capture {
        Some(dir) => {
            let mut names: Vec<String> = capture::SHOTS
                .iter()
                .map(|s| format!("{}.ppm", s.1))
                .collect();
            if options.log.is_none() {
                names.push(capture::LOG.to_owned());
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Some(Reserved::new(dir, &names).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let mut created = reserved.as_ref().map(Reserved::created).unwrap_or_default();
    let journal = match &options.log {
        Some(path) => match output::create_new(path) {
            Ok((file, c)) => {
                created.push(c);
                Some(file)
            }
            Err(e) => {
                if let Some(r) = reserved {
                    r.discard();
                }
                return Err(e.to_string());
            }
        },
        None => reserved.as_mut().and_then(|r| r.take(capture::LOG)),
    };
    app.world_mut().resources.expect_mut::<Show>().journal = journal.map(LineWriter::new);
    if let (Some(files), Some(dir)) = (reserved, &options.capture) {
        app.insert_resource(capture::Files(files, dir.clone()));
    }
    app.insert_resource(Outputs(created.clone()));
    Ok(created)
}

fn check_font(font: &Path) -> Result<(), String> {
    match std::fs::metadata(font) {
        Ok(m) if m.is_file() => Ok(()),
        Ok(_) => Err(format!("字体 {} 不是文件", font.display())),
        Err(e) => Err(format!("字体 {}：{e}", font.display())),
    }
}

/// 打开窗口播放直到关闭。
///
/// # Errors
/// 装配或窗口后端失败。
pub fn play(pkg: Package, options: Options) -> Result<(), String> {
    let title = format!(
        "Trellia  /  {}",
        pkg.root
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    );
    // 先查字体，再新建输出文件；后端启动失败时只撤销本次新建且仍为空的文件。
    if let Some(font) = &options.font {
        check_font(font)?;
    }
    let app = app(pkg, &options)?;
    let created = outputs(&app);
    trellia::run_egui(
        app,
        trellia::RunConfig {
            title,
            logical_size: SIZE,
            initial_window_px: (960, 640),
            font_path: options.font,
            ..Default::default()
        },
    )
    .map_err(|e| {
        for c in &created {
            let _ = c.remove_if_untouched();
        }
        e.to_string()
    })
}

fn update(w: &mut World) {
    if w.resources.contains::<capture::Capture>() {
        return;
    }
    let time = w.resources.expect::<Time>();
    // 固定步把真实时间累计成整数 tick，余量留在引擎累加器里。
    let per_tick =
        (f64::from(time.fixed_dt) * f64::from(trellia_animation::UNITS_PER_SECOND)).round() as u64;
    let dt = u64::from(time.ticks_this_frame) * per_tick;
    let input = w.resources.expect::<Input>();
    let presses: Vec<Vec2> = input.presses(MouseButton::Left).collect();
    let pause = input.key_just_pressed(Key::Space);
    let reset = input.key_just_pressed(Key::Digit0);
    let diag = input.key_just_pressed(Key::F1);
    let show = w.resources.expect_mut::<Show>();
    let mut controls = std::mem::take(&mut show.pending);
    for p in presses {
        if let Some(t) = show.trigger
            && show.hit(p).is_some()
        {
            controls.push(Control::Trigger(t));
        }
    }
    if pause {
        controls.push(if show.performer.status().paused {
            Control::Resume
        } else {
            Control::Pause
        });
    }
    if reset {
        controls.push(Control::Reset);
    }
    if diag {
        show.diag ^= true;
    }
    show.advance(dt, &controls);
}

fn draw(w: &mut World) {
    let mut list = std::mem::take(w.resources.expect_mut::<DrawList>());
    let show = w.resources.expect_mut::<Show>();
    let paper = Color::from_hex(0xfff3d9);
    let dim = Color::from_hex(0xa4bad1);
    let accent = Color::from_hex(0xffb35c);
    list.rect(
        Layer::BACKGROUND,
        Rect::from_min_size(Vec2::ZERO, SIZE),
        Color::from_hex(0x13233a),
    );
    list.rect(
        Layer::BACKGROUND,
        Rect::from_center_size(ROOT + Vec2::new(0., 10.), Vec2::new(360., 8.)),
        Color::from_hex(0x0d1a2b),
    );
    list.text(
        Layer::OVERLAY,
        Vec2::new(32., 22.),
        show.title.clone(),
        28.,
        paper,
    );
    let status = show.performer.status();
    if status.paused {
        list.text(Layer::OVERLAY, Vec2::new(820., 28.), "PAUSED", 18., accent);
    }
    // 只画最近一次提交的画面；推进失败时保留它并显示原因。
    for p in show.performer.pose().parts() {
        let Some(&(image, src)) = show.sprites.get(&p.attachment) else {
            continue;
        };
        let quad = AffineQuad {
            origin: p.origin,
            u: p.u,
            v: p.v,
        };
        list.affine(
            Layer::WORLD,
            DEPTH,
            image,
            src,
            quad,
            Color::WHITE.with_alpha(p.opacity),
        );
    }
    if let Some(e) = &show.error {
        list.text(Layer::OVERLAY, Vec2::new(32., 80.), e.clone(), 16., accent);
    }
    if let Some(text) = show.notice() {
        let at = ROOT + Vec2::new(190., -400.);
        for (i, r) in [26., 18., 10.].into_iter().enumerate() {
            let c = if i % 2 == 0 {
                accent
            } else {
                Color::from_hex(0x13233a)
            };
            list.circle(Layer::OVERLAY, at, r, c);
        }
        list.text(
            Layer::OVERLAY,
            at + Vec2::new(36., -12.),
            text.to_owned(),
            22.,
            accent,
        );
    }
    list.text(
        Layer::OVERLAY,
        Vec2::new(32., 604.),
        "Click the character    Space  pause / resume    0  reset    F1  diagnostics",
        16.,
        dim,
    );
    *w.resources.expect_mut::<DrawList>() = list;
}

/// 诊断面板。按钮只在首遍布局登记控制，交给下一次推进。
fn panel(w: &mut World, ctx: &egui::Context) {
    let show = w.resources.expect_mut::<Show>();
    if !show.diag {
        return;
    }
    let s = show.performer.status();
    let mut controls = Vec::new();
    egui::Window::new("Diagnostics")
        .anchor(egui::Align2::LEFT_BOTTOM, [16., -44.])
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(format!(
                "idle   clip {}  {:>4}  cycle {}",
                s.idle_clip, s.idle_position, s.idle_cycle
            ));
            let phase = match s.phase {
                Phase::Idle => "idle only",
                Phase::Active => "playing",
                Phase::Return => "returning",
            };
            ui.label(format!(
                "response  gen {}  {phase}  clip {}",
                s.generation,
                s.clip
                    .map_or_else(|| "-".to_owned(), |c| format!("{c} @ {}", s.position))
            ));
            ui.add(egui::ProgressBar::new(s.weight).text(format!("weight {:.2}", s.weight)));
            ui.separator();
            for line in &show.log[show.log.len().saturating_sub(RECENT)..] {
                ui.monospace(line);
            }
            ui.horizontal(|ui| {
                let label = if s.paused { "Resume" } else { "Pause" };
                if ui.button(label).clicked() {
                    controls.push(if s.paused {
                        Control::Resume
                    } else {
                        Control::Pause
                    });
                }
                if ui.button("Reset").clicked() {
                    controls.push(Control::Reset);
                }
            });
        });
    if ctx.current_pass_index() == 0 {
        show.pending.extend(controls);
    }
}

mod capture {
    //! 固定脚本推进后读取原生帧缓冲，截图与日志写入指定目录后自动关闭。
    use super::*;

    /// 截图时刻、文件名、是否打开诊断面板。
    pub(super) const SHOTS: [(u64, &str, bool); 5] = [
        (1680, "1-blink", false),
        (1800, "2-bell", false),
        (6480, "3-blink", false),
        (7560, "4-return", false),
        (7560, "5-panel", true),
    ];

    /// 截图模式缺省的完整记录文件名。
    pub(super) const LOG: &str = "log.txt";

    /// 启动时独占新建的截图文件与输出目录。
    pub(super) struct Files(pub(super) Reserved, pub(super) PathBuf);

    pub(super) struct Capture {
        index: usize,
        frames: u32,
    }

    pub(super) fn enable(app: &mut App) -> std::io::Result<()> {
        let show = app.world_mut().resources.expect_mut::<Show>();
        // 经同一命中路径点击躯干中心，而不是直接构造触发。
        let Some(&p) = show.performer.pose().parts().first() else {
            return Err(std::io::Error::other("角色没有可见部件"));
        };
        let center = p.origin + (p.u + p.v) * 0.5;
        let trigger = show.trigger.filter(|_| show.hit(center).is_some());
        let Some(t) = trigger else {
            return Err(std::io::Error::other("躯干中心没有命中角色"));
        };
        show.advance(0, &[Control::Trigger(t)]);
        go(show, SHOTS[0]);
        app.insert_resource(Capture {
            index: 0,
            frames: 0,
        });
        trellia::scene::add_ui_hook(app, save);
        Ok(())
    }

    /// 以 120 单位的帧推进到目标时刻，提示照常交付。
    fn go(show: &mut Show, (target, _, diag): (u64, &str, bool)) {
        while show.performer.status().time < target {
            let dt = (target - show.performer.status().time).min(120);
            show.advance(dt, &[]);
            if show.error.is_some() {
                // 推进失败不提交，停在最后正常画面截图，避免原地重试不止。
                break;
            }
        }
        show.diag = diag;
    }

    fn save(w: &mut World, ctx: &egui::Context) {
        if ctx.current_pass_index() != 0 {
            return;
        }
        let c = w.resources.expect_mut::<Capture>();
        c.frames += 1;
        if c.frames == 12 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else {
            if c.frames > 240 {
                eprintln!("截图超时");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        };
        c.frames = 0;
        let (_, name, _) = SHOTS[c.index];
        c.index += 1;
        let index = c.index;
        // 只写入启动时独占新建的句柄，不按路径重新打开。
        let files = w.resources.expect_mut::<Files>();
        let file_name = format!("{name}.ppm");
        let path = files.1.join(&file_name);
        let written = match files.0.take(&file_name) {
            Some(file) => output::write_ppm(
                file,
                image.width(),
                image.height(),
                image.pixels.iter().map(|p| {
                    let [r, g, b, _] = p.to_array();
                    [r, g, b]
                }),
            ),
            None => Err(std::io::Error::other("截图文件已被使用")),
        };
        if let Err(e) = written {
            eprintln!("{}：{e}", path.display());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        eprintln!("{} {:?}", path.display(), image.size);
        let show = w.resources.expect_mut::<Show>();
        let s = show.performer.status();
        show.record(format!(
            "shot {name} t={} idle={} phase={:?} weight={:.3}",
            s.time, s.idle_position, s.phase, s.weight
        ));
        if index < SHOTS.len() {
            go(show, SHOTS[index]);
            return;
        }
        // 完整记录已逐行写入。
        if let Some(Err(e)) = show.journal.as_mut().map(std::io::Write::flush) {
            eprintln!("完整记录：{e}");
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
