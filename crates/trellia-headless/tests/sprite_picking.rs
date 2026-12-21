//! 真实 UI 分流、逐次按下和场景归属（UC-20、40、60、74、87）。
#![forbid(unsafe_code)]

use egui::{Event, Pos2, pos2};
use trellia_assets::{Assets, Handle, Image};
use trellia_core::{
    App, Entity, FrameInput, Input, InputEvent, MouseButton, Stage, Transform2D, Vec2, World,
};
use trellia_gfx::{
    Atlas, AtlasFrame, GfxPlugin, Pickable, Rect, Sprite, SpritePickingPlugin, hovered_sprite,
    pick_sprite,
};
use trellia_headless::HeadlessRunner;
use trellia_scene::{Scene, SceneCommands, SceneOwner, ScenePlugin, add_ui_hook};

const A: Vec2 = Vec2::new(20., 50.);
const B: Vec2 = Vec2::new(80., 50.);

fn app() -> (App, Handle<Atlas>) {
    let mut app = App::new();
    app.add_plugin(SpritePickingPlugin)
        .add_plugin(GfxPlugin::new(Vec2::splat(100.)));
    let image = Assets::default().add(Image {
        width: 60,
        height: 40,
        rgba: vec![255; 60 * 40 * 4],
    });
    let atlas = app
        .world_mut()
        .resources
        .expect_mut::<Assets<Atlas>>()
        .add(Atlas {
            image,
            frames: vec![AtlasFrame {
                name: "frame".into(),
                src_px: Rect::from_min_size(Vec2::ZERO, Vec2::new(60., 40.)),
                anchor: Vec2::splat(0.5),
            }],
            by_name: Default::default(),
        });
    (app, atlas)
}

#[derive(Default)]
struct Probe {
    hover: Option<Entity>,
    presses: Vec<Option<Entity>>,
}

fn screen(events: Vec<Event>) -> egui::RawInput {
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(400., 200.),
        )),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&raw.viewport_id)
        .unwrap()
        .native_pixels_per_point = Some(2.);
    raw
}

fn click(pos: Pos2) -> [Event; 2] {
    [true, false].map(|pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    })
}

#[test]
fn hover_and_presses_use_separate_positions_with_ui_capture_dpi_and_bars() {
    let (mut app, atlas) = app();
    app.add_system(Stage::Update, |w| {
        let hover = hovered_sprite(w).map(|h| h.entity);
        let presses = w
            .resources
            .expect::<Input>()
            .presses(MouseButton::Left)
            .map(|p| pick_sprite(w, p).map(|h| h.entity))
            .collect();
        w.resources.insert(Probe { hover, presses });
    });
    let left = app
        .world_mut()
        .spawn((Transform2D::new(A), Sprite::new(atlas), Pickable));
    let right = app
        .world_mut()
        .spawn((Transform2D::new(B), Sprite::new(atlas), Pickable));
    let ui = pos2(140., 100.);
    let a = pos2(175., 100.);
    let b = pos2(260., 100.);
    let bar = pos2(90., 100.);
    add_ui_hook(&mut app, |_, ctx| {
        let mut root = egui::Ui::new(ctx.clone(), egui::Id::new("root"), egui::UiBuilder::new());
        root.put(
            egui::Rect::from_center_size(pos2(140., 100.), egui::vec2(40., 40.)),
            egui::Button::new("UI"),
        );
    });
    let mut r = HeadlessRunner::new(app);
    let probe = |r: &HeadlessRunner| {
        let p = r.app().world().resources.expect::<Probe>();
        (p.hover, p.presses.clone())
    };
    r.frame_ui(screen(vec![]), 0.);
    r.frame_ui(screen(vec![Event::PointerMoved(ui)]), 0.);
    assert_eq!(
        r.app().world().resources.expect::<Input>().mouse_pos,
        Some(A)
    );
    assert_eq!(probe(&r), (None, vec![]));
    let mut events = [ui, a, bar, b, pos2(200., 30.), a]
        .into_iter()
        .flat_map(click)
        .collect::<Vec<_>>();
    events.push(Event::PointerMoved(b));
    r.frame_ui(screen(events), 0.);
    assert_eq!(
        probe(&r),
        (Some(right), vec![Some(left), Some(right), None, Some(left)])
    );
    r.frame_ui(
        screen(vec![click(ui)[0].clone(), Event::PointerMoved(b)]),
        0.,
    );
    assert_eq!(probe(&r), (None, vec![]));
    r.frame_ui(screen(vec![Event::PointerGone]), 0.);
    assert_eq!(probe(&r), (None, vec![]));
    r.frame_ui(screen(vec![Event::PointerMoved(bar)]), 0.);
    assert_eq!(probe(&r), (None, vec![]));
    r.frame_ui(screen(vec![Event::PointerMoved(ui)]), 0.);
    assert_eq!(probe(&r), (None, vec![]));
    for (events, expected) in [
        (vec![], Some(left)),
        (vec![InputEvent::CancelHeld], None),
        (vec![InputEvent::PointerGone], None),
        (vec![InputEvent::Focused(false)], None),
        (vec![InputEvent::Focused(true)], Some(left)),
    ] {
        r.frame_with(FrameInput {
            window_size_px: (100, 100),
            mouse_pos_px: Some((20., 50.)),
            events,
            ..Default::default()
        });
        assert_eq!(probe(&r), (expected, vec![]));
    }
}

struct Room(Handle<Atlas>);
impl Scene for Room {
    fn name(&self) -> &'static str {
        "Room"
    }
    fn on_enter(&mut self, w: &mut World) {
        let entity = SceneOwner::current(w)
            .unwrap()
            .spawn(w, (Transform2D::new(A), Sprite::new(self.0), Pickable))
            .unwrap();
        w.resources.insert(entity);
        assert_eq!(pick_sprite(w, A), None, "新实例未绘制，旧实例已销毁");
    }
}

#[test]
fn same_scene_reentry_does_not_reuse_the_exited_hit() {
    let (mut app, atlas) = app();
    app.add_plugin(ScenePlugin::new(Room(atlas)));
    let mut r = HeadlessRunner::new(app);
    r.frame();
    let old = pick_sprite(r.app().world(), A).unwrap().entity;
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .replace(Room(atlas));
    r.frame();
    let w = r.app().world();
    assert!(!w.contains(old));
    assert_eq!(
        pick_sprite(w, A).unwrap().entity,
        *w.resources.expect::<Entity>()
    );
}
