//! C1 · 旧双缓冲语义和逐次交付目标。此处事件为测试探针，不代表示例的实际负载。
//! UC-10、UC-11、UC-13、UC-23、UC-53、UC-74。
#![forbid(unsafe_code)]

use trellia_core::{App, FrameInput, SimulationControl, Stage, Time, World};

fn frame(app: &mut App, ticks: u32) {
    app.frame(FrameInput {
        real_dt: ticks as f32 * Time::FIXED_DT,
        ..Default::default()
    });
}

fn counter() -> App {
    let mut app = App::new();
    app.world_mut().events.register::<u64>();
    app.add_system(Stage::FixedUpdate, |w| {
        w.events.send(w.resources.expect::<Time>().fixed_tick);
    });
    app
}

fn visible(app: &App) -> Vec<u64> {
    app.world().events.get::<u64>().iter().copied().collect()
}

#[test]
fn controller_probe_iter_then_pure_then_two_drains() {
    let mut app = counter();
    for (n, expected) in [(2, vec![1, 2]), (0, vec![1, 2]), (1, vec![3])] {
        frame(&mut app, n);
        assert_eq!(visible(&app), expected);
        assert_eq!(visible(&app), expected);
    }
    app.step_ticks(10_000);
    let all = visible(&app);
    assert!(all.iter().copied().eq(3..=10_003));
    let events = app.world_mut().events.get_mut::<u64>();
    let first: Vec<_> = events.drain().collect();
    let second = events.drain().count();
    eprintln!(
        "2/0/1 + 10000: visible={} drain={}/{}",
        all.len(),
        first.len(),
        second
    );
    assert_eq!(first, all);
    assert_eq!(second, 0);
}

#[test]
fn legacy_pages_follow_outer_frames_not_steps_or_pauses() {
    let mut app = counter();
    frame(&mut app, 1);
    frame(&mut app, 2);
    assert_eq!(visible(&app), [1, 2, 3]);
    fn control(app: &mut App) -> &mut SimulationControl {
        app.world_mut().resources.expect_mut::<SimulationControl>()
    }
    control(&mut app).set_debug_paused(true);
    frame(&mut app, 5);
    assert_eq!(visible(&app), [2, 3]);
    frame(&mut app, 0);
    assert!(visible(&app).is_empty());
    control(&mut app).request_step();
    frame(&mut app, 0);
    assert_eq!(visible(&app), [4]);
    frame(&mut app, 1);
    assert_eq!(visible(&app), [4]);
    control(&mut app).set_debug_paused(false);
    frame(&mut app, 5);
    assert!(visible(&app).is_empty());
    frame(&mut app, 5);
    assert_eq!(visible(&app), [5, 6, 7, 8, 9]);
    frame(&mut app, 0);
    assert_eq!(visible(&app), [5, 6, 7, 8, 9]);
    frame(&mut app, 0);
    assert!(visible(&app).is_empty());
}

#[test]
fn pure_reads_retain_prefix_until_two_frame_swaps() {
    let mut app = counter();
    let mut total = 0;
    for tick in 1..=10_000 {
        app.step_ticks(1);
        let records = app.world().events.get::<u64>();
        // 只计数，不在测试端逐步复制整个前缀。
        let n = records.iter().count();
        assert_eq!(n, tick);
        total += n;
    }
    assert_eq!(total, 50_005_000);
    assert_eq!(app.world().resources.expect::<Time>().frame, 0);
    assert!(visible(&app).into_iter().eq(1..=10_000));
    frame(&mut app, 0);
    assert_eq!(visible(&app).len(), 10_000);
    frame(&mut app, 0);
    assert!(visible(&app).is_empty());
    eprintln!("pure 10000×1: sum={total} retained=10000 -> 10000 -> 0");
}

#[test]
fn one_exclusive_reader_can_reclaim_each_pure_tick() {
    let mut app = counter();
    for tick in 1..=10_000 {
        app.step_ticks(1);
        let queue = app.world_mut().events.get_mut::<u64>();
        assert!(queue.drain().eq([tick]));
        assert!(queue.is_empty());
    }
}

// 模拟一份规则事实由两个呈现系统读取。两条相同内容的记录不携带测试序号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hit(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flash(u64);

#[derive(Default)]
struct Observers([Vec<Vec<u64>>; 2]);

fn read<const ID: usize, const BATCH: bool>(world: &mut World) {
    let seen = if BATCH {
        world
            .events
            .frame_batch::<Hit>()
            .iter()
            .map(|r| r.value.0)
            .collect()
    } else {
        world.events.get::<Hit>().iter().map(|h| h.0).collect()
    };
    world.resources.expect_mut::<Observers>().0[ID].push(seen);
}

fn observers<const BATCH: bool>(reverse: bool) -> App {
    let mut app = App::new();
    app.world_mut().events.register::<Hit>();
    app.world_mut().events.register_tick::<Hit>();
    app.insert_resource(Observers::default())
        .add_system(Stage::FixedUpdate, |w| {
            let tick = w.resources.expect::<Time>().fixed_tick;
            for _ in 0..2 {
                w.events.send(Hit(tick));
                w.events.emit_tick(Hit(tick));
            }
        });
    let readers: [trellia_core::System; 2] = if reverse {
        [read::<1, BATCH>, read::<0, BATCH>]
    } else {
        [read::<0, BATCH>, read::<1, BATCH>]
    };
    for reader in readers {
        app.add_system(Stage::Render, reader);
    }
    app
}

