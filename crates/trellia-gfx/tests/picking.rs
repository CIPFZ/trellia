//! 普通 ECS 精灵的提交快照和命中顺序（UC-20、21、24、26、40）。
#![forbid(unsafe_code)]

use trellia_assets::{Assets, Handle, Image};
use trellia_core::{App, Entity, FrameInput, Stage, Time, Transform2D, Vec2, World};
use trellia_gfx::{
    Atlas, AtlasFrame, DrawKind, DrawList, GfxPlugin, Layer, Pickable, Rect, Sprite, SpriteHit,
    SpritePickingPlugin, hovered_sprite, pick_sprite,
};

const P: Vec2 = Vec2::new(60., 60.);

fn setup() -> (App, Handle<Atlas>) {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::splat(100.)));
    let image = Assets::default().add(Image {
        width: 64,
        height: 64,
        rgba: vec![0; 64 * 64 * 4],
    });
    let atlas = app
        .world_mut()
        .resources
        .expect_mut::<Assets<Atlas>>()
        .add(Atlas {
            image,
            frames: vec![AtlasFrame {
                name: "frame".into(),
                src_px: Rect::from_min_size(Vec2::new(30., 20.), Vec2::new(20., 40.)),
                anchor: Vec2::new(0.25, 0.75),
            }],
            by_name: Default::default(),
        });
    (app, atlas)
}

fn render(app: &mut App) {
    app.frame(FrameInput {
        window_size_px: (100, 100),
        ..Default::default()
    });
}

fn hit(world: &World) -> Option<Entity> {
    pick_sprite(world, P).map(|h| h.entity)
}

#[test]
fn opt_in_and_first_update_wait_for_a_submission() {
    let (mut app, atlas) = setup();
    app.world_mut()
        .spawn((Transform2D::new(P), Sprite::new(atlas), Pickable));
    render(&mut app);
    assert_eq!(hit(app.world()), None);
    let mut disabled = app;
    let (mut app, atlas) = setup();
    app.add_plugin(SpritePickingPlugin)
        .add_system(Stage::Update, |world| {
            assert_eq!(
                hit(world).is_some(),
                world.resources.expect::<Time>().frame > 0
            );
        });
    app.world_mut()
        .spawn((Transform2D::new(P), Sprite::new(atlas), Pickable));
    render(&mut app);
    render(&mut app);
    disabled.insert_resource(app.world().resources.expect::<DrawList>().clone());
    assert_eq!(hit(disabled.world()), None);
}

#[test]
fn sorted_draw_order_including_ties_and_layer_changes() {
    let (mut app, atlas) = setup();
    app.add_plugin(SpritePickingPlugin);
    let spawn = |app: &mut App, x| {
        app.world_mut().spawn((
            Transform2D::new(Vec2::new(x, P.y)),
            Sprite::new(atlas),
            Pickable,
        ))
    };
    let a = spawn(&mut app, 59.);
    let b = spawn(&mut app, 62.);
    let mut decoration = Sprite::new(atlas);
    decoration.layer = Layer::OVERLAY;
    app.world_mut().spawn((Transform2D::new(P), decoration));
    let check = |app: &mut App| {
        render(app);
        let last = app
            .world_mut()
            .resources
            .expect_mut::<DrawList>()
            .sorted()
            .iter()
            .rev()
            .find_map(|cmd| match cmd.kind {
                DrawKind::Sprite { dst, .. } if cmd.layer != Layer::OVERLAY => Some(dst.min.x),
                _ => None,
            })
            .unwrap();
        let expected = if last < 55. { a } else { b };
        assert_eq!(hit(app.world()), Some(expected));
        expected
    };
    check(&mut app);
    app.world_mut().get_mut::<Sprite>(a).unwrap().sort_y_offset = 1.;
    assert_eq!(check(&mut app), a);
    app.world_mut().get_mut::<Sprite>(b).unwrap().layer = Layer::FX;
    assert_eq!(hit(app.world()), Some(a), "未绘制换层前仍按旧顺序");
    assert_eq!(check(&mut app), b);
    app.world_mut().resources.expect_mut::<DrawList>().clear();
    assert_eq!(hit(app.world()), None);
}

