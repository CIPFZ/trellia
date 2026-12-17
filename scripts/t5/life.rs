//! Standalone P2 host. Every output is consumed before preparing the next frame.
use super::*;
use trellia_assets::{AssetServer, Handle};
type Key = Handle<Image>;
const NAMES: [&str; 6] = [
    "body",
    "forearm",
    "open",
    "fist",
    "eyes-open",
    "eyes-closed",
];
const LIMIT: TextureLimits = TextureLimits {
    reported_max_side: Some(2048),
    effective_max_side: 2048,
};

struct Group {
    images: Assets<Image>,
    keys: Vec<Key>,
    bytes: usize,
    asset: String,
}

fn load(name: &str) -> Group {
    let server = AssetServer::with_root(name);
    let mut images = Assets::default();
    let mut keys = Vec::new();
    let mut bytes = 0;
    let paths: Vec<_> = if name == "full" {
        (1..=8).map(|i| format!("{i}.png")).collect()
    } else {
        NAMES.iter().map(|n| format!("images/{n}.png")).collect()
    };
    for path in paths {
        let image = server.load_image(&path).unwrap();
        bytes += image.rgba.len();
        keys.push(images.add_with_path(&path, image));
    }
    Group {
        images,
        keys,
        bytes,
        asset: name.to_owned(),
    }
}

#[derive(Default)]
struct Host {
    ctx: egui::Context,
    cache: paint::TextureCache,
    seq: u64,
    generation: usize,
    revision: usize,
    sets: usize,
    frees: usize,
    peak: usize,
}

impl Host {
    fn frame(&mut self, group: Option<&Group>, live: usize, expected: usize) {
        self.seq += 1;
        let window = self.generation;
        let revision = self.revision;
        let asset = group.map_or("none", |g| g.asset.as_str());
        let mut list = DrawList::default();
        let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        if let Some(g) = group {
            for &key in &g.keys {
                list.sprite(Layer::WORLD, 0., key, rect, rect);
            }
        }
        let cmds = list.sorted();
        let out = self.ctx.run_ui(Default::default(), |ui| {
            assert!(
                self.cache
                    .prepare(ui.ctx(), cmds, group.map(|g| &g.images), LIMIT)
                    .is_empty()
            );
            let map = paint::Mapper {
                viewport: Viewport::new(Vec2::splat(128.)),
                pixels_per_point: 1.,
            };
            assert!(paint::paint(ui.painter(), cmds, map, &self.cache).is_empty());
        });
        let mut upload = 0;
        let mut count = 0;
        for (&id, deltas) in &out.textures_delta.set {
            if id == egui::TextureId::default() {
                continue;
            }
            let g = group.unwrap();
            let key = *g
                .keys
                .iter()
                .find(|k| self.cache.requested[k].texture.id() == id)
                .unwrap();
            let img = g.images.get(key).unwrap();
            for d in deltas {
                let egui::ImageData::Color(p) = &d.image;
                assert_eq!(p.size, [img.width as usize, img.height as usize]);
                if key == g.keys[2] && g.keys.len() == 6 {
                    let pos = 34 * p.size[0] + 34;
                    assert_eq!(p.pixels[pos].to_array(), img.rgba[pos * 4..pos * 4 + 4]);
                }
                upload += p.pixels.len() * 4;
                count += 1;
            }
        }
        assert_eq!(count, expected);
        self.sets += count;
        self.frees += out.textures_delta.free.len();
        self.peak = self.peak.max(live + upload);
        let ids: Vec<_> = group
            .into_iter()
            .flat_map(|g| &g.keys)
            .map(|key| self.cache.requested[key].texture.id())
            .collect();
        let manager = self.ctx.tex_manager();
        let manager = manager.read();
        let refs: usize = manager
            .allocated()
            .filter(|(id, _)| **id != egui::TextureId::default())
            .map(|(_, x)| x.retain_count)
            .sum();
        eprintln!(
            "window={window} revision={revision} request={} asset={asset} live={live} upload={upload} set={count} bindings={ids:?} free={:?} refs={refs} all={}",
            self.seq,
            out.textures_delta.free,
            manager.num_allocated()
        );
    }

    fn closed(&mut self, held: usize) {
        self.frame(None, 0, 0);
        assert!(self.cache.requested.is_empty());
        assert_eq!(self.ctx.tex_manager().read().num_allocated(), 1 + held);
        assert_eq!(self.sets, self.frees + held);
    }
}

pub fn run(_: &str) {
    let mut host = Host::default();
    // Negative control. The frame owner deliberately keeps the old binding alive.
    let a = load("A");
    host.frame(Some(&a), a.bytes, 6);
    let frame = host.cache.requested[&a.keys[2]].texture.clone();
    let id = frame.id();
    drop(a);
    host.closed(1);
    assert_eq!(
        host.ctx.tex_manager().read().meta(id).unwrap().retain_count,
        1
    );
    eprintln!("owner=frame id={id:?} refs=1");
    drop(frame);
    host.closed(0);
    assert!(host.ctx.tex_manager().read().meta(id).is_none());
    for case in ["swap", "resize", "aba", "reopen", "full"] {
        let mut host = Host::default();
        let size: usize = if case == "full" { 1 } else { 40 };
        for i in 0..size {
            if case == "reopen" {
                host = Host::default();
            }
            host.generation = if case == "reopen" { i + 1 } else { 1 };
            host.revision = i + 1;
            eprintln!("case={case} round={i}");
            let mut a = load(if case == "full" { "full" } else { "A" });
            host.frame(Some(&a), a.bytes, a.keys.len());
            let hand = a.keys[2];
            if case == "swap" {
                let img = AssetServer::with_root("B")
                    .load_image("images/open.png")
                    .unwrap();
                assert_ne!(img.rgba, a.images.get(hand).unwrap().rgba);
                let version = a.images.image_version(hand).unwrap().clone();
                assert!(LIMIT.check(Some(&a.images), hand).is_ok());
                a.images.replace_images(vec![(hand, img)], 2048).unwrap();
                assert_ne!(a.images.image_version(hand).unwrap(), &version);
                a.asset = "B".to_string();
                host.frame(Some(&a), a.bytes, 1);
            } else if case != "reopen" {
                let b = load(match case {
                    "resize" => "wide",
                    "full" => "full",
                    _ => "B",
                });
                assert_eq!(a.keys, b.keys);
                assert_ne!(a.images.image_version(hand), b.images.image_version(hand));
                if case == "resize" {
                    let strict = TextureLimits {
                        effective_max_side: 68,
                        ..LIMIT
                    };
                    assert!(strict.check(Some(&b.images), hand).is_err());
                    assert!(strict.check(Some(&a.images), hand).is_ok());
                }
                host.frame(Some(&b), a.bytes + b.bytes, b.keys.len());
                if case == "aba" {
                    host.frame(Some(&a), a.bytes + b.bytes, 6);
                }
                drop(b);
            }
            drop(a);
            let start = Instant::now();
            host.closed(0);
            let ns = start.elapsed().as_nanos();
            if case == "full" || i >= 20 {
                println!("{case} {i} {} {} {} {ns}", host.sets, host.frees, host.peak);
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
            }
        }
    }
}
