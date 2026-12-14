//! macOS 离线对照。只编译 target 下的后端副本。
#![forbid(unsafe_code)]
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
    let alloc = std::env::args().any(|s| s == "measure");
    let sprites_only = std::env::args().any(|s| s == "sprites");
    eprintln!(
        "kind={} cmd={} list={} cache={}",
        size_of::<DrawKind>(),
        size_of::<DrawCmd>(),
        size_of::<DrawList>(),
        size_of::<paint::TextureCache>()
    );
    for mode in ["sprite", "affine", "mixed"] {
        if (!cfg!(g1) || sprites_only) && mode != "sprite" {
            continue;
        }
        for case in ["same", "switch", "break", "group"] {
            for n in [1usize, 65, 1000] {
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
                let mut times = Vec::new();
                let mut copies = Vec::new();
                let mut cold = 0;
                let mut counts = [0; 3];
                let warm = 64;
                let frames = if alloc { 3 } else { 1000 };
                for step in 0..warm + frames {
                    let sample = step >= warm;
                    let trace = alloc && sample;
                    let mut dt = 0;
                    let out = ctx.run_ui(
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
                            let start = Instant::now();
                            list.clear();
                            for i in 0..n {
                                let key = keys[if case == "switch" { i % 2 } else { 0 }];
                                let src = Rect::from_min_size(Vec2::splat(4.), Vec2::splat(24.));
                                let p = Vec2::new((i % 40 * 30) as f32, (i / 40 * 26) as f32);
                                let y = if case == "group" {
                                    ((i / 10 * 17) % 31) as f32
                                } else {
                                    0.
                                };
                                let tint = Color::rgba(0.25, 0.5, 0.75, 0.5);
                                if case == "break" && i == n / 2 {
                                    list.rect(Layer::WORLD, src, Color::BLACK);
                                    list.text(Layer::WORLD, p, "test", 14., Color::WHITE);
                                }
                                #[cfg(g1)]
                                if mode == "affine" || (mode == "mixed" && i % 2 == 1) {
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
                            let cmds = list.sorted();
                            assert!(cache.prepare(&ctx, cmds, Some(&images), limits).is_empty());
                            let _ = paint::paint(ui.painter(), cmds, map, &cache);
                            dt = start.elapsed().as_nanos();
                            if trace {
                                mark(131069)
                            }
                        },
                    );
                    let requests = out
                        .textures_delta
                        .set
                        .keys()
                        .filter(|id| **id != egui::TextureId::default())
                        .count();
                    if !sample {
                        cold += requests;
                        snap.clear();
                        snap.extend_from_slice(list.sorted());
                        continue;
                    }
                    assert_eq!(requests, 0);
                    counts = [0; 3];
                    for shape in &out.shapes {
                        if let egui::Shape::Mesh(m) = &shape.shape {
                            counts[0] += 1;
                            counts[1] += m.vertices.len();
                            counts[2] += m.indices.len();
                        }
                    }
                    assert_eq!((counts[1], counts[2]), (4 * n, 6 * n));
                    let sorted = list.sorted();
                    if trace {
                        mark(131063)
                    }
                    let start = Instant::now();
                    snap.clear();
                    snap.extend_from_slice(black_box(sorted));
                    black_box(&snap);
                    let copy = start.elapsed().as_nanos();
                    if trace {
                        mark(131059)
                    }
                    times.push(dt);
                    copies.push(copy);
                }
                times.sort_unstable();
                copies.sort_unstable();
                let q = |v: &[u128], p| v[(frames * p - 1) / 100];
                eprintln!(
                    "{mode},{case},{n},{},{},{},{},{},{cold},{},{},{},{},{},{},{}",
                    list.len(),
                    list.capacity(),
                    counts[0],
                    counts[1],
                    counts[2],
                    q(&times, 50usize),
                    q(&times, 95),
                    q(&times, 99),
                    q(&copies, 50),
                    q(&copies, 95),
                    q(&copies, 99),
                    times.iter().sum::<u128>() * 1000 / frames as u128
                );
            }
        }
    }
}
