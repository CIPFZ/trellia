use super::workbench::Workbench;
use egui::{Context, Event, ImeEvent, Key, Modifiers, RawInput, Rect, Vec2, ViewportId};

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn frame(app: &mut Workbench, ctx: &Context, scale: f32, events: Vec<Event>) -> egui::FullOutput {
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1280., 800.),
        )),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    app.filter_input(ctx, &mut raw);
    let mut output = ctx.run_ui(raw, |ui| app.show(ui));
    output.textures_delta.clear();
    output
}

#[test]
fn idle_settles_at_each_scale_and_layout_stays_in_points() {
    let mut width = None;
    for scale in [1., 1.5, 2.] {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        for _ in 0..8 {
            frame(&mut app, &ctx, scale, vec![]);
        }
        let result = frame(&mut app, &ctx, scale, vec![]);
        assert_eq!(result.pixels_per_point, scale);
        assert_eq!(
            result.viewport_output[&ViewportId::ROOT].repaint_delay,
            std::time::Duration::MAX
        );
        assert!(app.canvas.width() >= 480. && app.canvas.height() >= 320.);
        assert!((app.canvas.width() - *width.get_or_insert(app.canvas.width())).abs() < 1.);
        assert!(!result.shapes.is_empty());
    }
}

#[test]
fn modal_and_ime_own_input_until_dismissed() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    frame(&mut app, &ctx, 1., vec![key(Key::G)]);
    assert!(!app.grid);
    app.prompt();
    frame(&mut app, &ctx, 1., vec![]);
    frame(
        &mut app,
        &ctx,
        1.,
        vec![
            Event::Ime(ImeEvent::Preedit {
                text: "mu".into(),
                active_range_chars: None,
            }),
            key(Key::G),
        ],
    );
    frame(&mut app, &ctx, 1., vec![key(Key::Escape)]);
    assert!(app.dialog && !app.grid);
    frame(
        &mut app,
        &ctx,
        1.,
        vec![Event::Ime(ImeEvent::Commit("目".into()))],
    );
    assert!(app.path.contains('目'));
    frame(&mut app, &ctx, 1., vec![key(Key::Escape)]);
    assert!(!app.dialog);
}

#[test]
fn failed_navigation_preserves_selection_and_view() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    app.open(root.join("Cargo.toml")).unwrap();
    let selected = app.selected.unwrap();
    app.view.pan([6., 1.]);
    assert!(app.open(root.join("missing/file")).is_err());
    assert_eq!(app.view.offset(), [6., 1.]);
    assert_eq!(app.selected, Some(selected));
    assert_eq!(
        app.entries[selected].path,
        root.join("Cargo.toml").canonicalize().unwrap()
    );
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn canvas_button_does_not_start_a_pan() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    for _ in 0..3 {
        frame(&mut app, &ctx, 1., vec![]);
    }
    let pos = app.canvas.center() + egui::vec2(0., 80.);
    frame(
        &mut app,
        &ctx,
        1.,
        vec![Event::PointerMoved(pos), pointer(pos, true)],
    );
    frame(&mut app, &ctx, 1., vec![pointer(pos, false)]);
    assert!(app.dialog);
    assert_eq!(app.view, trellia_animator::View::default());
}

#[test]
fn pan_captures_outside_canvas_and_releases_on_focus_loss() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    for _ in 0..3 {
        frame(&mut app, &ctx, 2., vec![]);
    }
    let start = app.canvas.center();
    let end = egui::pos2(app.canvas.left() - 45., start.y);
    frame(&mut app, &ctx, 2., vec![Event::PointerMoved(start)]);
    frame(&mut app, &ctx, 2., vec![pointer(start, true)]);
    frame(&mut app, &ctx, 2., vec![Event::PointerMoved(end)]);
    assert_eq!(app.view.offset(), <[f32; 2]>::from(end - start));
    let saved = app.view;
    let mut raw = RawInput {
        focused: false,
        events: vec![Event::WindowFocused(false)],
        ..Default::default()
    };
    app.filter_input(&ctx, &mut raw);
    ctx.run_ui(raw, |ui| app.show(ui)).textures_delta.clear();
    frame(&mut app, &ctx, 2., vec![Event::PointerMoved(start)]);
    assert_eq!(app.view, saved);
}

#[test]
fn repeated_layout_pass_cannot_reapply_a_shortcut() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    let raw = RawInput {
        events: vec![key(Key::Equals)],
        ..Default::default()
    };
    let mut passes = 0;
    ctx.run_ui(raw, |ui| {
        passes += 1;
        app.show(ui);
        if passes == 1 {
            ui.ctx().request_discard("测试二次布局");
        }
    })
    .textures_delta
    .clear();
    assert_eq!(passes, 2);
    assert_eq!(app.view.zoom(), 1.25);
}

