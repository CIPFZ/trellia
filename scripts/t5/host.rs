//! Disposable T5 game host. Use the same scene for all three groups.
use trellia_assets::{Assets, AudioBytes, AudioKind};
use trellia_audio::{AudioBus, AudioPlugin, AudioQueue};
use trellia_core::{App, SimulationControl};
use trellia_egui::{RepaintPolicy, RunConfig};

fn main() -> anyhow::Result<()> {
    let cfg = RunConfig {
        title: "Trellia T5".into(),
        initial_window_px: (800, 500),
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugin(trellia_gfx::GfxPlugin::new(cfg.logical_size))
        .add_plugin(AudioPlugin)
        .insert_resource(RepaintPolicy::WhenFrozen);
    let r = &mut app.world_mut().resources;
    r.expect_mut::<SimulationControl>().set_debug_paused(true);
    let mode = std::env::var("T5_MODE")?;
    let clip = r.expect_mut::<Assets<AudioBytes>>().add(AudioBytes {
        bytes: std::fs::read(if mode == "first" {
            "assets/demo/blip.ogg"
        } else {
            "assets/demo/loop.ogg"
        })?
        .into(),
        kind: AudioKind::Ogg,
    });
    let q = r.expect_mut::<AudioQueue>();
    if mode == "C" {
        q.set_bus_volume(AudioBus::Music, 0.035);
        q.play_music(clip, true);
    } else if mode == "first" {
        q.play_sfx_with_volume(clip, 0.035);
    }
    trellia_egui::run(app, cfg)
}
