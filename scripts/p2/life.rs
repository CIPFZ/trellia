//! 每轮等待外部 RSS 采样。设备释放另用原生窗口检查。
use super::*;
use trellia_assets::{AssetServer, Handle};
type Key = Handle<Image>;
#[derive(Default)]
struct Backend {
    ctx: egui::Context,
    cache: paint::TextureCache,
    writes: usize,
    frees: usize,
}
impl Backend {
    fn frame(&mut self, images: Option<&Assets<Image>>, keys: &[Key]) {
        let mut list = DrawList::default();
        let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        for &k in keys {
            list.sprite(Layer::WORLD, 0., k, rect, rect);
        }
        let mut out = self.ctx.run_ui(Default::default(), |ui| {
            let limit = TextureLimits {
                reported_max_side: Some(2048),
                effective_max_side: 2048,
            };
            let cmds = list.sorted();
            assert!(self.cache.prepare(ui.ctx(), cmds, images, limit).is_empty());
            let map = paint::Mapper {
                viewport: Viewport::new(Vec2::splat(128.)),
                pixels_per_point: 1.,
            };
            assert!(paint::paint(ui.painter(), cmds, map, &self.cache).is_empty());
        });
        self.writes += out
            .textures_delta
            .set
            .iter()
            .filter(|(id, _)| **id != egui::TextureId::default())
            .map(|(_, d)| d.len())
            .sum::<usize>();
        self.frees += out.textures_delta.free.len();
        out.textures_delta.clear();
    }
}
pub fn run(case: &str) {
    let server = AssetServer::with_root("assets");
    let mut b = Backend::default();
    let mut images = Assets::default();
    let mut decodes = 0;
    for i in 0..120 {
        let path = if case == "reuse" || case == "swap" {
            "sheet".to_owned()
        } else {
            format!("sheet{i}")
        };
        let k = if let Some(k) = images.handle_by_path(&path) {
            k
        } else {
            decodes += 1;
            let mut decoded = server.load_image("demo/walker.png").unwrap();
            // 路径不同的轮次也使用可区分的实际像素。
            if case != "reuse" {
                decoded.rgba[..4].copy_from_slice(&[i as u8, 0, 0, 255]);
            }
            images.add_with_path(&path, decoded)
        };
        if case == "swap" && i > 0 {
            decodes += 1;
            let mut next = server.load_image("demo/walker.png").unwrap();
            next.rgba[..4].copy_from_slice(&[i as u8, 0, 0, 255]);
            #[cfg(p2)]
            images.replace_images(vec![(k, next)], 2048).unwrap();
            #[cfg(not(p2))]
            {
                *images.get_mut(k).unwrap() = next;
            }
        }
        b.frame(Some(&images), &[k, k]);
        b.frame(Some(&images), &[]);
        b.frame(Some(&images), &[k]);
        let active = (
            images.len(),
            images.iter().map(|(_, x)| x.rgba.len()).sum::<usize>(),
            b.cache.requested.len(),
        );
        if case == "new" || case == "close" {
            images = Assets::default();
            b.frame(None, &[]);
        }
        let (writes, frees) = (b.writes, b.frees);
        if case == "close" {
            b = Backend::default();
        }
        if i >= 19 {
            let managed = b
                .ctx
                .tex_manager()
                .read()
                .allocated()
                .filter(|(id, _)| **id != egui::TextureId::default())
                .map(|(_, m)| m.retain_count)
                .sum::<usize>();
            println!(
                "{},{},{},{},{},{},{},{managed},{decodes},{writes},{frees}",
                i - 19,
                active.0,
                active.1,
                active.2,
                images.len(),
                images.iter().map(|(_, x)| x.rgba.len()).sum::<usize>(),
                b.cache.requested.len()
            );
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
        }
    }
}