#[test]
fn narrow_layout_retains_canvas_and_directory() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    app.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_owned())
        .unwrap();
    for width in [1280., 920., 720., 1280.] {
        for _ in 0..3 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 480.),
                )),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| app.show(ui)).textures_delta.clear();
        }
        assert!(
            app.canvas.left() >= 190. && app.canvas.width() >= 480. && app.canvas.height() >= 320.,
            "{width} {:?}",
            app.canvas
        );
    }
}

#[test]
fn search_text_and_shortcut_letters_do_not_change_view() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    app.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_owned())
        .unwrap();
    frame(&mut app, &ctx, 1., vec![]);
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("search")));
    frame(
        &mut app,
        &ctx,
        1.,
        vec![key(Key::G), key(Key::Equals), Event::Text("g=".into())],
    );
    assert!(app.grid);
    assert_eq!(app.view.zoom(), 1.);
}

#[test]
fn native_file_drop_reads_metadata_only() {
    #[derive(Debug)]
    struct Dropped(std::path::PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            panic!("浏览时不读取内容")
        }
    }
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let raw = RawInput {
        dropped_files: vec![std::sync::Arc::new(Dropped(path.clone()))],
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| app.show(ui)).textures_delta.clear();
    assert_eq!(
        app.entries[app.selected.unwrap()].path,
        path.canonicalize().unwrap()
    );
}

#[test]
fn trackpad_sequence_stays_with_its_starting_panel() {
    use egui::TouchPhase::{End, Move, Start};
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    for _ in 0..3 {
        frame(&mut app, &ctx, 1., vec![]);
    }
    let inside = app.canvas.center();
    let outside = egui::pos2(90., inside.y);
    let wheel = |phase| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(2., 3.),
        phase,
        modifiers: Modifiers::NONE,
    };
    for (from, to) in [(inside, outside), (outside, inside)] {
        frame(
            &mut app,
            &ctx,
            1.,
            vec![Event::PointerMoved(from), wheel(Start)],
        );
        frame(
            &mut app,
            &ctx,
            1.,
            vec![Event::PointerMoved(to), wheel(Move)],
        );
        frame(&mut app, &ctx, 1., vec![wheel(End)]);
        assert_eq!(app.view.offset(), [6., 9.]);
    }
}

#[test]
fn explicit_font_supports_collection_index_and_rejects_missing_file() {
    let (file, index) = super::font_face(std::path::PathBuf::from("中文.ttc#2"));
    assert_eq!(file, std::path::Path::new("中文.ttc"));
    assert_eq!(index, 2);
    let (file, index) = super::font_face(std::path::PathBuf::from("my#font.ttf"));
    assert_eq!(file, std::path::Path::new("my#font.ttf"));
    assert_eq!(index, 0);
    assert!(super::fonts(Some(std::path::PathBuf::from("not-a-font.ttf"))).is_err());
}

#[test]
fn double_click_resets_dragged_divider() {
    let ctx = Context::default();
    let mut app = Workbench::new(&ctx);
    for _ in 0..3 {
        frame(&mut app, &ctx, 1., vec![]);
    }
    let edge = app.canvas.left_center();
    let to = edge + egui::vec2(48., 0.);
    frame(
        &mut app,
        &ctx,
        1.,
        vec![Event::PointerMoved(edge), pointer(edge, true)],
    );
    frame(&mut app, &ctx, 1., vec![Event::PointerMoved(to)]);
    frame(&mut app, &ctx, 1., vec![pointer(to, false)]);
    frame(&mut app, &ctx, 1., vec![]);
    let moved = app.canvas.left_center();
    assert!(
        (moved.x - to.x).abs() < 3.,
        "{edge:?} {moved:?} {:?}",
        app.view
    );
    for _ in 0..2 {
        frame(
            &mut app,
            &ctx,
            1.,
            vec![Event::PointerMoved(moved), pointer(moved, true)],
        );
        frame(&mut app, &ctx, 1., vec![pointer(moved, false)]);
    }
    frame(&mut app, &ctx, 1., vec![]);
    assert_eq!(app.canvas.left_center(), edge);
}

#[test]
fn fox_canvas_has_all_six_textures_at_each_density() {
    for density in [1., 1.5, 2.] {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        app.navigate(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"),
        );
        app.finish_loading(&ctx);
        for _ in 0..3 {
            frame(&mut app, &ctx, density, vec![]);
        }
        let doc = app.document.as_ref().unwrap();
        assert_eq!(doc.canvas.resident(), (6, 843776));
        assert_eq!(doc.pose().parts().last().unwrap().attachment, 4);
        assert!(doc.fault.is_none());
    }
}

