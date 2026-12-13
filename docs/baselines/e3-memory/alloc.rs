//! 独立进程。标准输出留给链接观察器，标签走标准错误。
use super::*;
use std::hint::black_box;
use trellia_audio::{AudioPlugin, AudioRequest};
use trellia_core::{FrameInput, Key, Time, World};
use trellia_gfx::{Color, DrawCmd, DrawKind, GfxPlugin, Layer, Rect};
use trellia_headless::HeadlessRunner;
use trellia_scene::{EguiInput, Scene, ScenePlugin, SceneStack, add_ui_hook, run_ui_hooks};

#[inline(never)]
fn marker(n: usize) {
    black_box(Vec::<u8>::with_capacity(black_box(n)));
}

fn sample(label: &str, index: usize, f: impl FnOnce()) {
    eprintln!("{label},{index}");
    marker(131071);
    f();
    marker(131069);
}

fn repeat(label: &str, mut f: impl FnMut()) {
    for _ in 0..16 {
        f();
    }
    for i in 1..=100 {
        sample(label, i, &mut f);
    }
}

fn step(r: &mut HeadlessRunner, case: &str, i: usize) {
    match (case, i) {
        ("battle", 1) => r.click(lane_demo::cell_click_pos(0)),
        ("battle", 400) => r.click(lane_demo::cell_click_pos(1)),
        _ => assert!(!r.frame().exit_requested),
    }
}

