//! 留存实验。读取隔离构建的容器长度、容量及实际纹理请求表。
use super::*;
use std::io::{self, Write};
use trellia_assets::Handle;
use trellia_audio::AudioPlugin;
use trellia_core::{Entity, World};
use trellia_gfx::{GfxPlugin, Layer, Rect};
use trellia_headless::HeadlessRunner;
use trellia_scene::{Scene, SceneCommands, ScenePlugin, SceneStack, add_ui_hook};

struct Menu;
impl Scene for Menu {
    fn name(&self) -> &'static str {
        "menu"
    }
}
struct Actor;
struct Play(Handle<Image>, usize);
impl Scene for Play {
    fn name(&self) -> &'static str {
        "play"
    }
    fn on_enter(&mut self, w: &mut World) {
        for _ in 0..self.1 {
            w.commands.spawn((Actor,));
            w.resources.expect_mut::<AudioQueue>().stop_music();
        }
    }
    fn on_exit(&mut self, w: &mut World) {
        let ids = w
            .query::<(Entity, &Actor)>()
            .iter()
            .map(|(e, _)| e)
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), self.1);
        for e in ids {
            w.commands.despawn(e);
        }
    }
    fn draw(&mut self, w: &mut World) {
        let list = w.resources.expect_mut::<DrawList>();
        let rect = Rect::from_min_size(Vec2::ZERO, Vec2::splat(128.));
        for i in 0..self.1 {
            list.sprite(Layer(1), (i % 11) as f32, self.0, rect, rect);
        }
    }
}

fn add(w: &mut World) -> Handle<Image> {
    w.resources.expect_mut::<Assets<Image>>().add(Image {
        width: 128,
        height: 128,
        rgba: vec![255; 128 * 128 * 4],
    })
}

fn prepare(w: &mut World, ctx: &egui::Context) {
    let mut cache = w.resources.remove::<paint::TextureCache>().unwrap();
    let mut list = w.resources.remove::<DrawList>().unwrap();
    let limits = TextureLimits {
        reported_max_side: Some(2048),
        effective_max_side: 2048,
    };
    assert!(
        cache
            .prepare(
                ctx,
                list.sorted(),
                w.resources.get::<Assets<Image>>(),
                limits
            )
            .is_empty()
    );
    w.resources.insert(list);
    w.resources.insert(cache);
}

fn boundary(
    r: &HeadlessRunner,
    round: usize,
    phase: &str,
    n: usize,
    expected: usize,
    logged: usize,
) {
    let w = r.app().world();
    let res = &w.resources;
    let images = res.expect::<Assets<Image>>();
    let cache = res.expect::<paint::TextureCache>();
    let pixels = images.iter().map(|(_, i)| i.rgba.len()).sum::<usize>();
    let logical = cache
        .requested
        .values()
        .map(|v| v.texture.byte_size())
        .sum::<usize>();
    assert_eq!((images.len(), cache.requested.len()), (expected, expected));
    assert_eq!((pixels, logical), (expected * 65536, expected * 65536));
    let depth = res.expect::<SceneStack>().depth();
    let pairs = [
        w.commands.e3_ecs(),
        res.expect::<SceneCommands>().e3_scene(),
        res.expect::<DrawList>().e3_draw(),
        r.e3_snapshot(),
        res.expect::<AudioQueue>().e3_queue(),
        r.e3_log(),
    ];
    assert_eq!(pairs.map(|x| x.0), [0, 0, n, n, 0, logged]);
    assert_eq!((w.entity_count(), depth), (n, if n > 0 { 2 } else { 1 }));
    print!("{round},{phase},{depth},{n},{expected},{pixels},{logical}");
    for (len, cap) in pairs {
        print!(",{len},{cap}");
    }
    println!();
    io::stdout().flush().unwrap();
    let mut ack = String::new();
    io::stdin().read_line(&mut ack).unwrap();
    assert_eq!(ack, "ok\n");
}
pub fn run() {
    let args = std::env::args().collect::<Vec<_>>();
    let grow = args[1] == "grow";
    let take = args[2] == "take";
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)))
        .add_plugin(AudioPlugin)
        .add_plugin(ScenePlugin::new(Menu))
        .insert_resource(Assets::<Image>::default())
        .insert_resource(paint::TextureCache::default());
    add_ui_hook(&mut app, prepare);
    let mut r = HeadlessRunner::new(app);
    eprintln!("ecs_stride={}", r.app().world().commands.e3_stride());
    let first = add(r.app_mut().world_mut());
    let mut logged = 0;
    for round in -5_i32..=26 {
        let n = if round == 21 { 16384 } else { 16 };
        let w = r.app_mut().world_mut();
        let key = if grow && round > 0 { add(w) } else { first };
        let expected = if grow { 1 + round.max(0) as usize } else { 1 };
        w.resources.expect_mut::<SceneCommands>().push(Play(key, n));
        r.frame();
        logged += n;
        if take || round <= 0 {
            assert_eq!(r.take_audio_log().len(), logged);
            logged = 0;
        }
        if round >= 0 {
            boundary(&r, round as usize, "in", n, expected, logged);
        }
        r.app_mut()
            .world_mut()
            .resources
            .expect_mut::<SceneCommands>()
            .pop();
        r.frame();
        r.frame();
        if round >= 0 {
            boundary(&r, round as usize, "out", 0, expected, logged);
        }
    }
    assert_eq!(r.take_audio_log().len(), logged);
    r.frame();
    boundary(&r, 27, "drained", 0, if grow { 27 } else { 1 }, 0);

    drop(r);
    println!("dropped");
    io::stdout().flush().unwrap();
    let mut ack = String::new();
    io::stdin().read_line(&mut ack).unwrap();
    assert_eq!(ack, "ok\n");
}
