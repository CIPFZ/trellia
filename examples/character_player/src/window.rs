//! 窗口播放（G3.6）：整只角色共用根深度，点击按最近画面拾取，UI 优先（ADR-012、ADR-036）。
use std::collections::{BTreeMap, VecDeque};
use std::io::Write as _;
use std::path::PathBuf;

use trellia::{egui, prelude::*};
use trellia_animation::{Affine2, Control, Event, Op, Performer, Phase};

use crate::{INSTANCE, Package};

/// 逻辑画面尺寸。
pub const SIZE: Vec2 = Vec2::new(960., 640.);
const ROOT: Vec2 = Vec2::new(480., 540.);
const SCALE: f32 = 2.;
/// 整只角色共用的排序深度，插槽顺序由提交顺序保持。
const DEPTH: f32 = 540.;
/// 提示在画面上停留的演出时间。
const FLASH: u64 = 3600;

/// 窗口选项。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// 追加的回退字体，用于显示中文名称。缺省只显示 ASCII 文字。
    pub font: Option<PathBuf>,
    /// 截图验收：按固定脚本推进、截图并写日志后自动关闭。
    pub capture: Option<PathBuf>,
}
impl Options {
    /// 解析 `--font`、`--capture`。
    ///
    /// # Errors
    /// 未知参数或缺少值。
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self::default();
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it
                .next()
                .map(PathBuf::from)
                .ok_or(format!("{flag} 缺少参数"))?;
            match flag.as_str() {
                "--font" => o.font = Some(value),
                "--capture" => o.capture = Some(value),
                _ => return Err(format!("未知参数 {flag}")),
            }
        }
        Ok(o)
    }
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
    pending: Vec<Control>,
    log: Vec<String>,
    recent: VecDeque<String>,
    flash: Option<(u64, String)>,
    diag: bool,
}
impl Show {
    /// 当前演出状态。
    #[must_use]
    pub fn performer(&self) -> &Performer {
        &self.performer
    }
    /// 已交付的提示与操作回执。
    #[must_use]
    pub fn log(&self) -> &[String] {
        &self.log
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
    /// 按最近一次推进后的姿态拾取，返回命中的插槽。
    pub fn hit(&mut self, p: Vec2) -> Option<u32> {
        let pose = self.performer.evaluate(Self::placement()).ok()?;
        pose.hit(p).map(|(i, _)| pose.parts()[i].slot)
    }

    fn name(&self, id: u32) -> String {
        match self.cues.get(&id) {
            Some(n) if self.cjk && !n.is_empty() => n.clone(),
            _ => format!("cue {id}"),
        }
    }

    /// 宿主每个外帧提交一次增量和本帧控制。失败时整帧不提交并记录原因。
    fn advance(&mut self, dt: u64, controls: &[Control]) {
        let at = self.performer.status().time;
        let mut ops = Vec::with_capacity(controls.len());
        for &control in controls {
            self.seq += 1;
            ops.push(Op {
                instance: INSTANCE,
                seq: self.seq,
                at,
                expect: None,
                control,
            });
        }
        let mut lines = Vec::new();
        let mut flash = None;
        match self.performer.advance(dt, &ops) {
            Ok(out) => {
                for a in out.acks {
                    lines.push(format!("op {} {:?}", a.seq, a.verdict));
                }
                for c in out.cues {
                    let text = match c.event {
                        Event::Marker(id) => {
                            flash = Some((c.time + FLASH, id));
                            format!("t={} marker {id}", c.time)
                        }
                        Event::Complete => format!("t={} clip {} complete", c.time, c.clip),
                    };
                    lines.push(text);
                }
            }
            Err(e) => lines.push(format!("advance failed: {e}")),
        }
        if let Some((until, id)) = flash {
            self.flash = Some((until, self.name(id)));
        }
        for line in lines {
            if self.recent.len() == 6 {
                self.recent.pop_front();
            }
            self.recent.push_back(line.clone());
            self.log.push(line);
        }
    }
}

/// 把已打开的目录装配成窗口 App。测试可用无窗口运行器驱动同一个 App。
///
/// # Errors
/// 角色没有交互预设。
pub fn app(pkg: Package, options: &Options) -> Result<App, String> {
    let performer = Performer::new(pkg.character.clone(), INSTANCE).map_err(|e| e.to_string())?;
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
        log: Vec::new(),
        recent: VecDeque::new(),
        flash: None,
        diag: false,
    };
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(SIZE))
        .insert_resource(images)
        .insert_resource(show)
        .add_system(Stage::Update, update)
        .add_system(Stage::Render, draw);
    trellia::scene::add_ui_hook(&mut app, panel);
    if let Some(dir) = &options.capture {
        capture::enable(&mut app, dir.clone()).map_err(|e| format!("{}：{e}", dir.display()))?;
    }
    Ok(app)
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
    let app = app(pkg, &options)?;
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
    .map_err(|e| e.to_string())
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
    match show.performer.evaluate(Show::placement()) {
        Ok(pose) => {
            for p in pose.parts() {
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
        }
        Err(e) => list.text(
            Layer::OVERLAY,
            Vec2::new(32., 80.),
            format!("{e}"),
            16.,
            accent,
        ),
    }
    if let Some((until, text)) = &show.flash
        && status.time < *until
    {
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
            text.clone(),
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
            for line in &show.recent {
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
    const SHOTS: [(u64, &str, bool); 5] = [
        (1680, "1-blink", false),
        (1800, "2-bell", false),
        (6480, "3-blink", false),
        (7560, "4-return", false),
        (7560, "5-panel", true),
    ];

    pub(super) struct Capture {
        dir: PathBuf,
        index: usize,
        frames: u32,
    }

    pub(super) fn enable(app: &mut App, dir: PathBuf) -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let show = app.world_mut().resources.expect_mut::<Show>();
        // 经同一命中路径点击躯干中心，而不是直接构造触发。
        let center = {
            let pose = show
                .performer
                .evaluate(Show::placement())
                .map_err(std::io::Error::other)?;
            let p = pose.parts()[0];
            p.origin + (p.u + p.v) * 0.5
        };
        let trigger = show.trigger.filter(|_| show.hit(center).is_some());
        let Some(t) = trigger else {
            return Err(std::io::Error::other("躯干中心没有命中角色"));
        };
        show.advance(0, &[Control::Trigger(t)]);
        go(show, SHOTS[0]);
        app.insert_resource(Capture {
            dir,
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
        let path = c.dir.join(format!("{name}.ppm"));
        let dir = c.dir.clone();
        c.index += 1;
        let index = c.index;
        let write = || -> std::io::Result<()> {
            let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
            writeln!(file, "P6\n{} {}\n255", image.width(), image.height())?;
            for pixel in &image.pixels {
                file.write_all(&pixel.to_array()[..3])?;
            }
            file.flush()
        };
        if let Err(e) = write() {
            eprintln!("{}：{e}", path.display());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        eprintln!("{} {:?}", path.display(), image.size);
        let show = w.resources.expect_mut::<Show>();
        let s = show.performer.status();
        show.log.push(format!(
            "shot {name} t={} idle={} phase={:?} weight={:.3}",
            s.time, s.idle_position, s.phase, s.weight
        ));
        if index < SHOTS.len() {
            go(show, SHOTS[index]);
            return;
        }
        let log = show.log.join("\n") + "\n";
        if let Err(e) = std::fs::write(dir.join("log.txt"), log) {
            eprintln!("log.txt：{e}");
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
