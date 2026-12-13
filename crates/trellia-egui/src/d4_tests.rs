//! D4 窗口回归。真实 eframe 输入钩子与首遍游戏帧，无原生设备。
use super::*;
use eframe::App as _;
use trellia_assets::Handle;
use trellia_core::{Stage, Time, World};
use trellia_gfx::{GfxPlugin, Layer, Rect};

fn window(app: App) -> (egui::Context, EguiApp) {
    let ctx = egui::Context::default();
    ctx.add_plugin(trellia_scene::EguiInput::default());
    (
        ctx,
        EguiApp::with_audio(app, String::new(), RodioBackend::silent()),
    )
}

fn frame(ctx: &egui::Context, backend: &mut EguiApp, side: Option<usize>) -> (usize, usize) {
    let mut raw = egui::RawInput {
        max_texture_side: side,
        ..Default::default()
    };
    backend.raw_input_hook(ctx, &mut raw);
    let mut out = ctx.run_ui(raw, |ui| {
        backend.run_pass(ui, 1.0 / 60.0);
        if ui.ctx().current_pass_index() == 0 {
            ui.ctx().request_discard("D4");
        }
    });
    assert_eq!(out.platform_output.num_completed_passes, 2);
    if backend.window.fatal.get().is_some() {
        assert!(
            out.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Close))
        );
    }
    let requests = out
        .textures_delta
        .set
        .keys()
        .filter(|id| **id != egui::TextureId::default())
        .count();
    out.textures_delta.clear();
    let meshes = out
        .shapes
        .iter()
        .filter(|s| matches!(s.shape, egui::Shape::Mesh(_)))
        .count();
    (requests, meshes)
}

fn game() -> App {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(320., 240.)));
    app
}

#[test]
fn d4_tiny_report_stops_before_layout_and_1024_runs() {
    for side in [0, 1, 1023, 1024] {
        let (ctx, mut b) = window(game());
        frame(&ctx, &mut b, Some(side));
        if side == 1024 {
            assert!(b.window.fatal.get().is_none());
            assert_eq!(b.app.world().resources.expect::<Time>().frame, 1);
        } else {
            frame(&ctx, &mut b, Some(4096));
            let issue = b.window.fatal.get().unwrap();
            assert_eq!(issue.stage, TextureStage::Input);
            assert_eq!(
                issue.reason,
                TextureReason::UnsupportedReport { minimum: 1024 }
            );
            assert_eq!(issue.limits.reported_max_side, Some(side));
            assert_eq!(b.app.world().resources.expect::<Time>().frame, 0);
            assert!(!b.app.world().resources.contains::<TextureLimits>());
        }
    }
}

#[test]
fn report_source_hidden_input_and_explicit_reselection() {
    let mut app = game();
    app.insert_resource(Vec::<TextureLimits>::new())
        .insert_resource(TexturePreflight(|w, l| {
            w.resources.expect_mut::<Vec<TextureLimits>>().push(l);
            Ok(())
        }));
    let (ctx, mut b) = window(app);
    for side in [None, Some(2048), None, Some(2048)] {
        frame(&ctx, &mut b, side);
    }
    // 隐藏时只收原始报告，恢复显示后框架合并之前保存的输入。
    let mut pending = egui::RawInput {
        max_texture_side: Some(4096),
        ..Default::default()
    };
    b.raw_input_hook(&ctx, &mut pending);
    assert_eq!(b.window.limits(2048).effective_max_side, 2048);
    assert_eq!(
        b.app.world().resources.expect::<Vec<TextureLimits>>().len(),
        2
    );
    pending.append(egui::RawInput::default());
    frame(&ctx, &mut b, pending.max_texture_side);
    frame(&ctx, &mut b, None);
    TexturePreflight::request(b.app.world_mut());
    TexturePreflight::request(b.app.world_mut());
    frame(&ctx, &mut b, None);
    frame(&ctx, &mut b, Some(2048));
    let calls = b.app.world().resources.expect::<Vec<TextureLimits>>();
    assert_eq!(
        calls
            .iter()
            .map(|l| (l.reported_max_side, l.effective_max_side))
            .collect::<Vec<_>>(),
        [
            (None, 2048),
            (Some(2048), 2048),
            (Some(4096), 4096),
            (Some(4096), 4096),
            (Some(2048), 2048)
        ]
    );
    assert_eq!(b.app.world().resources.expect::<Time>().frame, 8);
    frame(&ctx, &mut b, Some(1));
    assert_eq!(b.app.world().resources.expect::<Time>().frame, 8);
}

