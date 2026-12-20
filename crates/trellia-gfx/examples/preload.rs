//! 无窗口预载独立 PNG 和图集，复用 World 的图片表（UC-30～32）。
use std::error::Error;
use trellia_assets::{AssetServer, Assets, Image};
use trellia_core::World;
use trellia_gfx::{
    load_atlas_into,
    preload::{ImagePreloader, Limits},
    read_atlas_layout,
};

fn main() -> Result<(), Box<dyn Error>> {
    let server = AssetServer::with_root(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
    // 准备期同步读取布局。此时还没有打开 PNG。
    let layout = read_atlas_layout(&server, "demo/walker.atlas.ron")?;
    let mut loader = ImagePreloader::new(
        &server,
        Limits {
            max_images: 1,
            max_rgba_bytes: 128 * 192 * 4,
            ..Limits::default()
        },
    )?;
    loader.request("demo/placeholder_8x8.png", 0)?;
    loader.request_atlas(&layout, 1)?;
    let mut world = World::new();
    world.resources.insert(server);
    world.resources.insert(Assets::<Image>::default());

    // 交互应用每帧只调用一次 pump。这里用让出执行权模拟等待下一帧。
    while loader.progress().pending > 0 {
        let images = world.resources.expect_mut::<Assets<Image>>();
        for item in loader.pump(images) {
            println!("{} → {:?}", item.path, item.result?);
        }
        std::thread::yield_now();
    }
    // 全部就绪后走原严格入口。它会同步读 RON，复用已登记的图片。
    let atlas = load_atlas_into(&mut world, layout.path())?;
    println!(
        "已准备 {} 张图片，绑定 {atlas:?}",
        loader.progress().succeeded
    );
    Ok(())
}
