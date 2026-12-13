//! D3 无窗口边界。DrawList 记录和设备纹理提交是不同阶段（UC-24、27、73）。
#![forbid(unsafe_code)]

use trellia_assets::{Assets, Handle, Image};
use trellia_core::{App, Stage, Vec2, World};
use trellia_gfx::{DrawKind, DrawList, GfxPlugin, Layer, Rect};
use trellia_headless::HeadlessRunner;

#[test]
fn headless_records_commands_even_when_the_ui_limit_is_smaller() {
    let mut app = App::new();
    let mut images = Assets::default();
    let key = images.add(Image {
        width: 4096,
        height: 1,
        rgba: vec![255; 4096 * 4],
    });
    app.add_plugin(GfxPlugin::new(Vec2::new(1280., 720.)))
        .insert_resource(images)
        .insert_resource(key)
        .add_system(Stage::Render, |world: &mut World| {
            let key = *world.resources.expect::<Handle<Image>>();
            let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
            world
                .resources
                .expect_mut::<DrawList>()
                .sprite(Layer::WORLD, 0., key, rect, rect);
        });
    let mut r = HeadlessRunner::new(app);
    for limit in [Some(2048), None, Some(4096)] {
        r.frame_ui(
            egui::RawInput {
                max_texture_side: limit,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(r.last_draw_list().len(), 1);
        assert!(matches!(r.last_draw_list()[0].kind,DrawKind::Sprite{image,..} if image==key));
    }
}