// Release 专项由 scripts/h1/measure.py 提供已校验的目录和新建的空输出目录。
// 普通回归仍执行密集键聚合的独立单测。
#[test]
fn timeline_workload() {
    let Some(out) = std::env::var_os("TRELLIA_TIMING") else {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        app.navigate(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"),
        );
        app.finish_loading(&ctx);
        for _ in 0..3 {
            frame(&mut app, &ctx, 1., vec![]);
        }
        let doc = app.document.as_ref().unwrap();
        assert!(doc.ruler.width() > 800. && doc.ruler.top() > app.canvas.bottom());
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/h1")
        .canonicalize()
        .unwrap();
    let out = std::path::PathBuf::from(out).canonicalize().unwrap();
    assert!(out.starts_with(dir));
    let path = std::path::PathBuf::from(std::env::var_os("TRELLIA_TIMING_INPUT").unwrap());
    for scale in [1., 1.5, 2.] {
        let ctx = Context::default();
        let mut app = Workbench::new(&ctx);
        app.navigate(path.clone());
        app.finish_loading(&ctx);
        frame(&mut app, &ctx, scale, vec![]);
        assert_eq!(
            app.document.as_ref().unwrap().preview.index().clips[0]
                .tracks
                .len(),
            100
        );
        let mut now = 0_u64;
        for mode in ["drag", "random", "play"] {
            for run in 1..=3 {
                let mut samples = Vec::with_capacity(1800);
                let mut seed = 42_u32;
                let mut changes = 0;
                let mut prev = 0;
                for k in 0..1920 {
                    let start = std::time::Instant::now();
                    let doc = app.document.as_mut().unwrap();
                    let mut events = vec![];
                    if mode == "play" {
                        doc.preview.play();
                    } else if mode == "random" {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        doc.preview.sample(0, seed % 7201, false).unwrap();
                    } else {
                        let dx = (k % 120_i32 - 60).unsigned_abs() as f32;
                        let p = doc.ruler.left_center() + egui::vec2(16. + dx * 12., 0.);
                        events.push(Event::PointerMoved(p));
                        if k == 0 || k == 1919 {
                            events.push(pointer(p, k == 0));
                        }
                    }
                    let mut input = RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(1280., 800.),
                        )),
                        events,
                        time: Some(now as f64 / 60.),
                        ..Default::default()
                    };
                    now += 1;
                    input
                        .viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    app.filter_input(&ctx, &mut input);
                    let mut output = ctx.run_ui(input, |ui| app.show(ui));
                    std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                    output.textures_delta.clear();
                    if k >= 120 {
                        samples.push(start.elapsed().as_nanos());
                        let position = app.document.as_ref().unwrap().preview.position();
                        if position != prev {
                            changes += 1;
                        }
                        prev = position;
                    }
                }
                assert!(changes > 1200, "{mode} {scale} {run}: {changes}");
                use std::io::Write;
                let mut f = std::io::BufWriter::new(
                    std::fs::File::create_new(out.join(format!("{scale}-{mode}-{run}.csv")))
                        .unwrap(),
                );
                for t in samples {
                    writeln!(f, "{t}").unwrap();
                }
            }
        }
    }
}

#[test]
fn trial_three_layouts_and_cancelled_gestures() {
    let ctx = Context::default();
    ctx.options_mut(|o| o.max_passes = 3.try_into().unwrap());
    let mut app = Workbench::new(&ctx);
    app.navigate(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"));
    app.finish_loading(&ctx);
    for _ in 0..3 {
        frame(&mut app, &ctx, 1., vec![]);
    }
    app.document.as_mut().unwrap().preview.begin().unwrap();
    for _ in 0..3 {
        frame(&mut app, &ctx, 1., vec![]);
    }
    let pos = app.canvas.center();
    let away = app.canvas.left_center() - egui::vec2(40., 0.);
    frame(
        &mut app,
        &ctx,
        1.,
        vec![
            Event::PointerMoved(pos),
            pointer(pos, true),
            Event::PointerMoved(away),
            Event::PointerMoved(pos),
            pointer(pos, false),
        ],
    );
    frame(&mut app, &ctx, 1., vec![]);
    assert!(app.document.as_ref().unwrap().preview.receipts().is_empty());
    let raw = RawInput {
        events: vec![
            Event::PointerMoved(pos),
            pointer(pos, true),
            pointer(pos, false),
        ],
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1280., 800.),
        )),
        ..Default::default()
    };
    let mut passes = 0;
    ctx.run_ui(raw, |ui| {
        passes += 1;
        app.show(ui);
        if passes < 3 {
            ui.ctx().request_discard("重排");
        }
    })
    .textures_delta
    .clear();
    assert_eq!(passes, 3);
    frame(&mut app, &ctx, 1., vec![]);
    let doc = app.document.as_mut().unwrap();
    assert_eq!(doc.preview.receipts().len(), 1);
    doc.preview.pause();
    let at = doc.preview.end();
    frame(
        &mut app,
        &ctx,
        1.,
        vec![
            Event::Ime(ImeEvent::Preedit {
                text: "shou".into(),
                active_range_chars: None,
            }),
            key(Key::Space),
            key(Key::ArrowRight),
        ],
    );
    let doc = app.document.as_ref().unwrap();
    assert_eq!(doc.preview.end(), at);
    assert!(!doc.preview.playing() && !doc.preview.reviewing());
}

mod host;
