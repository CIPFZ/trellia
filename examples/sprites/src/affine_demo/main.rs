//! UC-20、21、24。仿射图片演示。1–4 选场景，0 自动，空格暂停。
//! --capture 在 target/affine-demo/ 保存固定姿态的原生帧缓冲。
#![forbid(unsafe_code)]
use std::io::Write;
use trellia::{egui, prelude::*};
mod art;

const SIZE: Vec2 = Vec2::new(960., 540.);
const INK: u32 = 0x101c30;
const MINT: u32 = 0x58e8c4;
const PAPER: u32 = 0xfff3d9;

struct Demo {
    sheet: Handle<Image>,
    scene: usize,
    t: f32,
    auto: bool,
    frozen: bool,
}
const POSES: [(usize, f32); 7] = [
    (0, 0.),
    (1, 0.),
    (1, 1.9),
    (2, 0.),
    (2, 0.08),
    (2, 2.49),
    (3, 0.),
];

struct Capture {
    pose: usize,
    wide: bool,
    frames: u32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    let mut images = Assets::default();
    let sheet = images.add(art::atlas());
    let capture = std::env::args().any(|a| a == "--capture");
    app.add_plugin(GfxPlugin::new(SIZE))
        .insert_resource(images)
        .insert_resource(Demo {
            sheet,
            scene: 0,
            t: 0.,
            auto: !capture,
            frozen: capture,
        })
        .add_system(Stage::Update, advance)
        .add_system(Stage::Render, draw);
    let wide = std::env::args().any(|a| a == "--wide");
    if capture {
        std::fs::create_dir_all("target/affine-demo")?;
        app.insert_resource(Capture {
            frames: 0,
            pose: 0,
            wide,
        });
        trellia::scene::add_ui_hook(&mut app, save_frame);
    }
    trellia::run_egui(
        app,
        trellia::RunConfig {
            title: "Trellia  /  Affine studio".into(),
            logical_size: SIZE,
            initial_window_px: if wide { (1080, 480) } else { (960, 600) },
            ..Default::default()
        },
    )?;
    Ok(())
}

