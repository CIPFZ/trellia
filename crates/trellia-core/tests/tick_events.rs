//! ADR-016 固定更新与帧批次边界（UC-10、11、13、23、74）。
#![forbid(unsafe_code)]

use trellia_core::{
    App, Entity, EventBus, FrameBoundary, FrameInput, SimulationControl, Stage, TickRecord, Time,
    World,
};

fn frame(app: &mut App, ticks: u32) {
    app.frame(FrameInput {
        real_dt: ticks as f32 * Time::FIXED_DT,
        ..Default::default()
    });
}

fn closed(w: &World) {
    assert!(w.events.this_tick::<u64>().is_empty());
    assert!(w.events.frame_batch::<u64>().is_empty());
}

fn batch(w: &mut World) {
    let time = w.resources.expect::<Time>();
    let n = time.ticks_this_frame;
    let records = w.events.frame_batch::<u64>();
    assert!(w.events.this_tick::<u64>().is_empty());
    assert_eq!(records.len(), n as usize * 2);
    for (i, r) in records.iter().enumerate() {
        let tick = time.fixed_tick - u64::from(n) + 1 + i as u64 / 2;
        assert_eq!((r.tick, r.ordinal, r.value), (tick, (i % 2) as u32, tick));
    }
    w.resources.expect_mut::<Vec<usize>>().push(records.len());
}

#[test]
fn prefixes_duplicates_frame_windows_pause_and_step() {
    use FrameBoundary::*;
    let mut app = App::new();
    app.world_mut().events.register_tick::<u64>();
    app.world_mut().events.register_tick::<bool>();
    app.insert_resource(Vec::<usize>::new());
    for stage in [Stage::Startup, Stage::First, Stage::PreUpdate] {
        app.add_system(stage, |w| closed(w));
    }
    app.set_boundary(PrepareInput, |w| closed(w))
        .add_system(Stage::FixedUpdate, |w| {
            closed(w);
            let tick = w.resources.expect::<Time>().fixed_tick;
            w.events.emit_tick(tick);
            w.events.emit_tick(true);
        })
        .add_system(Stage::FixedUpdate, |w| {
            w.events.register_tick::<u64>();
            assert!(w.events.frame_batch::<u64>().is_empty());
            let tick = w.resources.expect::<Time>().fixed_tick;
            assert_eq!(
                w.events.this_tick::<u64>(),
                &[TickRecord {
                    tick,
                    ordinal: 0,
                    value: tick
                }]
            );
            assert_eq!(
                w.events.this_tick::<bool>(),
                &[TickRecord {
                    tick,
                    ordinal: 0,
                    value: true
                }]
            );
            w.events.emit_tick(tick);
        });
    for stage in [Stage::Update, Stage::PostUpdate, Stage::Render] {
        app.add_system(stage, batch);
    }
    for boundary in [CommitScenes, BeginRender, FinishDraw, CollectStats] {
        app.set_boundary(boundary, batch);
    }
    frame(&mut app, 5);
    closed(app.world());
    frame(&mut app, 0);
    app.world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .set_debug_paused(true);
    frame(&mut app, 5);
    app.world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .request_step();
    frame(&mut app, 0);
    frame(&mut app, 1);
    closed(app.world());
    assert_eq!(
        *app.world().resources.expect::<Vec<usize>>(),
        [[10; 7], [0; 7], [0; 7], [2; 7], [0; 7]].concat()
    );
}

#[test]
fn same_type_independent_registration_storage_and_worlds() {
    let mut a = App::new();
    let mut b = App::new();
    for (app, tick_first) in [(&mut a, true), (&mut b, false)] {
        let bus = &mut app.world_mut().events;
        if tick_first {
            bus.register_tick::<u64>();
        }
        bus.register::<u64>();
        bus.send(99_u64);
        bus.register_tick::<u64>();
        app.add_system(Stage::FixedUpdate, |w| {
            w.events.emit_tick(7_u64);
            assert!(w.events.get_mut::<u64>().drain().eq([99]));
            assert_eq!(w.events.this_tick::<u64>()[0].value, 7);
            w.events.send(42_u64);
        });
    }
    a.step_ticks_with(1, |w| {
        assert_eq!(w.events.this_tick::<u64>().len(), 1);
        closed(b.world());
        assert!(b.world().events.get::<u64>().iter().copied().eq([99]));
    });
    b.step_ticks(1);
    for app in [&a, &b] {
        closed(app.world());
        assert!(app.world().events.get::<u64>().iter().copied().eq([42]));
    }
}

#[test]
fn pure_observer_runs_after_ecs_without_advancing_frames_or_consuming_control() {
    let mut app = App::new();
    app.world_mut().events.register_tick::<Entity>();
    app.add_system(Stage::Startup, |w| {
        w.resources.insert(123_u32);
    })
    .add_system(Stage::FixedUpdate, |w| {
        let e = w.spawn((1_u8,));
        w.commands.despawn(e);
        w.events.emit_tick(e);
        assert!(w.contains(e));
    })
    .add_system(Stage::Render, |_| panic!("unexpected render"));
    app.step_ticks_with(0, |_| panic!("unexpected observation"));
    assert_eq!(*app.world().resources.expect::<u32>(), 123);
    let c = app.world_mut().resources.expect_mut::<SimulationControl>();
    c.set_debug_paused(true);
    c.request_step();
    let mut calls = 0;
    app.step_ticks_with(17, |w| {
        calls += 1;
        let [r] = w.events.this_tick::<Entity>() else {
            panic!("expected one despawn")
        };
        assert_eq!((r.tick, r.ordinal), (calls, 0));
        assert!(!w.contains(r.value));
        assert!(w.events.frame_batch::<Entity>().is_empty());
    });
    assert_eq!(calls, 17);
    assert!(app.world().events.this_tick::<Entity>().is_empty());
    let t = app.world().resources.expect::<Time>();
    assert_eq!((t.fixed_tick, t.frame, t.ticks_this_frame), (17, 0, 0));
    let c = app.world().resources.expect::<SimulationControl>();
    assert_eq!(c.pending_debug_pause(), Some(true));
    assert!(c.step_pending());
}

#[test]
fn missing_types_and_invalid_writes_report_type_and_reason() {
    struct Marker;
    fn fails(f: impl FnOnce(), reason: &str) {
        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err();
        let msg = err.downcast_ref::<String>().unwrap();
        assert!(msg.contains("Marker") && msg.contains(reason), "{msg}");
    }
    let mut bus = EventBus::default();
    bus.register::<Marker>();
    fails(
        || {
            let _ = bus.this_tick::<Marker>();
        },
        "未注册",
    );
    fails(
        || {
            let _ = bus.frame_batch::<Marker>();
        },
        "未注册",
    );
    fails(|| bus.emit_tick(Marker), "未注册");
    bus.register_tick::<Marker>();
    fails(|| bus.emit_tick(Marker), "FixedUpdate");
    for stage in [Stage::Startup, Stage::First, Stage::Update, Stage::Render] {
        let mut app = App::new();
        app.world_mut().events.register_tick::<Marker>();
        app.add_system(stage, |w| w.events.emit_tick(Marker));
        fails(|| frame(&mut app, 1), "FixedUpdate");
    }
}