type Key = Handle<Image>;

struct Groups {
    choices: Vec<Vec<Key>>,
    preferred: usize,
    selected: Option<usize>,
    calls: usize,
    hidden: Option<Key>,
}

// 游戏只发布一次完整选择。最后一项是几何后备，None 表示不用任何纹理。
fn select(w: &mut World, limits: TextureLimits) -> Result<(), TextureIssue> {
    let g = w.resources.expect::<Groups>();
    let images = w.resources.get::<Assets<Image>>();
    let selected = [Some(g.preferred), g.selected, Some(2)]
        .into_iter()
        .flatten()
        .find(|&i| {
            g.choices[i]
                .iter()
                .all(|&key| limits.check(images, key).is_ok())
        });
    let g = w.resources.expect_mut::<Groups>();
    g.calls += 1;
    g.selected = selected;
    Ok(())
}

fn draw(w: &mut World) {
    let rect = Rect::from_min_size(Vec2::ZERO, Vec2::splat(4.0));
    let mut list = w.resources.remove::<DrawList>().unwrap();
    let g = w.resources.expect::<Groups>();
    if let Some(i) = g.selected {
        for &key in &g.choices[i] {
            if Some(key) != g.hidden {
                list.sprite(Layer::WORLD, 0., key, rect, rect);
            }
        }
    } else {
        list.rect(Layer::WORLD, rect, trellia_gfx::Color::WHITE);
    }
    w.resources.insert(list);
}

fn fixture() -> (egui::Context, EguiApp, [Key; 7]) {
    let mut app = game();
    let mut images = Assets::default();
    let k = [1, 2, 3, 1024, 2048, 4096, 4096].map(|width| {
        images.add(Image {
            width,
            height: 1,
            rgba: vec![255; 4 * width as usize],
        })
    });
    app.insert_resource(images)
        .insert_resource(Groups {
            choices: vec![k.into(), vec![k[0], k[1]], vec![k[0]]],
            preferred: 0,
            selected: None,
            calls: 0,
            hidden: None,
        })
        .insert_resource(TexturePreflight(select))
        .add_system(Stage::Render, draw);
    let (ctx, b) = window(app);
    (ctx, b, k)
}

#[test]
fn d4_whole_group_before_any_visible_command() {
    let (ctx, mut b, _) = fixture();
    for (side, expected, selected) in [
        (2048, (1, 1), 2),
        (4096, (6, 7), 0),
        (2048, (0, 1), 2),
        (4096, (0, 7), 0),
    ] {
        assert_eq!(frame(&ctx, &mut b, Some(side)), expected);
        let g = b.app.world().resources.expect::<Groups>();
        assert_eq!(g.selected, Some(selected));
        assert_eq!(g.preferred, 0);
    }
    assert_eq!(b.app.world().resources.expect::<Groups>().calls, 4);
}

