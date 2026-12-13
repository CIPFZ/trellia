//! C3 真实后端日志、对局生命周期和多遍 UI（UC-50～53、60～62、74）。
#![forbid(unsafe_code)]

use lane_demo::{
    BattleScene, build_app,
    rules::{LaneAssets, PendingPlacements, lane},
};
use trellia_audio::{AudioPlugin, AudioQueue, AudioRequest};
use trellia_core::{App, FrameInput, Time};
use trellia_headless::HeadlessRunner;
use trellia_scene::{SceneCommands, add_ui_hook};

use lane_demo::{
    LanePlugin, cell_click_pos,
    rules::{
        LaneFact, LaneFactKind, LaneState, PROJECTILE_SPEED, Projectile, WALKER_COUNT, Walker,
        WalkerState,
    },
};
use trellia_assets::AssetsPlugin;
use trellia_core::{SimulationControl, Stage, Transform2D, Vec2, World};
use trellia_gfx::GfxPlugin;
use trellia_scene::{Scene, ScenePlugin, SceneStack};

fn ready() -> HeadlessRunner {
    let mut app = build_app(42);
    app.step_ticks(0);
    app.world_mut()
        .resources
        .expect_mut::<PendingPlacements>()
        .0
        .extend([0, 1]);
    let mut r = HeadlessRunner::new(app);
    r.frames(179);
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::PlayMusic { looped: true, .. }]
    ));
    assert_eq!(lane(r.app().world()).unwrap().1.shots, 0);
    r
}

#[test]
fn same_and_different_seed_restart_filter_old_shots() {
    let counts=[42,43].map(|seed|{
        let mut r=ready();
        let old=lane(r.app().world()).unwrap().0;
        r.app_mut().world_mut().resources.expect_mut::<SceneCommands>().replace(BattleScene{seed});
        r.frame();
        let (new,state)=lane(r.app().world()).unwrap();
        assert_ne!(old,new);
        assert_eq!(state.tick,0);
        let music=r.app().world().resources.expect::<LaneAssets>().music;
        let log=r.take_audio_log();
        eprintln!("seed={seed} {log:?}");
        assert!(matches!(log.as_slice(),[..,AudioRequest::StopMusic,AudioRequest::PlayMusic{clip,looped:true}] if *clip==music));
        log.len()
    });
    assert_eq!(counts, [2, 2]);
}

#[test]
fn clear_keeps_stop_and_independent_volume() {
    let mut r = ready();
    let res = &mut r.app_mut().world_mut().resources;
    res.expect_mut::<AudioQueue>()
        .set_bus_volume(trellia_audio::AudioBus::Music, 0.5);
    res.expect_mut::<SceneCommands>().clear();
    r.frame();
    assert!(lane(r.app().world()).is_none());
    let log = r.take_audio_log();
    assert!(
        matches!(
            log.as_slice(),
            [AudioRequest::SetBusVolume { .. }, AudioRequest::StopMusic]
        ),
        "{log:?}"
    );
}

#[test]
fn normal_frame_180_delivers_both_shots_once() {
    let mut r = ready();
    r.frame();
    let clip = r.app().world().resources.expect::<LaneAssets>().blip;
    let log = r.take_audio_log();
    assert_eq!(log.len(), 2);
    assert!(
        log.iter()
            .all(|v| matches!(v,AudioRequest::PlaySfx{clip:c,..} if *c==clip))
    );
    r.frame_with(FrameInput {
        real_dt: 0.0,
        ..Default::default()
    });
    assert!(r.take_audio_log().is_empty());
}

#[test]
fn pure_combat_never_accumulates_or_replays_sfx() {
    let mut app = build_app(42);
    app.step_ticks(0);
    app.world_mut()
        .resources
        .expect_mut::<PendingPlacements>()
        .0
        .extend([0, 1]);
    app.step_ticks(10_000);
    let state = lane(app.world()).unwrap().1;
    assert_eq!((state.shots, state.hits), (40, 25));
    let pending = app.world().resources.expect::<AudioQueue>().peek().len();
    let mut r = HeadlessRunner::new(app);
    r.frame_with(FrameInput {
        real_dt: 0.0,
        ..Default::default()
    });
    let log = r.take_audio_log();
    assert_eq!((pending, log.len()), (1, 1));
    assert!(matches!(
        log.as_slice(),
        [AudioRequest::PlayMusic { looped: true, .. }]
    ));
}

