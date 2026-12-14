//! 固定推进次数后读取原生帧缓冲。跳过窗口启动时长及多遍 UI 布局。
use super::*;
use std::io::Write;
pub(super) struct Capture {
    index: u32,
    frames: u32,
}

pub(super) fn enable(app: &mut App) -> std::io::Result<()> {
    std::fs::create_dir_all("target/character-demo")?;
    app.insert_resource(Capture {
        index: 0,
        frames: 0,
    });
    let d = app.world_mut().resources.expect_mut::<Duo>();
    for a in &mut d.actors {
        a.tick(3600);
    }
    trellia::scene::add_ui_hook(app, save);
    Ok(())
}

fn save(w: &mut World, ctx: &egui::Context) {
    if ctx.current_pass_index() != 0 {
        return;
    }
    let c = w.resources.expect_mut::<Capture>();
    c.frames += 1;
    if c.frames == 4 {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }
    let image = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    if let Some(image) = image {
        c.frames = 0;
        c.index += 1;
        let path = format!("target/character-demo/{}.ppm", c.index);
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
        eprintln!("{path} {:?}", image.size);
        let index = c.index;
        let d = w.resources.expect_mut::<Duo>();
        match index {
            1 => {
                d.actors[0].back = true;
                d.actors[0].player.set_order(Some(&rig::BACK)).unwrap();
            }
            2 => {
                d.actors[0].mirror = true;
                d.actors[0].player.paused = true;
                d.actors[1].tick(3600);
                d.active = 1;
            }
            _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    } else if c.frames > 180 {
        eprintln!("截图超时");
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