fn full(case: &str) {
    let mut r = HeadlessRunner::new(if case == "sprites" {
        sprites::build_app(1000)
    } else {
        lane_demo::build_app(42)
    });
    if case == "paused" {
        for i in 1..=600 {
            step(&mut r, "battle", i);
        }
        r.press_key(Key::Escape);
    }
    let mut copy = Vec::new();
    let (mut commands, mut strings, mut bytes) = (0, 0, 0);
    for i in 1..=2400 {
        if i <= 600 {
            step(&mut r, case, i);
        } else {
            sample("frame", i, || step(&mut r, case, i));
        }
        let list = r.app_mut().world_mut().resources.expect_mut::<DrawList>();
        if i <= 600 {
            copy.clear();
            copy.extend_from_slice(list.sorted());
            continue;
        }
        sample("resort", i, || {
            black_box(list.sorted());
        });
        let sorted = list.sorted();
        sample("copy", i, || {
            copy.clear();
            copy.extend_from_slice(black_box(sorted));
            black_box(&copy);
        });
        let delivered = r.last_draw_list();
        assert_eq!(delivered.len(), copy.len());
        commands += delivered.len();
        for (a, b) in delivered.iter().zip(&copy) {
            assert_eq!((a.seq, a.layer, a.sort_y), (b.seq, b.layer, b.sort_y));
            match (&a.kind, &b.kind) {
                (DrawKind::Text { text: x, .. }, DrawKind::Text { text: y, .. }) => {
                    assert_eq!(x, y);
                    if !x.is_empty() {
                        strings += 1;
                        bytes += x.len();
                    }
                }
                (x, y) => assert_eq!(std::mem::discriminant(x), std::mem::discriminant(y)),
            }
        }
        // 直接观察两份仍活着的缓冲。地址仅用于验证独立性，绝不用于统计分配。
        let source = r
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<DrawList>()
            .sorted()
            .iter()
            .filter_map(|c| {
                if let DrawKind::Text { text, .. } = &c.kind {
                    (!text.is_empty()).then_some((c.seq, text.as_ptr()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let mut actual = delivered_text(&r);
        for (seq, p) in source {
            let (s, q) = actual.next().unwrap();
            assert_eq!(seq, s);
            assert_ne!(p, q);
        }
        assert!(actual.next().is_none());
    }
    let n = r.last_draw_list().len();
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<DrawList>()
        .clear();
    assert_eq!(r.last_draw_list().len(), n);
    assert_eq!(
        r.app().world().resources.expect::<Time>().fixed_tick,
        if case == "paused" { 601 } else { 2400 }
    );
    eprintln!("#totals,{commands},{strings},{bytes},{n}");
}

fn delivered_text(r: &HeadlessRunner) -> impl Iterator<Item = (u32, *const u8)> + '_ {
    r.last_draw_list().iter().filter_map(|c| {
        if let DrawKind::Text { text, .. } = &c.kind {
            (!text.is_empty()).then_some((c.seq, text.as_ptr()))
        } else {
            None
        }
    })
}

struct Empty;
impl Scene for Empty {
    fn name(&self) -> &'static str {
        "empty"
    }
}
struct Silent;
impl AudioBackend for Silent {
    fn handle(&mut self, req: AudioRequest, _: &Assets<AudioClip>) {
        black_box(req);
    }
}
fn input(ticks: u32) -> FrameInput {
    FrameInput {
        real_dt: Time::FIXED_DT * ticks as f32,
        ..Default::default()
    }
}

fn micro() {
    repeat("empty", || {});
    repeat("raw_default", || {
        black_box(egui::RawInput::default());
    });
    let ctx = egui::Context::default();
    repeat("egui_outer_empty", || {
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
    });
    let mut headless = HeadlessRunner::new(App::new());
    repeat("headless_empty", || {
        black_box(headless.frame());
    });
    let mut scene = App::new();
    scene.add_plugin(ScenePlugin::new(Empty));
    scene.frame(input(0));
    repeat("scene_push_pop", || {
        scene
            .world_mut()
            .resources
            .expect_mut::<trellia_scene::SceneCommands>()
            .push(Empty);
        scene.frame(input(0));
        scene
            .world_mut()
            .resources
            .expect_mut::<trellia_scene::SceneCommands>()
            .pop();
        scene.frame(input(0));
    });
    for scene in [false, true] {
        let mut a = App::new();
        if scene {
            a.add_plugin(ScenePlugin::new(Empty));
        }
        let mode = if scene { "scene" } else { "bare" };
        for t in [0, 1, 5] {
            repeat(&format!("{mode}_frame_{t}"), || {
                black_box(a.frame(input(t)));
                assert_eq!(a.world().resources.expect::<Time>().ticks_this_frame, t);
            });
            repeat(&format!("{mode}_steps_{t}"), || a.step_ticks(t));
        }
    }
    let mut w = World::new();
    w.resources.insert(SceneStack::default());
    w.resources.insert(DrawList::default());
    repeat("borrow_stack", || {
        black_box(w.resources.expect_mut::<SceneStack>());
    });
    repeat("rebox_stack", || {
        let stack = w.resources.remove::<SceneStack>().unwrap();
        w.resources.insert(black_box(stack));
    });
    repeat("rebox_draw", || {
        let list = w.resources.remove::<DrawList>().unwrap();
        w.resources.insert(black_box(list));
    });
    for n in [1, 1000] {
        repeat(&format!("mesh_{n}"), || {
            let mut mesh = egui::Mesh::with_texture(egui::TextureId::Managed(1));
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1., 1.));
            for _ in 0..n {
                mesh.add_rect_with_uv(rect, rect, egui::Color32::WHITE);
            }
            assert_eq!((mesh.vertices.len(), mesh.indices.len()), (n * 4, n * 6));
            black_box(mesh);
        });
    }
    let mut images = Assets::<Image>::default();
    let image = images.add(Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    });
    let mut list = DrawList::default();
    let mut snapshot = Vec::new();
    for size in [25, 1000, 1001] {
        let fill = |list: &mut DrawList| {
            list.clear();
            for j in 0..size {
                list.sprite(
                    Layer(1),
                    ((j * 71) % 101) as f32,
                    image,
                    Rect::default(),
                    Rect::default(),
                );
            }
        };
        repeat(&format!("fill_{size}"), || {
            fill(&mut list);
            black_box(&list);
        });
        repeat(&format!("fill_sort_{size}"), || {
            fill(&mut list);
            black_box(list.sorted());
        });
        repeat(&format!("sorted_{size}"), || {
            black_box(list.sorted());
        });
        let sorted = list.sorted();
        repeat(&format!("sprites_{size}"), || {
            snapshot.clear();
            snapshot.extend_from_slice(black_box(sorted));
            black_box(&snapshot);
        });
    }
    list.clear();
    for _ in 0..8 {
        list.text(Layer(1), Vec2::ZERO, "abcdefgh", 12., Color::WHITE);
    }
    let sorted = list.sorted();
    repeat("text_8", || {
        snapshot.clear();
        snapshot.extend_from_slice(black_box(sorted));
        black_box(&snapshot);
    });
    let ctx = egui::Context::default();
    for n in [0, 1, 8] {
        let mut a = App::new();
        for _ in 0..n {
            add_ui_hook(&mut a, |w, _| {
                black_box(w);
            });
        }
        repeat(&format!("hooks_{n}"), || run_ui_hooks(a.world_mut(), &ctx));
    }
    let mut a = App::new();
    let e = a.world_mut().spawn((0_u32,));
    a.world_mut().commands.insert(e, (1_u32,));
    a.frame(input(0));
    for i in 1..=100 {
        sample("ecs_enqueue", i, || {
            a.world_mut().commands.insert(e, (1_u32,))
        });
        sample("ecs_apply", i, || {
            a.frame(input(0));
        });
    }
    for n in [1, 64] {
        repeat(&format!("ecs_remove_{n}"), || {
            for _ in 0..n {
                a.world_mut().commands.remove::<(u64,)>(e);
            }
            a.frame(input(0));
        });
        repeat(&format!("ecs_insert_{n}"), || {
            for _ in 0..n {
                a.world_mut().commands.insert(e, (1_u32,));
            }
            a.frame(input(0));
        });
    }
    let mut a = App::new();
    a.add_plugin(AudioPlugin);
    let mut b = EguiApp::with_audio(a, String::new(), Silent);
    let mut log = Vec::new();
    for n in [0, 1, 64] {
        repeat(&format!("audio_window_{n}"), || {
            let q = b.app.world_mut().resources.expect_mut::<AudioQueue>();
            for _ in 0..n {
                q.stop_music();
            }
            b.play_audio();
        });
        repeat(&format!("audio_extend_{n}"), || {
            let q = b.app.world_mut().resources.expect_mut::<AudioQueue>();
            for _ in 0..n {
                q.stop_music();
            }
            log.clear();
            log.extend(q.drain());
            black_box(&log);
        });
    }
    eprintln!(
        "#sizes,DrawCmd={},SceneStack={},DrawList={},AudioRequest={}",
        size_of::<DrawCmd>(),
        size_of::<SceneStack>(),
        size_of::<DrawList>(),
        size_of::<AudioRequest>()
    );
}

