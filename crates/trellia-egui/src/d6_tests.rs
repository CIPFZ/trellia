//! ADR-023 两组定义、选择和失败隔离。使用真实首遍预检与重排路径。
use super::*;
use eframe::App as _;
use trellia_assets::{AssetError, AssetServer, Handle};
use trellia_core::{Stage, Time, World};
use trellia_gfx::{AnimationClip, AnimationEvent, Animator, Atlas, GfxPlugin, Layer, Rect, Sprite};
mod group;
#[path = "../../trellia-gfx/tests/d1_assets/support.rs"]
#[expect(dead_code, reason = "仅复用 D1 临时夹具")]
mod support;
use group::{Sheet, check_manifest, prepare};
use support::{ATLAS, BITE, FRAME, PNG, Root, SMALL};
type Key = Handle<Image>;

fn world(r: &Root) -> World {
    let mut w = World::new();
    w.resources.insert(r.server());
    w
}
fn sheet(s: &AssetServer) -> Sheet {
    Sheet::read(s, ATLAS, [BITE]).unwrap()
}

#[test]
fn manifest_checks_all_clip_bindings_and_versions() {
    let r = Root::new();
    let s = r.server();
    let original = sheet(&s);
    check_manifest(&s, [&original, &sheet(&s)].into_iter()).unwrap();
    r.copy(ATLAS, "alias");
    let other = Sheet::read(&s, "alias", [BITE]).unwrap();
    assert!(check_manifest(&s, [&original, &other].into_iter()).is_err());
    r.write(
        BITE,
        &s.read_string(BITE).unwrap().replace("bite_hit", "new"),
    );
    assert!(check_manifest(&s, [&original, &sheet(&s)].into_iter()).is_err());
    r.copy(BITE, BITE);
    r.write(ATLAS, &s.read_string(ATLAS).unwrap().replace("0.5", "0.3"));
    assert!(check_manifest(&s, [&original, &sheet(&s)].into_iter()).is_err());
    assert!(check_manifest(&Root::new().server(), [&original].into_iter()).is_err());
}

#[test]
fn drift_rejects_candidate_without_rewriting_successful_cache() {
    for change in [
        "order", "anchor", "image", "event", "duration", "looping", "name", "rect",
    ] {
        let r = Root::new();
        let s = r.server();
        let group = [sheet(&s)];
        let atlas = s.read_string(ATLAS).unwrap();
        let clip = s.read_string(BITE).unwrap();
        match change {
            "order" => r.write(
                ATLAS,
                &atlas
                    .replace("walk_0", "tmp")
                    .replace("walk_1", "walk_0")
                    .replace("tmp", "walk_1"),
            ),
            "anchor" => r.write(ATLAS, &atlas.replace("0.5", "0.25")),
            "rect" => r.write(ATLAS, &atlas.replace("w: 64", "w: 63")),
            "image" => {
                r.copy(PNG, "another.png");
                r.write(ATLAS, &atlas.replace(PNG, "another.png"));
            }
            "event" => r.write(BITE, &clip.replace("bite_hit", "bite_other")),
            "duration" => r.write(BITE, &clip.replace("ticks: 20", "ticks: 21")),
            "looping" => r.write(BITE, &clip.replace("true", "false")),
            "name" => r.write(BITE, &clip.replace("walker_bite", "alt")),
            _ => unreachable!(),
        }
        let mut w = world(&r);
        assert!(
            matches!(prepare(&mut w, &group), Err(AssetError::Validation { .. })),
            "{change}"
        );
        r.write(ATLAS, &atlas);
        r.write(BITE, &clip);
        assert!(
            prepare(&mut w, &group).is_err(),
            "已登记冲突不能通过改文件绕过"
        );
        assert_eq!(w.resources.expect::<Assets<Atlas>>().len(), 1);
        let mut cold = world(&r);
        let keys = prepare(&mut cold, &group).unwrap();
        r.write(ATLAS, "bad");
        r.write(BITE, "bad");
        assert_eq!(prepare(&mut cold, &group).unwrap(), keys);
    }
}

