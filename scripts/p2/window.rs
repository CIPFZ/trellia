//! 在实际 Glow 后端读取两个图块中心的像素，保存 PPM 供对照。
#![forbid(unsafe_code)]
use std::io::Write;
use trellia_assets::{Assets, Handle, Image};
use trellia_core::{App, Stage, Vec2, World};
use trellia_gfx::{AffineQuad, Color, DrawList, GfxPlugin, Layer, Rect};

const SIZE: Vec2 = Vec2::new(640., 320.);
const COLORS: [egui::Color32; 5] = [
    egui::Color32::RED,
    egui::Color32::BLUE,
    egui::Color32::RED,
    egui::Color32::GREEN,
    egui::Color32::BLUE,
];
struct Step {
    index: usize,
    frames: usize,
    key: Handle<Image>,
}
fn solid(index: usize) -> Image {
    let width = if index == 4 { 2 } else { 1 };
    Image {
        width,
        height: 1,
        rgba: COLORS[index].to_array().repeat(width as usize),
    }
}
fn draw(w: &mut World) {
    let k = w.resources.expect::<Step>().key;
    let l = w.resources.expect_mut::<DrawList>();
    let src = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
    l.sprite(
        Layer::WORLD,
        0.,
        k,
        src,
        Rect::from_min_size(Vec2::splat(80.), Vec2::splat(160.)),
    );
    l.affine(
        Layer::WORLD,
        0.,
        k,
        src,
        AffineQuad {
            origin: Vec2::new(420., 60.),
            u: Vec2::new(160., 40.),
            v: Vec2::new(-40., 160.),
        },
        Color::WHITE,
    );
}
fn read(w: &mut World, ctx: &egui::Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    let s = w.resources.expect_mut::<Step>();
    if s.index == COLORS.len() {
        return;
    }
    ctx.request_repaint();
    s.frames += 1;
    if s.frames == 12 {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }
    assert!(s.frames < 240, "未收到帧缓冲");
    let Some(img) = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    }) else {
        return;
    };
    let i = s.index;
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(format!("target/p2/frame-{i}.ppm")).unwrap());
    writeln!(file, "P6\n{} {}\n255", img.width(), img.height()).unwrap();
    for pixel in &img.pixels {
        file.write_all(&pixel.to_array()[..3]).unwrap();
    }
    file.flush().unwrap();
    for x in [1, 3] {
        assert_eq!(img[(img.width() * x / 4, img.height() / 2)], COLORS[i]);
    }
    println!("frame {i} {:?} ok", COLORS[i]);
    s.index += 1;
    s.frames = 0;
    let step = s.index;
    let key = s.key;
    if step == COLORS.len() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        return;
    }
    let table = w.resources.expect_mut::<Assets<Image>>();
    if step < 3 {
        table
            .replace_images(vec![(key, solid(step))], ctx.input(|i| i.max_texture_side))
            .unwrap();
    } else {
        let mut next = Assets::default();
        let new_key = next.add_with_path("tile", solid(step));
        *table = next;
        w.resources.expect_mut::<Step>().key = new_key;
    }
}
fn main() -> anyhow::Result<()> {
    std::fs::create_dir_all("target/p2")?;
    let mut app = App::new();
    let mut table = Assets::default();
    let key = table.add_with_path("tile", solid(0));
    app.add_plugin(GfxPlugin::new(SIZE))
        .insert_resource(table)
        .insert_resource(Step {
            index: 0,
            frames: 0,
            key,
        })
        .add_system(Stage::Render, draw);
    trellia_scene::add_ui_hook(&mut app, read);
    trellia_egui::run(
        app,
        trellia_egui::RunConfig {
            title: "Trellia P2".into(),
            logical_size: SIZE,
            initial_window_px: (640, 320),
            ..Default::default()
        },
    )
}
