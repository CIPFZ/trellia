//! 逐 tick 对齐。测试端只安排命令和采样，战斗、动画、ECS 及帧调度均使用真实实现。
use super::*;
use lane_demo::rules::{LaneState, Projectile};
use trellia_core::Component;

type Script = &'static [(u64, u8)];
const GOLDEN: Script = &[(2, 0), (401, 1)];
const BITE: Script = &[(600, 8), (600, 0), (1200, 7)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    Music,
    Shot,
    Hit,
}

fn sounds(w: &World, requests: &[AudioRequest]) -> Vec<Sound> {
    let assets = w.resources.expect::<LaneAssets>();
    requests
        .iter()
        .map(|r| match r {
            AudioRequest::PlayMusic { clip, looped: true } if *clip == assets.music => Sound::Music,
            AudioRequest::PlaySfx { clip, .. } if *clip == assets.blip => Sound::Shot,
            AudioRequest::PlaySfx { clip, .. } if *clip == assets.hit => Sound::Hit,
            other => panic!("unexpected request: {other:?}"),
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Tick {
    engine: u64,
    lane: LaneState,
    turrets: Vec<(u64, Turret)>,
    walkers: Vec<(u64, Walker)>,
    projectiles: Vec<(u64, Projectile)>,
    transforms: Vec<(u64, [u32; 4])>,
    animators: Vec<(u64, (bool, usize, u32))>,
    // 真实动画与战斗事实均保持写入顺序，位置按位比较。
    markers: Vec<AnimationEvent>,
    facts: Vec<(Entity, LaneFactKind, [u32; 2])>,
}

fn components<T: Component, V>(w: &World, read: impl Fn(&T) -> V) -> Vec<(u64, V)> {
    let mut items: Vec<_> = w
        .query::<(Entity, &T)>()
        .iter()
        .map(|(e, t)| (e.to_bits().get(), read(t)))
        .collect();
    items.sort_unstable_by_key(|row| row.0);
    items
}

#[derive(Default)]
struct Trace {
    script: Script,
    markers: Vec<AnimationEvent>,
    ticks: Vec<Tick>,
}

fn before(w: &mut World) {
    let tick = w.resources.expect::<Time>().fixed_tick;
    let script = w.resources.expect::<Trace>().script;
    let pending = &mut w.resources.expect_mut::<PendingPlacements>().0;
    assert!(pending.is_empty(), "tick {tick} 仍有上步命令");
    pending.extend(
        script
            .iter()
            .filter_map(|&(at, cell)| (at == tick).then_some(cell)),
    );
    let trace = w.resources.expect_mut::<Trace>();
    trace.markers.extend(
        w.events
            .this_tick::<AnimationEvent>()
            .iter()
            .map(|r| r.value.clone()),
    );
}

fn after(w: &mut World) {
    let assets = *w.resources.expect::<LaneAssets>();
    let tick = Tick {
        engine: w.resources.expect::<Time>().fixed_tick,
        lane: lane(w).unwrap().1,
        turrets: components(w, |t: &Turret| *t),
        walkers: components(w, |t: &Walker| *t),
        projectiles: components(w, |t: &Projectile| *t),
        transforms: components(w, |t: &Transform2D| {
            [t.pos.x, t.pos.y, t.prev_pos.x, t.prev_pos.y].map(f32::to_bits)
        }),
        animators: components(w, |a: &Animator| {
            (a.clip == assets.bite, a.frame_index, a.ticks_in_frame)
        }),
        facts: w
            .events
            .this_tick::<LaneFact>()
            .iter()
            .enumerate()
            .map(|(i, r)| {
                assert_eq!(
                    (r.tick, r.ordinal),
                    (w.resources.expect::<Time>().fixed_tick, i as u32)
                );
                let f = r.value;
                (f.battle, f.kind, f.position.to_array().map(f32::to_bits))
            })
            .collect(),
        markers: std::mem::take(&mut w.resources.expect_mut::<Trace>().markers),
    };
    assert!(w.resources.expect::<PendingPlacements>().0.is_empty());
    w.resources.expect_mut::<Trace>().ticks.push(tick);
}

fn runner(script: Script) -> HeadlessRunner {
    let mut app = instrumented(before, after);
    app.insert_resource(Trace {
        script,
        ..Default::default()
    });
    let mut r = HeadlessRunner::new(app);
    lane_demo::register_snapshots(&mut r);
    r
}

fn trace(r: &HeadlessRunner) -> &[Tick] {
    &r.app().world().resources.expect::<Trace>().ticks
}

fn combat_sounds(t: &Tick) -> impl Iterator<Item = Sound> + '_ {
    t.facts.iter().map(|(_, kind, _)| match kind {
        LaneFactKind::Shot { .. } => Sound::Shot,
        LaneFactKind::Hit { .. } => Sound::Hit,
    })
}

struct Reference {
    ticks: Vec<Tick>,
    committed: Vec<Vec<u8>>,
    audio: Vec<Sound>,
}

fn reference(script: Script, count: usize) -> Reference {
    let mut r = runner(script);
    r.app_mut().step_ticks(0);
    let mut committed = vec![r.snapshot()];
    for _ in 0..count {
        r.app_mut().step_ticks(1);
        committed.push(r.snapshot());
    }
    let w = r.app().world();
    assert_eq!(
        sounds(w, w.resources.expect::<AudioQueue>().peek()),
        [Sound::Music]
    );
    let ticks = r
        .app_mut()
        .world_mut()
        .resources
        .remove::<Trace>()
        .unwrap()
        .ticks;
    if std::env::var_os("TRELLIA_C1_TRACE").is_some() {
        for t in &ticks {
            eprintln!("C3/{count}/{} {t:?}", t.engine);
        }
    }
    let mut ordered = vec![Sound::Music];
    let (mut shots, mut hits) = (0, 0);
    for (index, t) in ticks.iter().enumerate() {
        assert_eq!(t.engine, index as u64 + 1);
        // 逐 tick 核对规则增量。普通帧的实际后端输出在 run_matrix 独立取走。
        assert!(
            combat_sounds(t).eq(
                std::iter::repeat_n(Sound::Shot, (t.lane.shots - shots) as usize).chain(
                    std::iter::repeat_n(Sound::Hit, (t.lane.hits - hits) as usize)
                )
            ),
            "tick {} 的发射、命中与事实不符",
            t.engine
        );
        (shots, hits) = (t.lane.shots, t.lane.hits);
        ordered.extend(combat_sounds(t));
    }
    let audio = ordered;
    let bites: Vec<_> = ticks
        .iter()
        .filter(|t| !t.markers.is_empty())
        .map(|t| t.engine)
        .collect();
    eprintln!(
        "script={script:?} n={count} shots={shots} hits={hits} audio={} markers_at={bites:?} end={:?}",
        audio.len(),
        ticks.last().unwrap().lane
    );
    assert!(hits > 0);
    if script == BITE {
        assert_eq!(bites, [622, 672, 722]);
        for tick in bites {
            let t = &ticks[tick as usize - 1];
            assert_eq!(t.markers.len(), 1);
            assert_eq!(t.markers[0].event, BITE_EVENT);
            let hp = |t: &Tick| {
                t.turrets
                    .iter()
                    .find(|(_, turret)| turret.cell == 8)
                    .unwrap()
                    .1
                    .hp
            };
            assert_eq!(hp(&ticks[tick as usize - 2]), hp(t) + 1);
        }
    }
    Reference {
        ticks,
        committed,
        audio,
    }
}

fn check_range(r: &HeadlessRunner, reference: &Reference, start: usize, mode: &str) {
    let actual = trace(r);
    for (i, t) in actual.iter().enumerate().skip(start) {
        assert_eq!(
            t,
            &reference.ticks[i],
            "{mode} 首个规则或有序事件差异在 tick {}",
            i + 1
        );
    }
    let end = actual.len();
    let bytes = r.snapshot();
    let expected = &reference.committed[end];
    if &bytes != expected {
        let offset = bytes
            .iter()
            .zip(expected)
            .take_while(|(a, b)| a == b)
            .count();
        panic!("{mode} 首个提交快照差异 tick {end} byte {offset}");
    }
}

fn run_matrix(script: Script, count: usize) -> Reference {
    let expected = reference(script, count);
    let mut bulk = runner(script);
    bulk.app_mut().step_ticks(u32::try_from(count).unwrap());
    assert_eq!(trace(&bulk).len(), count);
    check_range(&bulk, &expected, 0, "pure bulk");
    let w = bulk.app().world();
    assert_eq!(
        sounds(w, w.resources.expect::<AudioQueue>().peek()),
        [Sound::Music]
    );

    // 每个完整周期共 15 tick，尾段只允许在某个真实帧边界结束。
    let tail = [0, 1, 3, 6, 10]
        .iter()
        .position(|&n| n == count % 15)
        .unwrap();
    let mixed_frames = count / 15 * 6 + if tail == 0 { 0 } else { tail + 1 };
    for (mode, hz, frames) in [
        ("30Hz", 30, count / 2),
        ("60Hz", 60, count),
        ("144Hz", 144, count * 12 / 5),
        ("0..5", 0, mixed_frames),
    ] {
        let mut r = runner(script);
        let mut histogram = [0usize; 6];
        let mut delivered = Vec::new();
        for i in 0..frames {
            let start = trace(&r).len();
            let dt = if hz == 0 {
                (i % 6) as f32 * DT
            } else {
                1.0 / hz as f32
            };
            r.frame_with(input(dt, &[]));
            let time = r.app().world().resources.expect::<Time>();
            let n = time.ticks_this_frame as usize;
            assert_eq!(trace(&r).len(), start + n);
            assert_eq!(time.fixed_tick as usize, start + n);
            assert!(time.dropped_simulation_dt.abs() < 1e-6);
            if hz == 0 {
                assert_eq!(n, i % 6);
            }
            histogram[n] += 1;
            check_range(&r, &expected, start, mode);
            let log = r.take_audio_log();
            let actual = sounds(r.app().world(), &log);
            let wanted = (i == 0).then_some(Sound::Music).into_iter().chain(
                expected.ticks[start..start + n]
                    .iter()
                    .flat_map(combat_sounds),
            );
            assert!(
                actual.iter().copied().eq(wanted),
                "{mode} frame {i} 实际交付 {actual:?}"
            );
            delivered.extend(actual);
        }
        assert_eq!(trace(&r).len(), count, "{mode} 未对齐");
        assert_eq!(delivered, expected.audio, "{mode} 后端交付顺序");
        eprintln!("{mode}: ticks={count} frames={frames} histogram={histogram:?}");
    }
    expected
}

#[test]
fn target_ticks_match_all_cadences_and_original_golden_input() {
    let expected = run_matrix(GOLDEN, 4000);
    let mut r = HeadlessRunner::new(build_app(42));
    lane_demo::register_snapshots(&mut r);
    for (tick, committed) in expected.committed.iter().enumerate().skip(1) {
        match tick {
            1 => {
                r.click(cell_click_pos(0));
            }
            400 => {
                r.click(cell_click_pos(1));
            }
            _ => {
                r.frame();
            }
        }
        assert!(
            &r.snapshot() == committed,
            "真实点击路径首个提交差异 tick {tick}"
        );
    }
    let log = r.take_audio_log();
    assert_eq!(sounds(r.app().world(), &log), expected.audio);
    let golden = include_bytes!("../../../../tests/golden/lane_demo_seed42.snap");
    assert_eq!(r.snapshot().as_slice(), golden.as_slice());
}

#[test]
fn late_placements_exercise_actual_bite_markers_at_all_cadences() {
    run_matrix(BITE, 1800);
}

#[test]
fn shifting_one_target_tick_is_visible_at_exactly_that_tick() {
    let mut a = runner(GOLDEN);
    let mut b = runner(&[(2, 0), (402, 1)]);
    a.app_mut().step_ticks(405);
    b.app_mut().step_ticks(405);
    let first = trace(&a).iter().zip(trace(&b)).position(|(x, y)| x != y);
    assert_eq!(first.map(|i| i + 1), Some(401));
}
