//! 一个运行任务和一个最新意图。解码结果只在首遍布局前提交。
use super::*;
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread::JoinHandle,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Ticket {
    window: u64,
    version: u64,
    request: u64,
}
type Loaded = Result<
    (
        character_player::Package,
        character_player::format::Manifest,
    ),
    String,
>;
struct Worker {
    ticket: Ticket,
    path: PathBuf,
    recv: Receiver<Loaded>,
    thread: Option<JoinHandle<()>>,
}
#[derive(Default)]
pub(super) struct Loader {
    latest: Ticket,
    queued: Option<PathBuf>,
    worker: Option<Worker>,
}
impl Loader {
    pub(super) fn enqueue(&mut self, path: PathBuf) {
        self.latest.request += 1;
        self.queued = Some(path);
    }
    fn close(&mut self) {
        self.latest.window += 1;
        self.queued = None;
    }
    fn launch(&mut self, ctx: &Context) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let Some(path) = self.queued.take() else {
            return Ok(());
        };
        let ctx = ctx.clone();
        let entry = path.clone();
        let (tx, recv) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("animator-read".into())
            .spawn(move || {
                let result = character_player::inspect(&entry, &Default::default())
                    .map_err(|e| e.to_string());
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        self.worker = Some(Worker {
            ticket: self.latest,
            path,
            recv,
            thread: Some(thread),
        });
        Ok(())
    }
    fn join(&mut self) {
        if let Some(handle) = self.worker.as_mut().and_then(|w| w.thread.take()) {
            let _ = handle.join();
        }
    }
    fn ready(&mut self) -> Option<(Ticket, PathBuf, Loaded)> {
        let result = match self.worker.as_ref()?.recv.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("读取任务异常结束".into()),
        };
        self.join();
        let w = self.worker.take()?;
        (w.ticket == self.latest).then_some((w.ticket, w.path, result))
    }
}
impl Drop for Loader {
    fn drop(&mut self) {
        self.close();
        self.join();
    }
}