#[test]
fn relayout_only_request_waits_for_next_frame_on_both_headless_paths() {
    for replay in [true, false] {
        let mut app = App::new();
        app.add_plugin(AudioPlugin);
        add_ui_hook(&mut app, |w, ctx| {
            if w.resources.expect::<Time>().frame == 1 {
                if ctx.current_pass_index() == 0 {
                    ctx.request_discard("C3");
                } else {
                    w.resources.expect_mut::<AudioQueue>().stop_music();
                }
            }
        });
        let mut r = HeadlessRunner::new(app);
        let actual = [1, 2, 3].map(|n| {
            if replay {
                r.frame_ui(Default::default(), 0.0);
            } else {
                r.frame_with(FrameInput {
                    real_dt: 0.0,
                    ..Default::default()
                });
            }
            let w = r.app().world();
            assert_eq!(w.resources.expect::<Time>().frame, n);
            let pending = w.resources.expect::<AudioQueue>().peek().len();
            let log = r.take_audio_log();
            assert!(log.iter().all(|a| matches!(a, AudioRequest::StopMusic)));
            (log.len(), pending)
        });
        assert_eq!(actual, [(0, 1), (1, 0), (0, 0)]);
    }
}

#[derive(Default)]
struct Seen([Vec<(u64, u32, LaneFact)>; 2]);

fn read<const ID: usize>(w: &mut World) {
    let out = &mut w.resources.expect_mut::<Seen>().0[ID];
    out.clear();
    out.extend(
        w.events
            .frame_batch::<LaneFact>()
            .iter()
            .map(|r| (r.tick, r.ordinal, r.value)),
    );
}

fn with_readers(reverse: bool, audio: bool) -> HeadlessRunner {
    let mut a = App::new();
    a.add_plugin(AssetsPlugin::default())
        .add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)));
    if audio && !reverse {
        a.add_plugin(AudioPlugin);
    }
    a.insert_resource(Seen::default())
        .add_system(Stage::Render, if reverse { read::<1> } else { read::<0> })
        .add_plugin(LanePlugin)
        .add_plugin(ScenePlugin::new(BattleScene { seed: 42 }))
        .add_system(Stage::Render, if reverse { read::<0> } else { read::<1> });
    if audio && reverse {
        a.add_plugin(AudioPlugin);
    }
    a.step_ticks(0);
    a.world_mut()
        .resources
        .expect_mut::<PendingPlacements>()
        .0
        .extend([0, 1]);
    let mut r = HeadlessRunner::new(a);
    r.frames(179);
    assert_eq!(r.take_audio_log().len(), usize::from(audio));
    r
}

fn observed(r: &HeadlessRunner) -> &[(u64, u32, LaneFact)] {
    let batches = &r.app().world().resources.expect::<Seen>().0;
    assert_eq!(batches[0], batches[1]);
    &batches[0]
}

fn advance(r: &mut HeadlessRunner, n: u32) {
    r.frame_with(FrameInput {
        real_dt: n as f32 * Time::FIXED_DT,
        window_size_px: (1280, 720),
        ..Default::default()
    });
}

#[test]
fn five_ticks_preserve_shot_and_hit_order_for_both_readers_even_without_audio() {
    for (reverse, audio) in [(false, true), (true, true), (true, false)] {
        let mut r = with_readers(reverse, audio);
        let w = r.app_mut().world_mut();
        let id = lane(w).unwrap().0;
        let pos = cell_click_pos(5);
        let target = w.spawn((
            Transform2D::new(pos),
            Walker {
                hp: 5,
                state: WalkerState::Walking,
            },
        ));
        // 两枚弹丸在第 1 和第 5 步刚进入判定范围，目标保持静止。
        for steps in [1., 5.] {
            w.spawn((
                Transform2D::new(pos - Vec2::X * (25.0 + steps * PROJECTILE_SPEED)),
                Projectile,
            ));
        }
        advance(&mut r, 5);
        let b = observed(&r);
        assert_eq!(
            b.iter().map(|(t, i, _)| (*t, *i)).collect::<Vec<_>>(),
            [(180, 0), (180, 1), (180, 2), (184, 0)]
        );
        assert!(b.iter().all(|(_, _, f)| f.battle == id));
        for (index, (_, _, f)) in b.iter().enumerate() {
            match f.kind {
                LaneFactKind::Shot { turret, projectile } => {
                    assert!(index < 2);
                    let cell = r
                        .app()
                        .world()
                        .get::<lane_demo::rules::Turret>(turret)
                        .unwrap()
                        .cell;
                    assert!((f.position - cell_click_pos(cell)).length() < 1e-5);
                    assert!(r.app().world().contains(projectile));
                }
                LaneFactKind::Hit {
                    target: e,
                    remaining_hp,
                    ..
                } => {
                    assert!(index >= 2);
                    assert_eq!(e, target);
                    assert_eq!(usize::from(remaining_hp), 6 - index);
                }
            }
        }
        let a = *r.app().world().resources.expect::<LaneAssets>();
        let log = r.take_audio_log();
        if audio {
            assert!(
                log.iter()
                    .map(|req| match req {
                        AudioRequest::PlaySfx { clip, .. } => *clip,
                        _ => panic!(),
                    })
                    .eq([a.blip, a.blip, a.hit, a.hit])
            );
        } else {
            assert!(log.is_empty());
        }
        advance(&mut r, 0);
        assert!(observed(&r).is_empty() && r.take_audio_log().is_empty());
    }
}