#[test]
fn last_invisible_dependency_keeps_valid_old_group_then_falls_back_to_shapes() {
    let (ctx, mut b, k) = fixture();
    let r = &mut b.app.world_mut().resources;
    let group = r.expect_mut::<Groups>();
    group.preferred = 1;
    group.hidden = Some(k[6]);
    r.expect_mut::<Assets<Image>>()
        .get_mut(k[6])
        .unwrap()
        .rgba
        .pop();
    assert_eq!(frame(&ctx, &mut b, Some(4096)), (2, 2));
    b.app.world_mut().resources.expect_mut::<Groups>().preferred = 0;
    TexturePreflight::request(b.app.world_mut());
    assert_eq!(frame(&ctx, &mut b, None), (0, 2));
    assert_eq!(b.app.world().resources.expect::<Groups>().selected, Some(1));
    for (index, expected, selected) in [(1, (0, 1), Some(2)), (0, (0, 0), None)] {
        b.app
            .world_mut()
            .resources
            .expect_mut::<Assets<Image>>()
            .get_mut(k[index])
            .unwrap()
            .rgba
            .pop();
        TexturePreflight::request(b.app.world_mut());
        assert_eq!(frame(&ctx, &mut b, None), expected);
        assert_eq!(
            b.app.world().resources.expect::<Groups>().selected,
            selected
        );
    }
    let r = &b.app.world().resources;
    assert_eq!(r.expect::<DrawList>().len(), 1);
    assert_eq!(r.expect::<Groups>().preferred, 0);
    assert_eq!(r.expect::<Assets<Image>>().len(), 7);
}

#[test]
fn required_failure_keeps_first_error_and_blocks_all_game_work() {
    let mut app = game();
    let mut images = Assets::default();
    let key = images.add_with_path(
        "required.png",
        Image {
            width: 2049,
            height: 1,
            rgba: vec![0; 2049 * 4],
        },
    );
    app.add_plugin(trellia_audio::AudioPlugin)
        .insert_resource(key)
        .insert_resource(images)
        .insert_resource(TexturePreflight(|w, limits| {
            limits.check(w.resources.get(), *w.resources.expect::<Key>())?;
            Ok(())
        }))
        .add_system(Stage::Startup, |_| panic!("Startup ran"))
        .add_system(Stage::Render, |_| panic!("Render ran"));
    app.world_mut()
        .resources
        .expect_mut::<AudioQueue>()
        .stop_music();
    trellia_scene::add_ui_hook(&mut app, |_, _| panic!("game UI ran"));
    let (ctx, mut b) = window(app);
    for side in [None, Some(0), Some(4096)] {
        assert_eq!(frame(&ctx, &mut b, side), (0, 0));
    }
    let r = &b.app.world().resources;
    assert_eq!(r.expect::<AudioQueue>().peek().len(), 1);
    assert_eq!(r.expect::<Time>().frame, 0);
    assert_eq!(r.expect::<Time>().fixed_tick, 0);
    let err = finish_window(Ok(()), b.window.fatal.get()).unwrap_err();
    let issue = err.downcast_ref::<TextureIssue>().unwrap();
    assert_eq!(issue.path.as_deref(), Some("required.png"));
    assert_eq!(issue.limits.reported_max_side, None);
    assert_eq!(
        issue.reason,
        TextureReason::Invalid(trellia_assets::ImageIssue::SideLimit { max_side: 2048 })
    );
    assert_eq!(issue.stage, TextureStage::Preflight);
    assert_eq!(issue.backend, "Glow");
}

#[test]
fn native_initialization_failure_keeps_cause() {
    let src = std::io::Error::other("injected context failure");
    let error = finish_window(Err(eframe::Error::AppCreation(Box::new(src))), None).unwrap_err();
    assert!(error.to_string().contains("Glow"));
    assert_eq!(error.root_cause().to_string(), "injected context failure");
    assert!(error.root_cause().is::<std::io::Error>());
}

