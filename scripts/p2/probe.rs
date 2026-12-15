//! macOS 离线对照。只编译 target 下的后端副本。
#![forbid(unsafe_code)]
mod life;
mod paint;

use std::{hint::black_box, mem::size_of, time::Instant};
use trellia_assets::{Assets, Image};
use trellia_core::Vec2;
pub use trellia_egui::{TextureIssue, TextureLimits, TextureStage};
use trellia_gfx::{Color, DrawCmd, DrawKind, DrawList, Layer, Rect, Viewport};
#[inline(never)]
fn mark(n: usize) {
    black_box(Vec::<u8>::with_capacity(black_box(n)));
}
fn main() {
    if let Some(case) = std::env::args()
        .nth(1)
        .and_then(|arg| arg.strip_prefix("life-").map(String::from))
    {
        return life::run(&case);
    }
    let alloc = std::env::args().any(|s| s == "measure");
    let long = std::env::args().any(|s| s == "long");
    eprintln!(
        "kind={} cmd={} list={} cache={} requested={} table={} handle={}",
        size_of::<DrawKind>(),
        size_of::<DrawCmd>(),
        size_of::<DrawList>(),
        size_of::<paint::TextureCache>(),
        size_of::<paint::Requested>(),
        size_of::<Assets<Image>>(),
        size_of::<trellia_assets::Handle<Image>>()
    );

    let mut peak = DrawList::default();
    for n in std::iter::once(32768).chain(std::iter::repeat_n(65, 128)) {
        peak.clear();
        for _ in 0..n {
            peak.circle(Layer::WORLD, Vec2::ZERO, 2., Color::WHITE);
        }
        black_box(peak.sorted());
        if n > 65 {
            eprint!("peak={} ", peak.capacity());
        }
    }
    eprintln!("small={}", peak.capacity());
    for case in [
        "actors", "same", "switch", "mixed", "group", "ordered", "reverse", "random",
    ] {
        for n in [0usize, 1, 65, 1000, 2000] {
            if long && case != "actors" || case == "actors" && n != 2000 {
                continue;
            }
            if cfg!(focus) && (case != "mixed" || n != 2000) {
                continue;
            }
            let frames = if cfg!(focus) { 10000 } else { 1000 };
            let ctx = egui::Context::default();
            let mut cache = paint::TextureCache::default();
            let mut images = Assets::default();
            let keys = [0, 1].map(|v| {
                images.add(Image {
                    width: 32,
                    height: 32,
                    rgba: vec![255 - v; 4096],
                })
            });
            let mut list = DrawList::default();
            let mut snap = Vec::new();
            let map = paint::Mapper {
                viewport: Viewport::new(Vec2::new(1280., 720.)),
                pixels_per_point: 1.,
            };
            let limits = TextureLimits {
                reported_max_side: Some(4096),
                effective_max_side: 4096,
            };

            let mut samples = vec![Vec::with_capacity(frames); 5];
            let mut hist = vec![0u64; 100_001];
            let mut step = 0;
            let mut start = Instant::now();
            let mut total = 0;
            let mut second = 1;
            let warm = 64usize;
            loop {
                if step == warm {
                    start = Instant::now();
                }
                let mut d = [0u64; 5];
                let sample = step >= warm;
                let trace = alloc && sample;

                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280., 720.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        if trace {
                            mark(131071)
                        }
                        let t = Instant::now();
                        let mut seed = 42u32;
                        list.clear();
                        for i in 0..n {
                            let key = keys[if case == "switch" { i % 2 } else { 0 }];
                            let src = Rect::from_min_size(Vec2::splat(4.), Vec2::splat(24.));
                            let p = Vec2::new((i % 40 * 30) as f32, (i / 40 * 26) as f32);

                            let y = match case {
                                "actors" => ((i / 20 * 17) % 31) as f32,
                                "group" => ((i / 10 * 17) % 31) as f32,
                                "reverse" => (n - i) as f32,
                                "random" => {
                                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                                    seed as f32
                                }
                                "ordered" => i as f32,
                                _ => 0.,
                            };
                            let tint = Color::rgba(0.25, 0.5, 0.75, 0.5);
                            if case == "mixed" && i == n / 2 {
                                list.rect(Layer::WORLD, src, Color::BLACK);
                                list.text(Layer::WORLD, p, "test", 14., Color::WHITE);
                            }

                            if case == "actors" || (case == "mixed" && i % 2 == 1) {
                                list.affine(
                                    Layer::WORLD,
                                    y,
                                    key,
                                    src,
                                    trellia_gfx::AffineQuad {
                                        origin: p,
                                        u: Vec2::new(24., 3.),
                                        v: Vec2::new(-2., 24.),
                                    },
                                    tint,
                                );
                                continue;
                            }
                            list.sprite(
                                Layer::WORLD,
                                y,
                                key,
                                src,
                                Rect::from_min_size(p, src.size()),
                            )
                            .tint(tint)
                            .flip_x(i % 2 == 1);
                        }

                        black_box(&list);
                        let a = Instant::now();
                        if trace {
                            mark(131069)
                        }
                        let cmds = black_box(list.sorted());
                        let b = Instant::now();
                        if trace {
                            mark(131063)
                        }
                        assert!(cache.prepare(&ctx, cmds, Some(&images), limits).is_empty());
                        black_box(paint::paint(ui.painter(), cmds, map, &cache));
                        let c = Instant::now();
                        if trace {
                            mark(131059)
                        }
                        snap.clear();
                        snap.extend_from_slice(cmds);
                        black_box(&snap);
                        let end = Instant::now();
                        if trace {
                            mark(131057)
                        }
                        d = [a - t, b - a, b - t, end - c, c - t].map(|x| x.as_nanos() as u64);
                    },
                );
                if sample {
                    assert!(
                        out.textures_delta
                            .set
                            .keys()
                            .all(|id| *id == egui::TextureId::default())
                    );
                    if long {
                        total += d[4];
                        hist[(d[4] / 10).min(100000) as usize] += 1;
                    } else {
                        for (v, x) in samples.iter_mut().zip(d) {
                            v.push(x)
                        }
                    }
                }
                out.textures_delta.clear();
                step += 1;
                if long {
                    if step > warm && start.elapsed().as_secs() >= second {
                        println!("{second}");
                        second += 1;
                    }
                    if second > 60 {
                        break;
                    }
                } else if step == warm + if alloc { 3 } else { frames } {
                    break;
                }
            }
            if long {
                let q = [50, 95, 99].map(|p| {
                    let mut k = 0;
                    hist.iter()
                        .position(|v| {
                            k += v;
                            k * 100 >= (step - warm) as u64 * p
                        })
                        .unwrap()
                        * 10
                });
                eprintln!(
                    "frames={} ns={q:?} total_ns={total} cap={} bindings={} assets={} bytes={}",
                    step - warm,
                    list.capacity(),
                    cache.requested.len(),
                    images.len(),
                    images.iter().map(|(_, v)| v.rgba.len()).sum::<usize>()
                );
                return;
            }
            for (stage, v) in ["push", "sort", "both", "copy", "draw"]
                .into_iter()
                .zip(&mut samples)
            {
                v.sort_unstable();
                let [a, b, c] = [50, 95, 99].map(|p: usize| v[(v.len() * p - 1) / 100]);
                eprintln!(
                    "{case},{n},{stage},{},{a},{b},{c},{}",
                    list.capacity(),
                    v.iter().sum::<u64>()
                );
            }
        }
    }
}