#[test]
fn victory_keeps_last_hit_after_target_and_projectile_despawn() {
    let mut r = with_readers(false, true);
    let w = r.app_mut().world_mut();
    let battle = lane(w).unwrap().0;
    w.get_mut::<LaneState>(battle).unwrap().killed = WALKER_COUNT as u8 - 1;
    let pos = cell_click_pos(5);
    let target = w.spawn((
        Transform2D::new(pos),
        Walker {
            hp: 1,
            state: WalkerState::Walking,
        },
    ));
    let projectile = w.spawn((
        Transform2D::new(pos - Vec2::X * PROJECTILE_SPEED),
        Projectile,
    ));
    r.frame();
    let w = r.app().world();
    assert!(!w.contains(target) && !w.contains(projectile));
    assert_eq!(
        w.resources.expect::<SceneStack>().top_name(),
        Some("Victory")
    );
    let (_, _, f) = observed(&r).last().unwrap();
    assert_eq!(f.battle, battle);
    assert!((f.position - pos).length() < 1e-5);
    assert_eq!(
        f.kind,
        LaneFactKind::Hit {
            projectile,
            target,
            damage: 1,
            remaining_hp: 0
        }
    );
    let hit = w.resources.expect::<LaneAssets>().hit;
    let log = r.take_audio_log();
    assert_eq!(log.len(), 3);
    assert!(matches!(log.last(),Some(AudioRequest::PlaySfx{clip,..}) if *clip==hit));
}

#[test]
fn clearing_then_reentering_drops_old_sfx_without_erasing_frame_facts() {
    let mut r = with_readers(true, true);
    let old = lane(r.app().world()).unwrap().0;
    let commands = r
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>();
    commands.clear();
    commands.push(BattleScene { seed: 42 });
    r.frame();
    assert_ne!(old, lane(r.app().world()).unwrap().0);
    let facts = observed(&r);
    assert_eq!(facts.len(), 2);
    assert!(facts.iter().all(|(_, _, f)| f.battle == old));
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::StopMusic, AudioRequest::PlayMusic { .. }]
    ));
}

struct Cover;
impl Scene for Cover {
    fn name(&self) -> &'static str {
        "Cover"
    }
}

#[test]
fn cover_preserves_identity_and_debug_step_delivers_once() {
    let mut r = with_readers(false, true);
    let id = lane(r.app().world()).unwrap().0;
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Cover);
    advance(&mut r, 0);
    advance(&mut r, 5);
    assert!(observed(&r).is_empty() && r.take_audio_log().is_empty());
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .pop();
    advance(&mut r, 0);
    let c = r
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<SimulationControl>();
    c.set_debug_paused(true);
    c.request_step();
    advance(&mut r, 0);
    assert_eq!(observed(&r).len(), 2);
    assert!(
        observed(&r)
            .iter()
            .all(|(tick, _, f)| *tick == 185 && f.battle == id)
    );
    assert_eq!(r.take_audio_log().len(), 2);
    advance(&mut r, 5);
    assert!(observed(&r).is_empty() && r.take_audio_log().is_empty());
}

#[test]
fn first_ui_delivers_duplicates_and_relayout_preserves_next_volume() {
    let mut app = App::new();
    app.add_plugin(AudioPlugin);
    add_ui_hook(&mut app, |w, ctx| {
        if w.resources.expect::<Time>().frame != 1 {
            return;
        }
        if ctx.current_pass_index() != 0 {
            let pending = w.resources.expect::<AudioQueue>().peek().len();
            w.resources.insert(pending);
        }
        let q = w.resources.expect_mut::<AudioQueue>();
        if ctx.current_pass_index() == 0 {
            q.stop_music();
            q.stop_music();
            ctx.request_discard("C3");
        } else {
            q.set_bus_volume(trellia_audio::AudioBus::Sfx, 0.5);
        }
    });
    let mut r = HeadlessRunner::new(app);
    r.frame_ui(Default::default(), 0.0);
    assert_eq!(*r.app().world().resources.expect::<usize>(), 0);
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::StopMusic, AudioRequest::StopMusic]
    ));
    assert_eq!(
        r.app()
            .world()
            .resources
            .expect::<AudioQueue>()
            .peek()
            .len(),
        1
    );
    r.frame_ui(Default::default(), 0.0);
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::SetBusVolume { .. }]
    ));
    r.frame_ui(Default::default(), 0.0);
    assert!(r.take_audio_log().is_empty());
}