fn delivery<const BATCH: bool>(reverse: bool) -> [Vec<Vec<u64>>; 2] {
    let mut app = observers::<BATCH>(reverse);
    for ticks in [2, 0, 0, 1, 5] {
        frame(&mut app, ticks);
    }
    app.world_mut().resources.remove::<Observers>().unwrap().0
}

#[test]
fn readonly_order_preserves_multiplicity_but_includes_previous_frame() {
    let a = delivery::<false>(false);
    let b = delivery::<false>(true);
    assert_eq!(a, b);
    assert_eq!(a[0], a[1]);
    assert_eq!(
        a[0],
        [
            vec![1, 1, 2, 2],
            vec![1, 1, 2, 2],
            vec![],
            vec![3, 3],
            vec![3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8]
        ]
    );
}

#[test]
fn presentation_receives_each_hit_once_in_both_orders() {
    let expected = vec![
        vec![1, 1, 2, 2],
        vec![],
        vec![],
        vec![3, 3],
        vec![4, 4, 5, 5, 6, 6, 7, 7, 8, 8],
    ];
    let got = [delivery::<true>(false), delivery::<true>(true)];
    assert_eq!(
        got,
        std::array::from_fn(|_| std::array::from_fn(|_| expected.clone()))
    );
}

#[test]
fn drain_gives_only_the_first_system_the_entire_batch() {
    fn take<const ID: usize>(w: &mut World) {
        let batch = w.events.get_mut::<u64>().drain().collect();
        w.resources.expect_mut::<Observers>().0[ID].push(batch);
    }
    for first in [0, 1] {
        let mut app = counter();
        let readers: [trellia_core::System; 2] = [take::<0>, take::<1>];
        app.insert_resource(Observers::default())
            .add_system(Stage::Render, readers[first])
            .add_system(Stage::Render, readers[1 - first]);
        frame(&mut app, 5);
        let seen = &app.world().resources.expect::<Observers>().0;
        assert_eq!(seen[first][0], [1, 2, 3, 4, 5]);
        assert!(seen[1 - first][0].is_empty());
    }
}

#[test]
fn derived_notification_visibility_depends_on_producer_position() {
    fn derive(w: &mut World) {
        let hits: Vec<_> = w.events.get::<Hit>().iter().copied().collect();
        for hit in hits {
            w.events.send(Flash(hit.0));
        }
    }
    fn read_flash<const ID: usize>(w: &mut World) {
        let seen = w.events.get::<Flash>().iter().map(|e| e.0).collect();
        w.resources.expect_mut::<Observers>().0[ID].push(seen);
    }
    for early in [true, false] {
        let mut app = App::new();
        app.world_mut().events.register::<Hit>();
        app.world_mut().events.register::<Flash>();
        app.insert_resource(Observers::default())
            .add_system(Stage::FixedUpdate, |w| w.events.send(Hit(1)));
        if early {
            app.add_system(Stage::Update, derive);
        }
        app.add_system(Stage::Render, read_flash::<0>);
        if !early {
            app.add_system(Stage::Render, derive);
        }
        app.add_system(Stage::Render, read_flash::<1>);
        frame(&mut app, 1);
        frame(&mut app, 0);
        let seen = &app.world().resources.expect::<Observers>().0;
        assert_eq!(seen[1], [vec![1], vec![1, 1]]);
        if early {
            assert_eq!(seen[0], seen[1]);
        } else {
            assert_eq!(seen[0], [vec![], vec![1]]);
        }
    }
}

#[test]
fn pure_notifications_have_bounded_retention_without_a_draining_reader() {
    let mut app = App::new();
    app.world_mut().events.register_tick::<u64>();
    app.add_system(Stage::FixedUpdate, |w| {
        w.events.emit_tick(w.resources.expect::<Time>().fixed_tick)
    });
    app.step_ticks(10_000);
    assert!(app.world().events.this_tick::<u64>().is_empty());
    assert!(app.world().events.frame_batch::<u64>().is_empty());
}

#[test]
fn typed_views_cannot_distinguish_different_interleavings() {
    fn run(middle: bool) -> (Vec<u64>, Vec<u64>) {
        let mut app = App::new();
        let bus = &mut app.world_mut().events;
        bus.register::<Hit>();
        bus.register::<Flash>();
        bus.send(Hit(1));
        if middle {
            bus.send(Flash(1));
        }
        bus.send(Hit(2));
        if !middle {
            bus.send(Flash(1));
        }
        (
            bus.get::<Hit>().iter().map(|x| x.0).collect(),
            bus.get::<Flash>().iter().map(|x| x.0).collect(),
        )
    }
    assert_eq!(run(true), (vec![1, 2], vec![1]));
    assert_eq!(run(true), run(false));
}
