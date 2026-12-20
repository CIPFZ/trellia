//! 场景切换的公开入口（UC-30～32、60、62、73）。
#![forbid(unsafe_code)]

use trellia::{
    gfx::preload::Limits,
    prelude::*,
    transition::{SceneTransition, Status},
};

const SMALL: &str = "demo/placeholder_8x8.png";
const PNG: &str = "demo/walker.png";
const ATLAS: &str = "demo/walker.atlas.ron";

struct Panel(&'static str);
#[derive(Default)]
struct Trace(Vec<(&'static str, &'static str)>);
impl Panel {
    fn record(&self, w: &mut World, event: &'static str) {
        w.resources.expect_mut::<Trace>().0.push((self.0, event));
    }
}
impl Scene for Panel {
    fn name(&self) -> &'static str {
        self.0
    }
    fn on_enter(&mut self, w: &mut World) {
        self.record(w, "enter");
    }
    fn on_exit(&mut self, w: &mut World) {
        self.record(w, "exit");
    }
    fn fixed_update(&mut self, w: &mut World) {
        self.record(w, "tick");
    }
    fn draw(&mut self, w: &mut World) {
        if self.0 == "B" {
            let images = w.resources.expect::<Assets<Image>>();
            let atlases = w.resources.expect::<Assets<Atlas>>();
            let atlas = atlases.expect(atlases.handle_by_path(ATLAS).unwrap());
            assert_eq!(Some(atlas.image), images.handle_by_path(PNG));
            assert!(images.handle_by_path(SMALL).is_some());
        }
        self.record(w, "draw");
    }
}

