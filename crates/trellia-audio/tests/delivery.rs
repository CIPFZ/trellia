//! ADR-017 队列交付机会与旧前缀（UC-50～53）。
#![forbid(unsafe_code)]

use trellia_audio::{AudioBus, AudioPlugin, AudioQueue, AudioRequest};
use trellia_core::{App, FrameBoundary, FrameInput, Stage, Time, World};

fn frame(app: &mut App) {
    app.frame(FrameInput {
        real_dt: 0.0,
        ..Default::default()
    });
}

fn queue(app: &mut App) -> &mut AudioQueue {
    app.world_mut().resources.expect_mut::<AudioQueue>()
}

fn first_request(w: &mut World) {
    if w.resources.expect::<Time>().frame == 0 {
        w.resources.expect_mut::<AudioQueue>().stop_music();
    }
}

#[test]
fn late_render_expires_with_either_plugin_order() {
    let counts = [true, false].map(|early| {
        let mut app = App::new();
        if early {
            app.add_plugin(AudioPlugin);
        }
        app.add_system(Stage::Render, first_request);
        if !early {
            app.add_plugin(AudioPlugin);
        }
        frame(&mut app);
        assert_eq!(queue(&mut app).peek().len(), 1);
        frame(&mut app);
        queue(&mut app).peek().len()
    });
    assert_eq!(counts, [0, 0]);
}

#[test]
fn first_observer_never_sees_unconsumed_prefix() {
    let observations = [true, false].map(|early| {
        let mut app = App::new();
        if early {
            app.add_plugin(AudioPlugin);
        }
        app.insert_resource(Vec::<usize>::new())
            .add_system(Stage::First, |w| {
                let n = w.resources.expect::<AudioQueue>().peek().len();
                w.resources.expect_mut::<Vec<usize>>().push(n);
            })
            .add_system(Stage::Update, first_request);
        if !early {
            app.add_plugin(AudioPlugin);
        }
        frame(&mut app);
        frame(&mut app);
        app.world_mut().resources.remove::<Vec<usize>>().unwrap()
    });
    assert_eq!(observations, [vec![0, 0], vec![0, 0]]);
}

#[test]
fn full_or_abandoned_drain_cannot_expire_new_requests() {
    let counts = [true, false].map(|full| {
        let mut app = App::new();
        app.add_plugin(AudioPlugin)
            .add_system(Stage::Update, first_request);
        frame(&mut app);
        let q = queue(&mut app);
        if full {
            assert_eq!(q.drain().count(), 1);
        } else {
            drop(q.drain());
        }
        assert!(q.peek().is_empty());
        q.stop_music();
        frame(&mut app);
        queue(&mut app).peek().len()
    });
    assert_eq!(counts, [1, 1]);
}

#[test]
fn only_marked_prefix_expires_after_pure_steps_and_interframe_writes() {
    let mut app = App::new();
    app.add_plugin(AudioPlugin)
        .add_system(Stage::Startup, first_request)
        .set_boundary(FrameBoundary::CollectStats, first_request);
    queue(&mut app).stop_music();
    frame(&mut app);
    assert_eq!(queue(&mut app).peek().len(), 3);
    queue(&mut app).set_bus_volume(AudioBus::Music, 0.5);
    app.step_ticks(12);
    assert_eq!(queue(&mut app).peek().len(), 4);
    queue(&mut app).set_bus_volume(AudioBus::Sfx, 0.25);
    frame(&mut app);
    let items = queue(&mut app).peek();
    assert!(
        matches!(
            items,
            [
                AudioRequest::SetBusVolume {
                    bus: AudioBus::Music,
                    ..
                },
                AudioRequest::SetBusVolume {
                    bus: AudioBus::Sfx,
                    ..
                }
            ]
        ),
        "{items:?}"
    );
    frame(&mut app);
    assert!(queue(&mut app).peek().is_empty());
}

#[test]
fn optional_audio_boundaries_surround_input_and_the_event_window() {
    use FrameBoundary::*;
    let mut app = App::new();
    app.world_mut().events.register_tick::<u8>();
    app.add_system(Stage::Startup, |w| {
        w.resources.insert(vec![0_u8]);
    })
    .set_boundary(PrepareAudio, |w| {
        assert!(w.events.frame_batch::<u8>().is_empty());
        w.resources.expect_mut::<Vec<u8>>().push(1);
    })
    .set_boundary(PrepareInput, |w| {
        w.resources.expect_mut::<Vec<u8>>().push(2)
    })
    .add_system(Stage::First, |w| {
        w.resources.expect_mut::<Vec<u8>>().push(3)
    })
    .add_system(Stage::FixedUpdate, |w| w.events.emit_tick(4_u8))
    .set_boundary(CollectStats, |w| {
        assert_eq!(w.events.frame_batch::<u8>().len(), 1);
        w.resources.expect_mut::<Vec<u8>>().push(4);
    })
    .set_boundary(SealAudio, |w| {
        assert!(w.events.frame_batch::<u8>().is_empty());
        assert!(w.events.this_tick::<u8>().is_empty());
        w.resources.expect_mut::<Vec<u8>>().push(5);
    });
    app.step_ticks(3);
    assert_eq!(app.world().resources.expect::<Vec<u8>>(), &[0]);
    app.frame(FrameInput {
        real_dt: Time::FIXED_DT,
        ..Default::default()
    });
    assert_eq!(
        app.world().resources.expect::<Vec<u8>>(),
        &[0, 1, 2, 3, 4, 5]
    );
}

#[test]
#[should_panic(expected = "PrepareAudio")]
fn duplicate_prepare_audio_reports_slot() {
    App::new()
        .add_plugin(AudioPlugin)
        .set_boundary(FrameBoundary::PrepareAudio, |_| {});
}

#[test]
#[should_panic(expected = "SealAudio")]
fn duplicate_seal_audio_reports_slot() {
    App::new()
        .set_boundary(FrameBoundary::SealAudio, |_| {})
        .add_plugin(AudioPlugin);
}

#[test]
fn partial_drain_drops_tail_and_preserves_later_independent_writes() {
    let mut app = App::new();
    app.add_plugin(AudioPlugin)
        .add_system(Stage::FixedUpdate, |w| {
            w.resources
                .expect_mut::<AudioQueue>()
                .set_bus_volume(AudioBus::Music, 0.5);
        });
    queue(&mut app).stop_music();
    queue(&mut app).stop_music();
    frame(&mut app);
    assert!(matches!(
        queue(&mut app).drain().next(),
        Some(AudioRequest::StopMusic)
    ));
    assert!(queue(&mut app).peek().is_empty());
    app.step_ticks(2);
    frame(&mut app);
    assert_eq!(queue(&mut app).peek().len(), 2);
    assert!(
        queue(&mut app)
            .drain()
            .all(|r| matches!(r, AudioRequest::SetBusVolume { .. }))
    );
}