impl Workbench {
    pub(super) fn close_document(&mut self) {
        self.loader.close();
        self.retired = self.document.take();
        self.view = View::default();
        self.wheel_on_canvas = None;
    }
    fn candidate(&mut self, ui: &Ui, ticket: Ticket, result: Loaded) -> Result<(), String> {
        if self.loader.latest != ticket {
            return Ok(());
        }
        let (pkg, index) = result?;
        let mut doc = Document::new(pkg, index)?;
        doc.prepare(ui, &self.device)?;
        if self.loader.latest != ticket {
            return Ok(());
        }
        self.loader.latest.version += 1;
        self.retired = self.document.replace(doc);
        self.view = View::default();
        self.wheel_on_canvas = None;
        self.dialog = false;
        self.error = None;
        self.left = true;
        self.right = true;
        if self.retired.is_some() {
            ui.ctx().request_repaint();
        }
        Ok(())
    }
    pub(super) fn resources(&mut self, ui: &Ui) {
        if ui.ctx().current_pass_index() != 0 {
            return;
        }
        // 上一外帧的输出已交给宿主。此遍交付 free，不与下一次解码重叠。
        if self.retired.take().is_some() {
            if self.loader.queued.is_some() {
                ui.ctx().request_repaint();
            }
            return;
        }
        if let Some((ticket, path, result)) = self.loader.ready()
            && let Err(e) = self.candidate(ui, ticket, result)
        {
            self.error = Some(format!("打开失败 · {e}。检查素材后重试"));
            self.path = path.to_string_lossy().into_owned();
            self.dialog = true;
            self.focus_path = true;
        }
        if self.retired.is_none()
            && let Err(e) = self.loader.launch(ui.ctx())
        {
            self.error = Some(e);
            self.dialog = true;
        }
    }
    #[cfg(test)]
    pub(crate) fn finish_loading(&mut self, ctx: &Context) {
        self.loader.launch(ctx).unwrap();
        self.loader.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, TextureId};
    fn fox() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox")
    }
    fn pass(app: &mut Workbench, ctx: &Context) -> egui::FullOutput {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 800.),
            )),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| app.show(ui))
    }
    fn load(app: &mut Workbench, ctx: &Context) -> egui::FullOutput {
        app.loader.enqueue(fox());
        app.loader.launch(ctx).unwrap();
        app.loader.join();
        pass(app, ctx)
    }
    #[test]
    fn twenty_reopens_release_after_last_output() {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        for _ in 0..20 {
            let mut out = load(&mut app, &ctx);
            let ids: Vec<TextureId> = out
                .textures_delta
                .set
                .iter()
                .filter(|(_, d)| d[0].image.size()[0] > 2 && d[0].image.size()[0] <= 400)
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(ids.len(), 6);
            let doc = app.document.as_ref().unwrap();
            assert_eq!(doc.canvas.resident(), (6, 843776));
            assert!(app.loader.worker.is_none());
            out.textures_delta.clear();
            app.close_document();
            let mut empty = pass(&mut app, &ctx);
            assert!(ids.iter().all(|i| empty.textures_delta.free.contains(i)));
            empty.textures_delta.clear();
            assert!(app.document.is_none() && app.retired.is_none());
        }
    }
    #[test]
    fn stale_prepared_or_closed_result_cannot_replace_live() {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        load(&mut app, &ctx).textures_delta.clear();
        app.document
            .as_mut()
            .unwrap()
            .preview
            .sample(1, 1800, false)
            .unwrap();
        let before = app.document.as_ref().unwrap().pose().clone();
        app.loader.enqueue(fox());
        app.loader.launch(&ctx).unwrap();
        app.loader.enqueue(fox().join("images/missing.ron"));
        app.loader.join();
        pass(&mut app, &ctx).textures_delta.clear();
        app.loader.join();
        pass(&mut app, &ctx).textures_delta.clear();
        assert!(app.error.is_some());
        assert_eq!(app.document.as_ref().unwrap().pose(), &before);
        app.loader.enqueue(fox());
        app.loader.launch(&ctx).unwrap();
        app.close_document();
        app.loader.join();
        pass(&mut app, &ctx).textures_delta.clear();
        assert!(app.document.is_none());
    }
    fn inject(
        app: &mut Workbench,
        ctx: &Context,
        result: Loaded,
    ) -> (Result<(), String>, egui::FullOutput) {
        let mut result = Some(result);
        let mut status = Ok(());
        let out = ctx.run_ui(RawInput::default(), |ui| {
            if let Some(group) = result.take() {
                status = app.candidate(ui, app.loader.latest, group);
            }
        });
        (status, out)
    }
    #[test]
    fn independent_groups_hidden_colour_and_bad_candidate() {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        let mut previous = None;
        for (turn, width) in [(0, 68_u32), (1, 68), (2, 68)] {
            let (mut p, index) = character_player::inspect(&fox(), &Default::default()).unwrap();
            let img = &mut p.pictures[2].image;
            let offset = 4 * (38 * width as usize + 34);
            if turn == 1 {
                img.rgba[offset..offset + 4].copy_from_slice(&[22, 155, 220, 255]);
            }
            let expected = img.rgba[offset..offset + 4].to_vec();
            let (status, mut out) = inject(&mut app, &ctx, Ok((p, index)));
            status.unwrap();
            let (&id, d) = out
                .textures_delta
                .set
                .iter()
                .find(|(_, d)| d[0].image.size() == [width as usize, 68])
                .unwrap();
            let egui::ImageData::Color(image) = &d[0].image;
            assert_eq!(image.pixels[offset / 4].to_array().as_slice(), expected);
            assert_ne!(previous, Some(id));
            assert_eq!(app.retired.is_some(), turn > 0);
            out.textures_delta.clear();
            let mut next = pass(&mut app, &ctx);
            if let Some(old) = previous {
                assert!(next.textures_delta.free.contains(&old));
            }
            next.textures_delta.clear();
            previous = Some(id);
            let live = app.document.as_mut().unwrap();
            live.preview.sample(1, 1800, false).unwrap();
            let before = live.pose().clone();
            let (mut bad, i) = character_player::inspect(&fox(), &Default::default()).unwrap();
            bad.pictures[2].image.rgba.clear();
            let (status, mut out) = inject(&mut app, &ctx, Ok((bad, i)));
            assert!(status.is_err());
            assert!(out.textures_delta.set.is_empty());
            out.textures_delta.clear();
            assert_eq!(app.document.as_ref().unwrap().pose(), &before);
            let hand = before.parts().last().unwrap();
            assert_eq!(
                before.hit(hand.origin + (hand.u + hand.v) * 0.5).unwrap().0,
                3
            );
        }
    }
    #[test]
    fn moved_folder_rebuilds_geometry() {
        let tmp = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/h1")
            .join(format!("测试 角色-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("images")).unwrap();
        for file in std::fs::read_dir(fox().join("images")).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), tmp.join("images").join(file.file_name())).unwrap();
        }
        let input = std::fs::read_to_string(fox().join("character.ron")).unwrap();
        std::fs::write(
            tmp.join("character.ron"),
            input
                .replace("(68, 68)", "(52, 56)")
                .replace("(34, 56)", "(26, 44)"),
        )
        .unwrap();
        std::fs::copy(tmp.join("images/fist.png"), tmp.join("images/open.png")).unwrap();
        let (pkg, i) = character_player::inspect(&tmp, &Default::default()).unwrap();
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        let (result, mut output) = inject(&mut app, &ctx, Ok((pkg, i)));
        result.unwrap();
        output.textures_delta.clear();
        let doc = app.document.as_mut().unwrap();
        doc.preview.sample(1, 1800, false).unwrap();
        let part = doc.pose().parts().last().unwrap();
        assert!((part.u.length() - 26.).abs() < 0.001 && (part.v.length() - 28.).abs() < 0.001);
        let wrist = doc.pose().joint(3).unwrap().translation;
        assert!((part.origin + part.u * 0.5 + part.v * (44. / 56.) - wrist).length() < 0.001);
        std::fs::write(tmp.join("images/open.png"), b"invalid").unwrap();
        assert!(character_player::inspect(&tmp, &Default::default()).is_err());
        std::fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn same_revision_and_aba_reject_late_success_and_failure() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        load(&mut app, &ctx).textures_delta.clear();
        app.document
            .as_mut()
            .unwrap()
            .preview
            .sample(1, 1800, false)
            .unwrap();
        pass(&mut app, &ctx).textures_delta.clear();
        let doc = app.document.as_ref().unwrap();
        let hand = doc.pose().parts().last().unwrap();
        let center = hand.origin + 0.5 * (hand.u + hand.v);
        let pos = app.canvas.center()
            + egui::Vec2::from(app.view.offset())
            + egui::vec2(center.x, center.y) * app.view.zoom();
        let raw = RawInput {
            events: [true, false]
                .map(|pressed| Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                })
                .to_vec(),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| app.show(ui)).textures_delta.clear();
        let before = app.document.as_ref().unwrap().pose().clone();
        assert_eq!(app.document.as_ref().unwrap().selected_slot(), Some(3));
        app.error = Some("当前提示".into());
        for aba in [false, true] {
            for fail in [false, true] {
                app.loader.enqueue(fox());
                let old = app.loader.latest;
                if aba {
                    app.loader.enqueue(fox().join("B"));
                }
                app.loader.enqueue(fox());
                let current = app.loader.latest;
                assert_eq!((current.window, current.version), (old.window, old.version));
                assert_ne!(current.request, old.request);
                let result = if fail {
                    Err("过期错误".into())
                } else {
                    let (mut pkg, index) =
                        character_player::inspect(&fox(), &Default::default()).unwrap();
                    pkg.pictures[2].image.rgba.fill(0);
                    Ok((pkg, index))
                };
                // 同一修订以相同路径重开。让 A₁ 恰好在 A₂ 排队后到达。
                let (tx, recv) = mpsc::sync_channel(1);
                app.loader.worker = Some(Worker {
                    ticket: old,
                    path: fox(),
                    recv,
                    thread: None,
                });
                tx.send(result).unwrap();
                let mut out = pass(&mut app, &ctx);
                assert_eq!(
                    app.loader.worker.as_ref().unwrap().ticket.request,
                    current.request
                );
                assert_eq!(app.loader.latest.version, current.version);
                assert!(app.retired.is_none() && !app.dialog);
                assert_eq!(app.error.as_deref(), Some("当前提示"));
                let doc = app.document.as_ref().unwrap();
                assert_eq!(doc.selected_slot(), Some(3));
                assert_eq!(doc.pose(), &before);
                assert_eq!(doc.preview.position(), 1800);
                assert!(doc.fault.is_none());
                assert_eq!(doc.canvas.resident(), (6, 843776));
                assert!(out.textures_delta.free.is_empty());
                assert!(
                    out.textures_delta
                        .set
                        .keys()
                        .all(|id| *id == TextureId::default())
                );
                out.textures_delta.clear();
                app.loader.join();
                let (ticket, path, group) = app.loader.ready().unwrap();
                assert_eq!(ticket.request, current.request);
                assert_eq!(path, fox());
                assert!(group.is_ok());
            }
        }
    }
}