#[test]
fn reject_whole_group_when_shared_image_fits_only_one_sheet() {
    for bad_first in [true, false] {
        let r = Root::new();
        let mut w = world(&r);
        let mut images = Assets::default();
        let k = images.add_with_path(
            PNG,
            Image {
                width: 1,
                height: 1,
                rgba: vec![1; 4],
            },
        );
        w.resources.insert(images);
        let valid = r#"(name:"small",x:0,y:0,w:1,h:1)"#;
        r.atlas("small", PNG, valid);
        let read = |path| Sheet::read(&r.server(), path, Vec::<String>::new()).unwrap();
        let pair = if bad_first {
            [read(ATLAS), read("small")]
        } else {
            [read("small"), read(ATLAS)]
        };
        assert!(prepare(&mut w, &pair).is_err());
        assert_eq!(prepare(&mut w, &[read("small")]).unwrap(), [k]);
        r.atlas(ATLAS, PNG, valid);
        let repaired = [read("small"), read(ATLAS)];
        assert_eq!(prepare(&mut w, &repaired).unwrap(), [k, k]);
        // 同一缓存图集也要重新核实当前尺寸。
        let img = w
            .resources
            .expect_mut::<Assets<Image>>()
            .get_mut(k)
            .unwrap();
        img.width = 0;
        assert!(prepare(&mut w, &repaired).is_err());
        assert_eq!(w.resources.expect::<Assets<Image>>().len(), 1);
    }
}

#[derive(Default)]
struct Choice {
    ready: [Option<Vec<Key>>; 2],
    active: Option<usize>,
    calls: usize,
    required: bool,
    events: Vec<u64>,
}
fn stage(w: &mut World, i: usize, defs: &[Sheet]) -> Result<(), AssetError> {
    let keys = prepare(w, defs)?;
    w.resources.expect_mut::<Choice>().ready[i] = Some(keys);
    TexturePreflight::request(w);
    Ok(())
}
fn choose(w: &mut World, limits: TextureLimits) -> Result<(), TextureIssue> {
    let state = w.resources.expect::<Choice>();
    let images = w.resources.get::<Assets<Image>>();
    if state.required {
        for &k in state.ready[1].as_ref().unwrap() {
            limits.check(images, k)?;
        }
    }
    let active = [Some(1), state.active, Some(0)]
        .into_iter()
        .flatten()
        .find(|&i| {
            state.ready[i]
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|&k| limits.check(images, k).is_ok()))
        });
    let state = w.resources.expect_mut::<Choice>();
    state.active = active;
    state.calls += 1;
    Ok(())
}

fn register_wide(w: &mut World) {
    let images = w.resources.expect_mut::<Assets<Image>>();
    images.add_with_path(
        "wide",
        Image {
            width: 4096,
            height: 1,
            rgba: vec![255; 4096 * 4],
        },
    );
}

fn fixture(r: &Root) -> (EguiApp, egui::Context, [Vec<Sheet>; 2]) {
    let mut app = App::new();
    r.atlas("wide.ron", "wide", r#"(name:"bite_0",x:0,y:0,w:1,h:1)"#);
    r.atlas("hidden.ron", "hidden.png", FRAME);
    r.write("other.ron",r#"AnimationClip(name:"other",looping:true,frames:[(frame:"bite_0",ticks:1,event:"other")])"#);
    let s = r.server();
    let defs = [
        vec![sheet(&s)],
        vec![
            Sheet::read(&s, "wide.ron", ["other.ron"]).unwrap(),
            Sheet::read(&s, "hidden.ron", Vec::<String>::new()).unwrap(),
        ],
    ];
    check_manifest(&s, defs.iter().flatten()).unwrap();
    app.add_plugin(GfxPlugin::new(Vec2::splat(128.)))
        .insert_resource(s)
        .insert_resource(Choice::default())
        .insert_resource(TexturePreflight(choose))
        .add_system(Stage::FixedUpdate, |w| {
            for e in w.events.this_tick::<AnimationEvent>() {
                assert_eq!(e.value.event, "bite_hit");
                let tick = w.resources.expect::<Time>().fixed_tick;
                w.resources.expect_mut::<Choice>().events.push(tick);
            }
        })
        .add_system(Stage::Render, |w| {
            let state = w.resources.expect::<Choice>();
            let Some(i) = state.active else {
                return;
            };
            let key = state.ready[i].as_ref().unwrap()[0]; // 末图是未显示依赖。
            let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
            w.resources
                .expect_mut::<DrawList>()
                .sprite(Layer::WORLD, 0., key, rect, rect);
        });
    let w = app.world_mut();
    stage(w, 0, &defs[0]).unwrap();
    let a = w
        .resources
        .expect::<Assets<Atlas>>()
        .handle_by_path(ATLAS)
        .unwrap();
    let c = w
        .resources
        .expect::<Assets<AnimationClip>>()
        .handle_by_path(BITE)
        .unwrap();
    w.spawn((Sprite::new(a), Animator::new(c)));
    let ctx = egui::Context::default();
    ctx.add_plugin(trellia_scene::EguiInput::default());
    (
        EguiApp::with_audio(app, String::new(), RodioBackend::silent()),
        ctx,
        defs,
    )
}
fn frame(
    b: &mut EguiApp,
    ctx: &egui::Context,
    report: Option<usize>,
    selected: Option<usize>,
    requests: usize,
) {
    let mut raw = egui::RawInput {
        max_texture_side: report,
        ..Default::default()
    };
    b.raw_input_hook(ctx, &mut raw);
    let mut out = ctx.run_ui(raw, |ui| {
        b.run_pass(ui, 1. / 60.);
        if ctx.current_pass_index() == 0 {
            ui.ctx().request_discard("D6");
        }
    });
    assert_eq!(out.platform_output.num_completed_passes, 2);
    let count = out
        .textures_delta
        .set
        .keys()
        .filter(|&&id| id != egui::TextureId::default())
        .count();
    out.textures_delta.clear();
    assert_eq!(count, requests);
    let state = b.app.world().resources.expect::<Choice>();
    assert_eq!(state.active, selected);
    let ids: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Mesh(m) => Some(m.texture_id),
            _ => None,
        })
        .collect();
    if let Some(i) = selected {
        let key = state.ready[i].as_ref().unwrap()[0];
        assert_eq!(ids, [b.textures.requested[&key].texture.id()]);
    } else {
        assert!(ids.is_empty());
    }
}

