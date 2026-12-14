//! UC-21、24、74，排序后的独立仿射快照。
use trellia_assets::{Assets, Image};
use trellia_core::{App, Stage, Vec2, World};
use trellia_gfx::{AffineQuad, Color, DrawKind, DrawList, GfxPlugin, Layer, Rect};
use trellia_headless::HeadlessRunner;

#[test]
fn shear_mirrors_and_off_center_pivot() {
    let o = Vec2::new(100., 60.);
    let rot = Vec2::new(0.8, 0.6);
    for scale in [
        Vec2::new(2., 1.),
        Vec2::new(-2., 1.),
        Vec2::new(2., -1.),
        Vec2::new(-2., -1.),
        Vec2::splat(0.5),
    ] {
        let u = rot * 5. * scale;
        let v = rot.perp() * 5. * scale;
        let q = AffineQuad { origin: o, u, v };
        let close = |a: Vec2, b: Vec2| assert!((a - b).length() < 1e-5, "{a:?} vs {b:?}");
        for (p, local) in q.corners().into_iter().zip([
            Vec2::ZERO,
            Vec2::new(4., 3.),
            Vec2::new(-3., 4.),
            Vec2::new(1., 7.),
        ]) {
            close(p, o + local * scale);
        }
        if scale == Vec2::new(2., 1.) {
            assert!((u.dot(v) + 36.).abs() < 1e-5);
            assert_eq!(
                q.corners(),
                [
                    o,
                    Vec2::new(108., 63.),
                    Vec2::new(94., 64.),
                    Vec2::new(102., 67.)
                ]
            );
        }
        let pivot = Vec2::new(0.25, 0.8);
        let anchored = AffineQuad {
            origin: o - u * pivot.x - v * pivot.y,
            u,
            v,
        };
        close(anchored.origin + u * pivot.x + v * pivot.y, o);
        let flip = |q: AffineQuad| AffineQuad {
            origin: q.origin + q.u,
            u: -q.u,
            ..q
        };
        assert_eq!(flip(flip(q)), q);
    }
}

fn groups(world: &mut World) {
    let key = Assets::default().add(Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    });
    let list = world.resources.expect_mut::<DrawList>();
    let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
    for y in [2., 1., 1.] {
        list.sprite(Layer::WORLD, y, key, r, r);
        list.affine(
            Layer::WORLD,
            y,
            key,
            r,
            AffineQuad {
                origin: Vec2::new(y, 3.),
                u: Vec2::X,
                v: Vec2::Y,
            },
            Color::WHITE,
        );
    }
    list.circle(Layer::BACKGROUND, Vec2::ZERO, 2., Color::WHITE);
}

#[test]
fn sorted_snapshot_keeps_equal_depth_groups_contiguous() {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::splat(64.)))
        .add_system(Stage::Render, groups);
    let mut r = HeadlessRunner::new(app);
    r.frame();
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<DrawList>()
        .clear();
    let cmds = r.last_draw_list();
    assert_eq!(
        cmds.iter().map(|c| c.seq).collect::<Vec<_>>(),
        [6, 2, 3, 4, 5, 0, 1]
    );
    for pair in cmds[1..].as_chunks::<2>().0.iter() {
        assert!(matches!(pair[0].kind, DrawKind::Sprite { .. }));
        let DrawKind::Affine { quad, .. } = pair[1].kind else {
            panic!()
        };
        assert_eq!(quad.origin.x, pair[0].sort_y);
    }
}
