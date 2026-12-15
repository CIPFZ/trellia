//! `--capture 目录`：在原生窗口中按固定脚本注入按键、改变窗口尺寸并截图，用于验收（ADR-031）。
//!
//! 只经 egui 原始输入驱动。截图由 Glow 读回帧缓冲，存为未压缩的 PNG。关闭前核对截图数量、
//! 故事路径、结局与游戏按键计数，不符时以退出码 2 结束。
//!
//! 不会无限等待：发出截图请求后 [`SHOT_TIMEOUT`] 秒（窗口时钟）内没有收到帧缓冲读回，或整段脚本
//! 在 [`WATCHDOG`] 内没有结束（窗口被遮挡、事件循环停止出帧），都以退出码 3 结束。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use trellia::egui::{self, ColorImage, Event, Key, Modifiers, UserData, ViewportCommand};
use trellia::prelude::World;

/// 脚本动作。
enum Act {
    /// 等待若干秒（窗口时钟）。
    Wait(f64),
    /// 按下并松开一次。
    Tap(Key),
    /// 截图并以该名字保存。
    Shot(&'static str),
    /// 改变窗口内尺寸（逻辑点）。
    Size(f32, f32),
    /// 关闭窗口。
    Close,
}

use Act::{Close, Shot, Size, Tap, Wait};

const SCRIPT: &[Act] = &[
    Wait(0.6),
    Shot("01-reveal"),
    Tap(Key::Enter),
    Wait(0.3),
    Shot("02-page-full"),
    Tap(Key::Enter),
    Wait(0.6),
    Shot("03-choice"),
    Tap(Key::Tab),
    Wait(0.3),
    Shot("04-choice-tab"),
    Tap(Key::Enter),
    Wait(1.0),
    Tap(Key::H),
    Wait(0.4),
    Shot("05-history"),
    Tap(Key::Escape),
    Size(640.0, 720.0),
    Wait(1.0),
    Shot("06-narrow"),
    Size(1600.0, 720.0),
    Wait(1.0),
    Shot("07-letterbox"),
    Size(1280.0, 720.0),
    Wait(0.5),
    Tap(Key::Enter),
    Wait(0.3),
    Tap(Key::Enter),
    Wait(0.6),
    Tap(Key::Enter),
    Wait(0.3),
    Tap(Key::Enter),
    Wait(0.6),
    Tap(Key::Enter),
    Wait(0.6),
    Tap(Key::Enter),
    Wait(0.3),
    Tap(Key::Enter),
    Wait(0.8),
    Shot("08-ending"),
    Close,
];

/// 截图请求最多等待的窗口时间（秒）。
pub const SHOT_TIMEOUT: f64 = 5.0;

/// 整段脚本的墙钟上限。脚本本身约 10 秒，留足窗口创建与首帧的余量。
pub const WATCHDOG: Duration = Duration::from_secs(120);

/// 截图脚本状态（World 资源）。
pub struct Capture {
    dir: PathBuf,
    step: usize,
    wait_until: f64,
    pending: Option<&'static str>,
    shot_deadline: f64,
    saved: usize,
}

impl Capture {
    /// 截图写入 `dir`。
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            step: 0,
            wait_until: 0.0,
            pending: None,
            shot_deadline: 0.0,
            saved: 0,
        }
    }
}

/// 把排队的按键在下一帧开头交给 egui。
#[derive(Default)]
struct Inject {
    queue: Vec<Event>,
}

impl egui::Plugin for Inject {
    fn debug_name(&self) -> &'static str {
        "trellia-dialogue-capture"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        raw.events.append(&mut self.queue);
    }
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// UI 回调：每个外帧首遍推进一步脚本，失败时以退出码 3 结束进程。
pub fn hook(world: &mut World, ctx: &egui::Context) {
    if let Err(e) = advance(world, ctx) {
        eprintln!("capture: {e}");
        std::process::exit(3);
    }
}