#[test]
fn late_invisible_failure_keeps_old_then_reselects_before_frame_without_io() {
    let r = Root::new();
    let (mut b, ctx, defs) = fixture(&r);
    frame(&mut b, &ctx, None, Some(0), 1);
    frame(&mut b, &ctx, Some(4096), Some(0), 0);
    assert_eq!(b.app.world().resources.expect::<Assets<Image>>().len(), 1);
    register_wide(b.app.world_mut());
    for attempt in 0..2 {
        let error = stage(b.app.world_mut(), 1, &defs[1]).unwrap_err();
        if attempt == 0 {
            assert!(matches!(error, AssetError::Io { .. }));
        } else {
            assert!(matches!(error, AssetError::Image { .. }));
        }
        assert!(b.app.world().resources.expect::<Choice>().ready[1].is_none());
        frame(&mut b, &ctx, None, Some(0), 0);
        std::fs::write(
            r.path("hidden.png"),
            &r.server().read_bytes(PNG).unwrap()[..400],
        )
        .unwrap();
    }
    r.copy(SMALL, "hidden.png");
    stage(b.app.world_mut(), 1, &defs[1]).unwrap();
    assert_eq!(b.app.world().resources.expect::<Choice>().active, Some(0));
    b.app.world_mut().resources.remove::<AssetServer>();
    drop(r);
    frame(&mut b, &ctx, None, Some(1), 1);
    frame(&mut b, &ctx, Some(2048), Some(0), 0);
    frame(&mut b, &ctx, Some(4096), Some(1), 0);
    for _ in 7..70 {
        frame(&mut b, &ctx, None, Some(1), 0);
    }
    let state = b.app.world().resources.expect::<Choice>();
    assert_eq!(state.calls, 5);
    assert_eq!(state.events, [20, 70]);
}

#[test]
fn required_group_blocks_first_frame_and_keeps_error() {
    let r = Root::new();
    let (mut b, ctx, defs) = fixture(&r);
    register_wide(b.app.world_mut());
    r.copy(SMALL, "hidden.png");
    stage(b.app.world_mut(), 1, &defs[1]).unwrap();
    b.app.world_mut().resources.expect_mut::<Choice>().required = true;
    frame(&mut b, &ctx, None, None, 0);
    frame(&mut b, &ctx, Some(4096), None, 0);
    let err = b.window.fatal.get().unwrap();
    assert_eq!(err.stage, TextureStage::Preflight);
    assert_eq!(err.limits.reported_max_side, None);
    assert_eq!(err.path.as_deref(), Some("wide"));
    assert_eq!(b.app.world().resources.expect::<Time>().frame, 0);
}