fn passes() {
    for (mode, ticks) in [("ui", 0), ("ui", 1), ("ui", 5), ("paint", 1)] {
        for count in [1_usize, 2, 4] {
            let mut a = App::new();
            a.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)))
                .add_plugin(ScenePlugin::new(Empty));
            if mode == "paint" {
                a = sprites::build_app(1000);
            }
            let mut b = EguiApp::with_audio(a, String::new(), Silent);
            let ctx = egui::Context::default();
            ctx.add_plugin(EguiInput::default());
            ctx.options_mut(|o| o.max_passes = count.try_into().unwrap());
            for i in 0..116 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let pass = ui.ctx().current_pass_index();
                    let work = || {
                        assert_eq!(
                            b.run_pass(ui, input(ticks).real_dt),
                            (pass == 0).then_some(false)
                        );
                    };
                    if i < 16 {
                        let mut warm = work;
                        warm();
                    } else {
                        sample(&format!("{mode}_{ticks}_{count}_{pass}"), i - 15, work);
                    }
                    if pass + 1 < count {
                        ui.ctx().request_discard("E3");
                    }
                });
                out.textures_delta.clear();
                assert_eq!(out.platform_output.num_completed_passes, count);
                if mode == "paint" {
                    assert_eq!(b.app.world().resources.expect::<DrawList>().len(), 1001);
                    assert!(!b.textures.requested.is_empty());
                }
                let time = b.app.world().resources.expect::<Time>();
                assert_eq!(time.frame, (i + 1) as u64);
                assert_eq!(time.fixed_tick, time.frame * u64::from(ticks));
            }
        }
    }
}

pub fn run() {
    sample("calibrate", 0, || {
        let mut a = Vec::<u8>::with_capacity(37);
        black_box(&mut a);
        a.reserve_exact(101);
        black_box(a);
        black_box(vec![0u8; 231]);
    });
    match std::env::args().nth(1).unwrap().as_str() {
        "micro" => micro(),
        "passes" => passes(),
        s @ ("sprites" | "battle" | "paused") => full(s),
        _ => panic!("unknown case"),
    }
}
