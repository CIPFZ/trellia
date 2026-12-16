// 仅由 native.py 在临时副本中编译。所用工作台和原始输入路径与正式入口相同。
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Probe {
    app: Workbench,
    mode: String,
    dir: PathBuf,
    ready: Option<Instant>,
    callbacks: u64,
    done: Arc<AtomicBool>,
    log: Option<std::fs::File>,
    sent: bool,
    stage: usize,
    frame: u32,
}
impl eframe::App for Probe {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // 最小化后可能只进入 logic。收尾不依赖再绘制一次窗口。
        if self.done.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.app.filter_input(ctx, raw);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.done.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.current_pass_index() != 0 {
            self.app.show(ui);
            return;
        }
        self.callbacks += 1;
        let capture = self.mode == "capture";
        if !self.sent
            && let Some(d) = &mut self.app.document
        {
            if self.mode == "paused" || self.mode == "hidden" {
                d.preview.sample(1, 1800, false).unwrap();
            } else if capture {
                match self.stage {
                    0 => d.preview.sample(0, 0, false).unwrap(),
                    1 => d.preview.sample(1, 1800, false).unwrap(),
                    2 => {
                        use trellia_animation::{Control, Op};
                        d.preview.begin().unwrap();
                        d.preview
                            .advance(
                                7920,
                                &[Op {
                                    instance: 1,
                                    seq: 1,
                                    expect: None,
                                    at: 0,
                                    control: Control::Trigger(100),
                                }],
                            )
                            .unwrap();
                        d.preview.request(1800).unwrap();
                        assert!(d.preview.pump().unwrap());
                    }
                    _ => d.preview.return_live(),
                }
            }
            self.sent = true;
        }
        self.app.show(ui);
        if self.mode != "empty" && !self.sent {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        if capture {
            self.frame += 1;
            if self.frame == 10 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            if let Some(image) = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            }) {
                let path = self.dir.join(format!(
                    "{}-{}.ppm",
                    self.stage,
                    ["idle", "wave", "review", "return"][self.stage]
                ));
                let file = std::fs::File::create_new(path).unwrap();
                character_player::output::write_ppm(
                    file,
                    image.width(),
                    image.height(),
                    image.pixels.iter().map(|c| {
                        let [r, g, b, _] = c.to_array();
                        [r, g, b]
                    }),
                )
                .unwrap();
                let doc = self.app.document.as_ref().unwrap();
                let center = self.app.canvas.center() + egui::Vec2::from(self.app.view.offset());
                let point = |v: trellia_animation::Vec2| {
                    (center + egui::vec2(v.x, v.y) * self.app.view.zoom()) * ctx.pixels_per_point()
                };
                let hand = doc.pose().parts().last().unwrap();
                let wrist = point(doc.pose().joint(3).unwrap().translation);
                let pad = point(hand.origin + 0.5 * hand.u + (38. / 68.) * hand.v);
                println!(
                    "shot {} {} {} {} {} {} {} {}",
                    self.stage,
                    self.callbacks,
                    wrist.x,
                    wrist.y,
                    pad.x,
                    pad.y,
                    doc.preview.history().len(),
                    doc.canvas.resident().1
                );
                self.stage += 1;
                self.frame = 0;
                self.sent = false;
                if self.stage == 4 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
            assert!(self.frame < 300, "未收到截图");
            ctx.request_repaint();
            return;
        }
        if self.ready.is_none() {
            self.frame += 1;
            if self.frame < 10 {
                ctx.request_repaint();
                return;
            }
            if self.mode == "hidden" {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            self.ready = Some(Instant::now());
            self.callbacks = 0;
            let end = ctx.clone();
            let done = Arc::clone(&self.done);
            std::thread::spawn(move || {
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                done.store(true, Ordering::Release);
                end.send_viewport_cmd(egui::ViewportCommand::Close);
                end.request_repaint();
            });
            println!("ready");
            std::io::stdout().flush().unwrap();
        }
        if let (Some(start), Some(log)) = (self.ready, self.log.as_mut()) {
            let (focus, visible, events) = ctx.input(|i| {
                (
                    i.focused,
                    i.viewport().occluded != Some(true) && i.viewport().minimized != Some(true),
                    i.raw.events.len(),
                )
            });
            writeln!(
                log,
                "{} {focus} {visible} {events} {}",
                start.elapsed().as_nanos(),
                ctx.has_requested_repaint()
            )
            .unwrap();
        }
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().unwrap().into_string().unwrap();
    let dir = PathBuf::from(args.next().unwrap());
    let path = PathBuf::from(args.next().unwrap());
    let log = if mode == "capture" {
        None
    } else {
        Some(std::fs::File::create_new(
            dir.join(format!("{mode}.frames")),
        )?)
    };
    let defs = fonts(None)?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        viewport: egui::ViewportBuilder::default().with_inner_size([1280., 800.]),
        ..Default::default()
    };
    eframe::run_native(
        "Trellia Animator • H1",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(defs);
            let mut app = Workbench::new(&cc.egui_ctx);
            if mode != "empty" {
                app.navigate(path);
            }
            Ok(Box::new(Probe {
                app,
                mode,
                dir,
                ready: None,
                callbacks: 0,
                done: Arc::new(AtomicBool::new(false)),
                log,
                sent: false,
                stage: 0,
                frame: 0,
            }))
        }),
    )?;
    Ok(())
}