fn setup() -> (HeadlessRunner, SceneTransition) {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin {
        root: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets").into()),
    })
    .add_plugin(GfxPlugin::new(Vec2::new(640., 480.)))
    .add_plugin(ScenePlugin::new(Panel("A")))
    .insert_resource(Trace::default());
    let t = SceneTransition::new(
        app.world().resources.expect::<AssetServer>(),
        Limits {
            max_images: 1,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut runner = trellia::run_headless(app);
    runner.frame();
    (runner, t)
}
fn drain(t: &mut SceneTransition, w: &mut World) {
    while t.status() == Status::Loading {
        t.pump(w, None);
        std::thread::yield_now();
    }
}
fn prepare(t: &mut SceneTransition, w: &mut World) {
    t.request(Panel("B"), &[SMALL, SMALL, PNG], &[ATLAS, ATLAS]);
    assert_eq!(t.progress(), (0, 3));
    assert!(!t.commit(w, None));
    drain(t, w);
    assert_eq!(t.status(), Status::Ready, "{:?}", t.error());
    assert_eq!(t.progress(), (3, 3));
}

#[test]
fn explicit_boundary_reuses_tables_and_replays_same_ticks() {
    fn replay(warm: bool) -> Vec<(&'static str, &'static str)> {
        let (mut app, mut t) = setup();
        if warm {
            prepare(&mut t, app.app_mut().world_mut());
            t.cancel();
        }
        for _ in 0..5 {
            prepare(&mut t, app.app_mut().world_mut());
            app.frame();
            assert_eq!(
                app.app()
                    .world()
                    .resources
                    .expect::<SceneStack>()
                    .top_name(),
                Some("A")
            );
            assert!(t.commit(app.app_mut().world_mut(), Some(192)));
            assert!(!t.commit(app.app_mut().world_mut(), None));
            assert_eq!(t.status(), Status::Idle);
            app.frame();
            let trace = &app.app().world().resources.expect::<Trace>().0;
            assert!(trace.ends_with(&[
                ("A", "tick"),
                ("A", "exit"),
                ("B", "enter"),
                ("B", "draw")
            ]));
            t.request(Panel("A"), &[SMALL], &[]);
            let w = app.app_mut().world_mut();
            drain(&mut t, w);
            assert!(t.commit(w, None));
            app.frame();
        }
        let w = app.app().world();
        assert_eq!(w.resources.expect::<Assets<Atlas>>().len(), 1);
        let images = w.resources.expect::<Assets<Image>>();
        assert_eq!(images.len(), 2);
        assert_eq!(
            images.iter().map(|(_, img)| img.rgba.len()).sum::<usize>(),
            (8 * 8 + 128 * 192) * 4
        );
        let trace = &w.resources.expect::<Trace>().0;
        assert_eq!(trace.iter().filter(|&&e| e == ("A", "exit")).count(), 5);
        assert_eq!(trace.iter().filter(|&&e| e == ("B", "enter")).count(), 5);
        trace.clone()
    }
    assert_eq!(replay(false), replay(true));
}

#[test]
fn missing_image_then_repair_and_retry() {
    let (mut app, mut t) = setup();
    t.request(Panel("C"), &["missing.png"], &[]);
    drain(&mut t, app.app_mut().world_mut());
    assert_eq!(t.status(), Status::Failed);
    assert!(matches!(t.error(),Some(AssetError::Io{path,..}) if path.ends_with("missing.png")));
    assert!(!t.commit(app.app_mut().world_mut(), None));
    app.frame();
    let w = app.app_mut().world_mut();
    assert!(
        w.resources
            .expect::<Trace>()
            .0
            .ends_with(&[("A", "tick"), ("A", "draw")])
    );
    let small = w
        .resources
        .expect::<AssetServer>()
        .load_image(SMALL)
        .unwrap();
    w.resources
        .expect_mut::<Assets<Image>>()
        .add_with_path("missing.png", small);
    t.retry();
    assert!(t.error().is_none());
    drain(&mut t, w);
    assert!(t.commit(w, None));
    app.frame();
    assert_eq!(
        app.app()
            .world()
            .resources
            .expect::<SceneStack>()
            .top_name(),
        Some("C")
    );
}

#[test]
fn cancellation_and_supersession_keep_only_last_target() {
    let (mut app, mut t) = setup();
    let w = app.app_mut().world_mut();
    for _ in 0..10 {
        t.request(Panel("stale"), &[PNG, "missing.png"], &[]);
        t.pump(w, None);
        t.cancel();
        t.request(Panel("stale"), &["missing.png"], &[]);
        t.pump(w, None);
    }
    prepare(&mut t, w);
    assert!(t.commit(w, None));
    app.frames(2);
    assert!(
        !app.app()
            .world()
            .resources
            .expect::<Trace>()
            .0
            .iter()
            .any(|e| e.0 == "stale")
    );
}

#[test]
fn reject_bad_atlas_bounds_and_cached_binding_conflicts() {
    let (mut app, mut t) = setup();
    let w = app.app_mut().world_mut();
    let small = w
        .resources
        .expect::<AssetServer>()
        .load_image(SMALL)
        .unwrap();
    w.resources
        .expect_mut::<Assets<Image>>()
        .add_with_path(PNG, small);
    t.request(Panel("B"), &[], &[ATLAS]);
    drain(&mut t, w);
    assert!(matches!(t.error(), Some(AssetError::Validation{path,..}) if path.ends_with(ATLAS)));
    assert!(w.resources.expect::<Assets<Atlas>>().is_empty());
    w.resources.insert(Assets::<Image>::default());
    prepare(&mut t, w);
    let small = w
        .resources
        .expect::<Assets<Image>>()
        .handle_by_path(SMALL)
        .unwrap();
    let atlases = w.resources.expect_mut::<Assets<Atlas>>();
    let key = atlases.handle_by_path(ATLAS).unwrap();
    let original = atlases.expect(key).clone();
    atlases.get_mut(key).unwrap().image = small;
    assert!(!t.commit(w, None));
    for damage in 0..3 {
        let atlas = w
            .resources
            .expect_mut::<Assets<Atlas>>()
            .get_mut(key)
            .unwrap();
        *atlas = original.clone();
        match damage {
            0 => atlas.by_name.clear(),
            1 => atlas.frames.reverse(),
            _ => atlas.frames[0].anchor.x += 1.,
        }
        t.retry();
        drain(&mut t, w);
        assert_eq!(t.status(), Status::Failed);
    }
    assert!(!SceneCommands::pending_in(w));
}

#[test]
fn commit_rechecks_context_and_all_images() {
    for damage in 0..6 {
        let (mut app, mut t) = setup();
        let w = app.app_mut().world_mut();
        prepare(&mut t, w);
        match damage {
            0 => {}
            1 => {
                w.resources.insert(AssetServer::with_root("elsewhere"));
            }
            2 => {
                w.resources.insert(Assets::<Image>::default());
            }
            3 => {
                w.resources.remove::<Assets<Atlas>>();
            }
            4 => {
                let images = w.resources.expect_mut::<Assets<Image>>();
                let key = images.handle_by_path(SMALL).unwrap();
                images.get_mut(key).unwrap().rgba.pop();
            }
            _ => w
                .resources
                .expect_mut::<SceneCommands>()
                .push(Panel("overlay")),
        }
        assert!(!t.commit(w, (damage == 0).then_some(191)));
        assert_eq!(t.status(), Status::Failed);
        assert_eq!(SceneCommands::pending_in(w), damage == 5);
    }
}
