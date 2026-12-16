// Only in the isolated executable. A single blocking read lets the parent close
// the window after durable sampling. Neither the sampler nor this hook polls egui.
pub(crate) fn note(tag: &str) {
    eprintln!("T5 {} {tag}", std::process::id());
}
pub(crate) fn ui(ui: &egui::Ui) {
    use std::sync::{Arc, Once};
    static START: Once = Once::new();
    static READY: Once = Once::new();
    let ctx = ui.ctx();
    let (focused, mini, side, synthetic, other) = ctx.input(|i| {
        let mut synthetic = false;
        let mut other = false;
        for ev in &i.raw.events {
            match ev {
                egui::Event::PointerMoved(p) if *p == egui::pos2(17., 19.) => synthetic = true,
                egui::Event::PointerButton { .. }
                | egui::Event::Key { .. }
                | egui::Event::MouseWheel { .. } => other = true,
                _ => {}
            }
        }
        (
            i.focused,
            i.raw.viewport().minimized,
            i.max_texture_side,
            synthetic,
            other,
        )
    });
    let sz = ctx.content_rect().size();
    note(&format!(
        "ui {} {focused} {mini:?} {side} {} {} {} {other}",
        ctx.current_pass_index(),
        ctx.pixels_per_point(),
        sz.x,
        sz.y
    ));
    if synthetic {
        note("injected_input");
    }
    START.call_once(|| {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = std::io::stdin().read_line(&mut buf);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx.request_repaint();
        });
    });
    ui.painter().add(egui::PaintCallback {
        rect: ctx.content_rect(),
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |_, _| {
            note("submit");
            if focused && mini == Some(false) {
                READY.call_once(|| note("ready"));
            }
        })),
    });
}