fn save_frame(w: &mut World, ctx: &egui::Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    let c = w.resources.expect_mut::<Capture>();
    let frames = &mut c.frames;
    if c.wide && c.pose == 0 && *frames == 0 {
        ctx.set_pixels_per_point(2.0);
    }
    *frames += 1;
    if *frames == 4 {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }
    let image = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    if let Some(image) = image {
        *frames = 0;
        let mode = if c.wide { "wide" } else { "normal" };
        c.pose += 1;
        let path = format!("target/affine-demo/{mode}-{}.ppm", c.pose);
        let write = || -> std::io::Result<()> {
            let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
            writeln!(file, "P6\n{} {}\n255", image.width(), image.height())?;
            for pixel in &image.pixels {
                file.write_all(&pixel.to_array()[..3])?;
            }
            file.flush()
        };
        if let Err(e) = write() {
            eprintln!("{path}: {e}");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        eprintln!(
            "{path} {:?} pixels_per_point={}",
            image.size,
            ctx.pixels_per_point()
        );
        if let Some(&(scene, t)) = POSES.get(c.pose) {
            let d = w.resources.expect_mut::<Demo>();
            d.scene = scene;
            d.t = t;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    } else if *frames > 180 {
        eprintln!("截图超时");
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn advance(w: &mut World) {
    if w.resources.contains::<Capture>() {
        return;
    }
    let dt = w.resources.expect::<Time>().real_dt;
    let input = w.resources.expect::<Input>();
    let keys = [
        Key::Digit1,
        Key::Digit2,
        Key::Digit3,
        Key::Digit4,
        Key::Digit0,
        Key::Space,
    ]
    .map(|key| input.key_just_pressed(key));
    let d = w.resources.expect_mut::<Demo>();
    if let Some(i) = keys[..4].iter().position(|v| *v) {
        d.scene = i;
        d.auto = false;
        d.t = 0.;
    }
    if keys[4] {
        d.auto = true;
    }
    if keys[5] {
        d.frozen = !d.frozen;
    }
    if !d.frozen {
        d.t += dt;
    }
    if d.auto && d.t >= 6. {
        d.t -= 6.;
        d.scene = (d.scene + 1) % 4;
    }
}

fn tile(i: u32) -> Rect {
    Rect::from_min_size(Vec2::new(i as f32 * 64., 0.), Vec2::splat(64.))
}

fn anchored(p: Vec2, pivot: Vec2, u: Vec2, v: Vec2) -> AffineQuad {
    AffineQuad {
        origin: p - u * pivot.x - v * pivot.y,
        u,
        v,
    }
}

fn basics(l: &mut DrawList, k: Handle<Image>, t: f32) {
    let labels = [
        "Sprite",
        "Rotate",
        "Offset pivot",
        "Mirror X",
        "Mirror Y",
        "Stretch",
        "Shear",
        "Tint + alpha",
    ];
    for (i, label) in labels.iter().enumerate() {
        let p = Vec2::new(150. + 220. * (i % 4) as f32, 170. + 198. * (i / 4) as f32);
        l.rect(
            Layer::BACKGROUND,
            Rect::from_center_size(p + Vec2::Y * 12., Vec2::new(206., 181.)),
            Color::from_hex(0x20334c),
        );
        let size = Vec2::splat(114.);
        let rot = Vec2::from_angle(0.5 + t);
        let (u, v) = match i {
            1 | 2 => (rot, rot.perp()),
            3 => (-Vec2::X, Vec2::Y),
            4 => (Vec2::X, -Vec2::Y),
            5 => (Vec2::X * 1.6, Vec2::Y * 0.75),
            6 => (Vec2::new(1., 0.25), Vec2::new(-0.6, 1.)),
            _ => (Vec2::X, Vec2::Y),
        };
        let pivot = if i == 2 {
            Vec2::new(0.22, 0.6)
        } else {
            Vec2::splat(0.5)
        };
        let tint = if i == 7 {
            Color::from_hex(0x89deff).with_alpha(0.55 + 0.4 * t.sin())
        } else {
            Color::WHITE
        };
        if i == 0 {
            l.sprite(
                Layer::WORLD,
                0.,
                k,
                tile(0),
                Rect::from_center_size(p, size),
            );
        } else {
            let edge = if i == 2 { 88. } else { size.x };
            l.affine(
                Layer::WORLD,
                0.,
                k,
                tile(0),
                anchored(p, pivot, u * edge, v * edge),
                tint,
            );
        }
        if i == 2 {
            l.circle(Layer::OVERLAY, p, 4., Color::from_hex(0xff3974));
        }
        l.text_aligned(
            Layer::OVERLAY,
            p + Vec2::Y * 69.,
            *label,
            16.,
            Color::from_hex(PAPER),
            TextAlign::Center,
        );
    }
}

// 只为演示直接计算肩、肘和腕。接点跟随几何，遮挡由提交顺序选择。
fn robot(l: &mut DrawList, k: Handle<Image>, root: Vec2, scale: Vec2, t: f32, tint: Color) {
    let part = |l: &mut DrawList, i, p, pivot, angle, size| {
        let axis = Vec2::from_angle(angle);
        l.affine(
            Layer::WORLD,
            root.y,
            k,
            tile(i),
            anchored(p, pivot, axis * scale * size, axis.perp() * scale * size),
            tint,
        );
    };
    let shoulder = root + Vec2::new(28., -80.) * scale;
    let elbow = shoulder + Vec2::new(43., 25.) * scale;
    let angle = -1.45 + 0.95 * (t * 2.).sin();
    let wrist = elbow + Vec2::from_angle(angle) * scale * 58.;
    let arm = |l: &mut DrawList| {
        let start = Vec2::new(12. / 64., 0.5);
        part(
            l,
            2,
            shoulder,
            start,
            25f32.atan2(43.),
            43f32.hypot(25.) * 1.6,
        );
        part(l, 2, elbow, start, angle, 58. * 1.6);
        part(
            l,
            3,
            wrist,
            Vec2::new(35. / 64., 43. / 64.),
            angle + 1.57 + 0.4 * (t * 6.).sin(),
            74.,
        );
    };
    let front = (t * 2.).cos() >= 0.;
    if !front {
        arm(l);
    }
    part(l, 1, root, Vec2::new(0.5, 0.95), 0., 141.);
    let badge = root + Vec2::new(9., -66.) * scale;
    l.sprite(
        Layer::WORLD,
        root.y,
        k,
        tile(4),
        Rect::from_center_size(badge, scale.abs() * 25.),
    )
    .tint(tint);
    part(
        l,
        0,
        root - Vec2::Y * scale.y * 112.,
        Vec2::new(0.5, 0.85),
        0.14 * (t * 3.).sin(),
        157.,
    );
    if front {
        arm(l);
    }
}

fn draw(w: &mut World) {
    let d = w.resources.expect::<Demo>();
    let (scene, t, k) = (d.scene, d.t, d.sheet);
    let l = w.resources.expect_mut::<DrawList>();
    let mint = Color::from_hex(MINT);
    let paper = Color::from_hex(PAPER);
    l.rect(
        Layer::BACKGROUND,
        Rect::from_min_size(Vec2::ZERO, SIZE),
        Color::from_hex(INK),
    );
    let title = [
        "Transform atlas",
        "Elbow and wrist",
        "Crossing paths",
        "Portrait layers",
    ][scene];
    l.text(
        Layer::OVERLAY,
        Vec2::new(42., 24.),
        format!("0{}   /   {title}", scene + 1),
        26.,
        paper,
    );
    l.text(
        Layer::OVERLAY,
        Vec2::new(713., 31.),
        "TRELLIA    /    AFFINE",
        16.,
        mint,
    );
    if scene != 0 {
        l.circle(
            Layer::BACKGROUND,
            Vec2::new(480., 292.),
            190.,
            Color::from_hex(0x1a3049),
        );
        l.rect(
            Layer::BACKGROUND,
            Rect::from_min_size(Vec2::new(0., 421.), Vec2::new(960., 2.)),
            mint,
        );
    }
    match scene {
        0 => basics(l, k, t),
        1 => {
            robot(
                l,
                k,
                Vec2::new(435., 422.),
                Vec2::new(1.58, 1.36),
                t,
                Color::WHITE,
            );
            let label = if (t * 2.).cos() >= 0. {
                "Arm   /   front"
            } else {
                "Arm   /   behind"
            };
            l.text(Layer::OVERLAY, Vec2::new(65., 267.), label, 18., mint);
        }
        2 => {
            let x = 245. * (t * 1.3).sin();
            let y = 32. * (t * 1.3).sin();
            robot(
                l,
                k,
                Vec2::new(433. + x, 411. + y),
                Vec2::splat(1.21),
                t,
                Color::WHITE,
            );
            robot(
                l,
                k,
                Vec2::new(527. - x, 411. - y),
                Vec2::new(-1.21, 1.21),
                t + 1.7,
                Color::from_hex(0x71bcff),
            );
        }
        _ => {
            robot(
                l,
                k,
                Vec2::new(574., 590.),
                Vec2::new(2.35, 2.16),
                t,
                Color::WHITE.with_alpha(0.76),
            );
            l.rect(
                Layer::OVERLAY,
                Rect::from_min_size(Vec2::new(42., 352.), Vec2::new(876., 121.)),
                Color::from_hex(0x263f5c).with_alpha(0.86),
            );
            l.text(
                Layer::OVERLAY,
                Vec2::new(72., 371.),
                "PIP    /    Station 04",
                16.,
                mint,
            );
            l.text(
                Layer::OVERLAY,
                Vec2::new(72., 406.),
                "Did you see the lights beyond the ridge?",
                25.,
                paper,
            );
        }
    }
    l.rect(
        Layer::OVERLAY,
        Rect::from_min_size(Vec2::new(0., 489.), Vec2::new(960., 51.)),
        Color::from_hex(INK),
    );
    l.text(
        Layer::OVERLAY,
        Vec2::new(42., 502.),
        "1 - 4    Scenes           0    Auto cycle           Space    Pause / resume",
        16.,
        mint,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_follows_wrist_and_elbow_when_order_changes() {
        let mut images = Assets::default();
        let k = images.add(art::atlas());
        for scale in [Vec2::new(1.5, 0.7), Vec2::new(-1.2, 1.2)] {
            for t in [0., 0.5, 1.6, 2.7] {
                let mut list = DrawList::default();
                let root = Vec2::new(400., 411.);
                robot(&mut list, k, root, scale, t, Color::WHITE);
                let cmds = list.sorted();
                let mut parts = cmds.iter().filter_map(|c| match c.kind {
                    DrawKind::Affine { quad, src_px, .. } if src_px.min.x >= 128. => Some(quad),
                    _ => None,
                });
                let [arm, forearm, hand] = std::array::from_fn(|_| parts.next().unwrap());
                let at =
                    |q: AffineQuad, x: f32, y: f32| q.origin + q.u * (x / 64.) + q.v * (y / 64.);
                let close = |a: Vec2, b: Vec2| assert!((a - b).length() < 1e-4);
                close(at(arm, 12., 32.), root + Vec2::new(28., -80.) * scale);
                close(at(arm, 52., 32.), at(forearm, 12., 32.));
                close(at(forearm, 52., 32.), at(hand, 35., 43.));
                assert_eq!(
                    matches!(cmds[1].kind, DrawKind::Sprite { .. }),
                    (t * 2.).cos() >= 0.
                );
            }
        }
    }

    #[test]
    fn all_capture_poses_are_observable_before_ui() {
        let mut app = App::new();
        let mut images = Assets::default();
        let sheet = images.add(art::atlas());
        app.add_plugin(GfxPlugin::new(SIZE))
            .insert_resource(images)
            .add_system(Stage::Render, draw);
        let mut runner = HeadlessRunner::new(app);
        for (scene, t) in POSES {
            runner.app_mut().insert_resource(Demo {
                sheet,
                scene,
                t,
                auto: false,
                frozen: true,
            });
            runner.frame();
            let cmds = runner.last_draw_list();
            let parts = cmds
                .iter()
                .filter(|c| matches!(c.kind, DrawKind::Affine { .. }))
                .count();
            assert_eq!(parts, [7, 5, 10, 5][scene]);
            if scene == 2 {
                let ys: Vec<_> = cmds
                    .iter()
                    .filter(|c| c.layer == Layer::WORLD)
                    .map(|c| c.sort_y)
                    .collect();
                assert_eq!(ys.len(), 12);
                assert!(ys[..6].iter().all(|&y| y == ys[0]));
                assert!(ys[6..].iter().all(|&y| y == ys[6]));
                assert_eq!(ys[0] == ys[6], t == 0.);
            }
        }
    }
}