#[test]
fn active_diagnostics_deduplicate_a_hundred_frames_and_rearm_after_repair() {
    let ctx = egui::Context::default();
    let mut images = Assets::default();
    let bad = images.add_with_path(
        "late.png",
        Image {
            width: 1,
            height: 1,
            rgba: vec![255; 3],
        },
    );
    let mut list = DrawList::default();
    let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
    for _ in 0..8 {
        list.sprite(Layer::WORLD, 0., bad, r, r);
    }
    let cmds = list.sorted();
    let limits = TextureLimits {
        reported_max_side: Some(2048),
        effective_max_side: 2048,
    };
    let mut cache = paint::TextureCache::default();
    let mut diagnostics = TextureDiagnostics::default();
    let mut warnings = 0;
    for frame in 0..104 {
        if frame == 100 {
            images.get_mut(bad).unwrap().rgba.push(255);
        }
        if frame == 102 {
            images.get_mut(bad).unwrap().rgba.pop();
        }
        let broken = !(100..102).contains(&frame);
        let mut out = ctx.run_ui(
            egui::RawInput {
                max_texture_side: Some(2048),
                ..Default::default()
            },
            |ui| {
                let issues = cache.prepare(&ctx, cmds, Some(&images), limits);
                warnings += diagnostics.update(issues);
                assert_eq!(diagnostics.iter().count(), usize::from(broken));
                if broken {
                    let issue = diagnostics.get(bad).unwrap();
                    assert_eq!(issue.path.as_deref(), Some("late.png"));
                    assert_eq!(issue.rgba_len, Some(3));
                    assert_eq!(issue.dimensions, Some([1, 1]));
                    assert_eq!(issue.limits, limits);
                }
                if ctx.current_pass_index() == 0 {
                    ui.ctx().request_discard("repeat");
                }
            },
        );
        let requests = out
            .textures_delta
            .set
            .keys()
            .filter(|id| **id != egui::TextureId::default())
            .count();
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, 2);
        assert_eq!(requests, usize::from(frame == 100));
        assert_eq!(warnings, if frame >= 102 { 2 } else { 1 });
    }
}

#[test]
fn unregistered_policy_still_checks_dynamic_images_and_publishes_diagnostics() {
    let (ctx, mut b, k) = fixture();
    let r = &mut b.app.world_mut().resources;
    r.remove::<TexturePreflight>();
    r.expect_mut::<Groups>().selected = Some(0);
    assert_eq!(frame(&ctx, &mut b, Some(2048)), (5, 5));
    let issues = b.app.world().resources.expect::<TextureDiagnostics>();
    assert_eq!(issues.iter().count(), 2);
    assert_eq!(issues.get(k[5]).unwrap().stage, TextureStage::Submission);
    assert!(issues.get(k[6]).is_some());
    assert_eq!(frame(&ctx, &mut b, Some(4096)), (2, 7));
    assert_eq!(
        b.app
            .world()
            .resources
            .expect::<TextureDiagnostics>()
            .iter()
            .count(),
        0
    );
}

#[test]
fn late_required_failure_stops_before_next_game_frame() {
    let mut app = game();
    let mut images = Assets::default();
    let key = images.add_with_path(
        "required.png",
        Image {
            width: 1,
            height: 4096,
            rgba: vec![255; 16384],
        },
    );
    app.insert_resource(key)
        .insert_resource(images)
        .insert_resource(TexturePreflight(|w, l| {
            l.check(w.resources.get(), *w.resources.expect::<Key>())?;
            Ok(())
        }));
    let (ctx, mut backend) = window(app);
    frame(&ctx, &mut backend, Some(4096));
    frame(&ctx, &mut backend, Some(2048));
    frame(&ctx, &mut backend, Some(4096));
    let time = backend.app.world().resources.expect::<Time>();
    assert_eq!((time.frame, time.fixed_tick), (1, 1));
    let issue = backend.window.fatal.get().unwrap();
    assert_eq!(issue.limits.reported_max_side, Some(2048));
    assert_eq!(issue.handle, Some(key));
    assert_eq!(issue.dimensions, Some([1, 4096]));
    let msg = issue.to_string();
    assert!(
        msg.contains("Glow") && msg.contains("2048") && msg.contains("required.png"),
        "{msg}"
    );
}
