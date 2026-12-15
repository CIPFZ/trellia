//! `--capture 目录`：在原生窗口中按固定脚本注入按键、改变窗口尺寸并截图，用于验收（ADR-031）。
//!
//! 只经 egui 原始输入驱动。截图由 Glow 读回帧缓冲，存为未压缩的 PNG。关闭前核对截图数量、
//! 故事路径、结局与游戏按键计数，不符时以退出码 2 结束。

use std::path::{Path, PathBuf};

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

/// 截图脚本状态（World 资源）。
pub struct Capture {
    dir: PathBuf,
    step: usize,
    wait_until: f64,
    pending: Option<&'static str>,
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

/// UI 回调：每个外帧首遍推进一步脚本。
pub fn hook(world: &mut World, ctx: &egui::Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    let Some(mut cap) = world.resources.remove::<Capture>() else {
        return;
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
            Err(e) => {
                eprintln!("capture: 写入失败 {}: {e}", path.display());
                std::process::exit(1);
            }
        }
        cap.pending = None;
        cap.saved += 1;
    }
    let now = ctx.input(|i| i.time);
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