#[test]
fn interpolated_anchor_scale_flip_and_transparent_half_open_edges() {
    let (mut app, atlas) = setup();
    app.add_plugin(SpritePickingPlugin);
    let mut sprite = Sprite::new(atlas);
    sprite.scale = 2.;
    let e = app.world_mut().spawn((
        Transform2D {
            prev_pos: Vec2::new(20., 70.),
            pos: Vec2::new(80., 70.),
        },
        sprite,
        Pickable,
    ));
    app.frame(FrameInput {
        real_dt: Time::FIXED_DT * 0.5,
        window_size_px: (100, 100),
        ..Default::default()
    });
    // 插值锚点 (50,70)，绘制 [40,80) × [10,90)。
    let at = |app: &App, x, y| pick_sprite(app.world(), Vec2::new(x, y));
    assert_eq!(
        at(&app, 40., 10.),
        Some(SpriteHit {
            entity: e,
            frame_px: Vec2::ZERO
        })
    );
    assert_eq!(at(&app, 80., 10.), None);
    assert_eq!(at(&app, 40., 90.), None);
    assert_eq!(at(&app, 45., 20.).unwrap().frame_px, Vec2::new(2.5, 5.));
    app.world_mut().get_mut::<Sprite>(e).unwrap().flip_x = true;
    assert_eq!(at(&app, 45., 20.).unwrap().frame_px, Vec2::new(2.5, 5.));
    render(&mut app);
    assert_eq!(at(&app, 40., 10.).unwrap().frame_px, Vec2::new(20., 0.));
    assert_eq!(at(&app, 45., 20.).unwrap().frame_px, Vec2::new(17.5, 5.));
    app.world_mut()
        .get_mut::<Transform2D>(e)
        .unwrap()
        .teleport(Vec2::splat(90.));
    assert!(at(&app, 45., 20.).is_some());
    render(&mut app);
    assert_eq!(at(&app, 45., 20.), None);
    assert!(at(&app, 90., 90.).is_some());
    assert_eq!(at(&app, 100., 90.), None);
}

#[test]
fn stale_or_ineligible_front_sprite_falls_through_without_waiting_for_render() {
    let (mut app, atlas) = setup();
    app.add_plugin(SpritePickingPlugin);
    let bundle = || (Transform2D::new(P), Sprite::new(atlas), Pickable);
    let back = app.world_mut().spawn(bundle());
    let front = app.world_mut().spawn(bundle());
    app.world_mut().get_mut::<Sprite>(front).unwrap().layer = Layer::FX;
    render(&mut app);
    let w = app.world_mut();
    assert_eq!(hit(w), Some(front));
    w.get_mut::<Sprite>(front).unwrap().visible = false;
    assert_eq!(hit(w), Some(back));
    w.get_mut::<Sprite>(front).unwrap().visible = true;
    w.get_mut::<Sprite>(front).unwrap().frame = 99;
    assert_eq!(hit(w), Some(back));
    w.get_mut::<Sprite>(front).unwrap().frame = 0;
    w.entities.remove_one::<Pickable>(front).unwrap();
    assert_eq!(hit(w), Some(back));
    w.entities.insert_one(front, Pickable).unwrap();
    w.entities.remove_one::<Transform2D>(front).unwrap();
    assert_eq!(hit(w), Some(back));
    w.despawn(front).unwrap();
    let reused = w.spawn(bundle());
    assert_eq!(reused.id(), front.id());
    assert_ne!(reused, front);
    assert_eq!(hit(w), Some(back));
    w.despawn(back).unwrap();
    assert_eq!(hit(w), None);
}

#[test]
fn invalid_frames_and_degenerate_geometry_never_capture() {
    let (mut app, atlas) = setup();
    app.add_plugin(SpritePickingPlugin);
    let e = app
        .world_mut()
        .spawn((Transform2D::new(P), Sprite::new(atlas), Pickable));
    for scale in [0., -1., f32::NAN, f32::INFINITY] {
        app.world_mut().get_mut::<Sprite>(e).unwrap().scale = scale;
        render(&mut app);
        assert_eq!(hit(app.world()), None);
    }
    app.world_mut().get_mut::<Sprite>(e).unwrap().scale = 1.;
    app.world_mut().get_mut::<Sprite>(e).unwrap().frame = 1;
    render(&mut app);
    app.world_mut().get_mut::<Sprite>(e).unwrap().frame = 0;
    assert_eq!(hit(app.world()), None);
    render(&mut app);
    assert_eq!(hit(app.world()), Some(e));
    app.frame(FrameInput {
        mouse_pos_px: Some((60., 60.)),
        ..Default::default()
    });
    assert_eq!(hovered_sprite(app.world()), None);
}