/// 墙钟看门狗：返回的发送端被丢弃前，若超过 `limit` 仍未结束，以退出码 3 结束进程。
/// 窗口停止出帧时 UI 回调不再运行，只能由独立线程兜底。
pub fn watchdog(limit: Duration) -> Sender<()> {
    let (alive, rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("capture-watchdog".into())
        .spawn(move || {
            if expired(&rx, limit) {
                eprintln!(
                    "capture: {} 秒内脚本没有结束（窗口可能停止重绘）",
                    limit.as_secs()
                );
                std::process::exit(3);
            }
        })
        .expect("启动截图看门狗线程");
    alive
}

/// 等待发送端丢弃；超过 `limit` 仍未丢弃时返回 true。
fn expired(rx: &Receiver<()>, limit: Duration) -> bool {
    matches!(rx.recv_timeout(limit), Err(RecvTimeoutError::Timeout))
}

fn advance(world: &mut World, ctx: &egui::Context) -> Result<(), String> {
    if ctx.current_pass_index() != 0 {
        return Ok(());
    }
    let Some(mut cap) = world.resources.remove::<Capture>() else {
        return Ok(());
    };
    ctx.request_repaint();
    let shots: Vec<_> = ctx.input(|i| {
        i.raw
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
            .collect()
    });
    if let (Some(name), Some(image)) = (cap.pending, shots.last()) {
        let path = cap.dir.join(format!("{name}.png"));
        match std::fs::write(&path, png(image)) {
            Ok(()) => eprintln!(
                "capture: {} ({}x{})",
                path.display(),
                image.size[0],
                image.size[1]
            ),
            Err(e) => return Err(format!("写入失败 {}: {e}", path.display())),
        }
        cap.pending = None;
        cap.saved += 1;
    }
    let now = ctx.input(|i| i.time);
    if let Some(name) = cap.pending
        && now > cap.shot_deadline
    {
        return Err(format!(
            "{SHOT_TIMEOUT} 秒内没有收到截图 {name}（帧缓冲读回不可用）"
        ));
    }
    while cap.pending.is_none() && now >= cap.wait_until && cap.step < SCRIPT.len() {
        let act = &SCRIPT[cap.step];
        cap.step += 1;
        match act {
            Wait(s) => cap.wait_until = now + s,
            Tap(k) => {
                let inject = ctx.plugin_or_default::<Inject>();
                inject.lock().queue.extend([key(*k, true), key(*k, false)]);
                // 每帧最多一次按键，保证各次按下落在不同外帧。
                cap.wait_until = now + 0.05;
            }
            Shot(name) => {
                cap.pending = Some(name);
                cap.shot_deadline = now + SHOT_TIMEOUT;
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
            }
            Size(w, h) => ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(*w, *h))),
            Close => {
                verify(world, cap.saved);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
    world.resources.insert(cap);
    Ok(())
}

/// 核对脚本结果：全部截图已写出，Tab 选中第二项（S3）走到结局 E2，游戏没有收到按键。
fn verify(world: &World, saved: usize) {
    let shots = SCRIPT.iter().filter(|a| matches!(a, Shot(_))).count();
    let (path, ending) = hello_window::dialogue::progress(world);
    let keys = world
        .resources
        .get::<hello_window::dialogue::Field>()
        .map_or(u32::MAX, |f| f.keys);
    let ok = saved == shots && path.starts_with(&["S1", "S3"]) && ending == Some("E2") && keys == 0;
    eprintln!(
        "capture: {} 截图 {saved}/{shots} 路径 {path:?} 结局 {ending:?} 游戏按键 {keys}",
        if ok { "通过" } else { "失败" }
    );
    if !ok {
        std::process::exit(2);
    }
}

/// 检查截图目录可写。
pub fn prepare(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(".probe"), b"")?;
    std::fs::remove_file(dir.join(".probe"))
}

// 最小 PNG 编码：RGBA8，zlib 存储块（不压缩）。
fn png(image: &ColorImage) -> Vec<u8> {
    let [w, h] = image.size;
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for row in image.pixels.chunks(w.max(1)) {
        raw.push(0);
        for p in row {
            raw.extend_from_slice(&p.to_srgba_unmultiplied());
        }
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(0xFFFF).count();
    for (i, block) in raw.chunks(0xFFFF).enumerate() {
        let len = block.len() as u16;
        z.push(u8::from(i + 1 == blocks));
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", z), (b"IEND", Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use hello_window::dialogue::{DialogueConfig, build_app};
    use trellia::egui::{Pos2, RawInput, Rect};

    /// 记录 `advance` 的失败，代替真实回调中的退出进程。
    struct Failure(String);

    fn recording_hook(world: &mut World, ctx: &egui::Context) {
        if let Err(e) = advance(world, ctx) {
            world.resources.insert(Failure(e));
        }
    }

    #[test]
    fn missing_framebuffer_fails_instead_of_waiting() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/k-dialogue-tests/capture");
        prepare(&dir).expect("截图目录可写");
        let mut app = build_app(DialogueConfig::default());
        app.insert_resource(Capture::new(dir));
        trellia::scene::add_ui_hook(&mut app, recording_hook);
        // 无头后端不响应截图请求，相当于帧缓冲读回缺失。
        let mut run = trellia::run_headless(app);
        let dt = 1.0 / 60.0;
        let mut frames = 0;
        while run.app().world().resources.get::<Failure>().is_none() && frames < 1200 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 720.0))),
                predicted_dt: dt,
                ..RawInput::default()
            };
            run.frame_ui(raw, dt);
            frames += 1;
        }
        let failure = run
            .app()
            .world()
            .resources
            .get::<Failure>()
            .map(|f| f.0.clone())
            .expect("缺少截图时应报错");
        assert!(failure.contains("01-reveal"), "{failure}");
        // 首张截图在 0.6 秒时请求，应在 SHOT_TIMEOUT 之后不久失败。
        let limit = ((0.6 + SHOT_TIMEOUT) / f64::from(dt)).ceil() as u32 + 5;
        assert!(frames <= limit, "{frames} 帧才失败");
    }

    #[test]
    fn watchdog_expires_only_while_the_script_is_alive() {
        // 发送端仍在、从不发送：必然超时。
        let (alive, rx) = mpsc::channel::<()>();
        assert!(expired(&rx, Duration::from_millis(1)));
        // 发送端已丢弃（脚本结束）：立即返回，不计超时。
        drop(alive);
        assert!(!expired(&rx, Duration::from_secs(3600)));
    }
}
