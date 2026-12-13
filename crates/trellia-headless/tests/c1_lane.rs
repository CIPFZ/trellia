//! C1 · lane_demo 真实命令、动画与音频消费路径（UC-11、13、23、40、53、61、74）。
#![forbid(unsafe_code)]

use lane_demo::rules::{
    BITE_EVENT, LaneAssets, LaneFact, LaneFactKind, PendingPlacements, Turret, Walker, WalkerState,
    lane,
};
use lane_demo::{BattleScene, LanePlugin, OutcomeScene, build_app, cell_click_pos};
use trellia_assets::{Assets, AssetsPlugin};
use trellia_audio::{AudioPlugin, AudioQueue, AudioRequest};
use trellia_core::{
    App, Entity, FrameInput, InputEvent, Key, MouseButton, SimulationControl, Stage, System, Time,
    Transform2D, Vec2, World,
};
use trellia_gfx::{AnimationClip, AnimationEvent, AnimationFrame, Animator, GfxPlugin, Sprite};
use trellia_headless::HeadlessRunner;
use trellia_scene::{Scene, SceneCommands, ScenePlugin, SceneStack};

const DT: f32 = Time::FIXED_DT;

fn input(dt: f32, cells: &[u8]) -> FrameInput {
    let events = cells
        .iter()
        .flat_map(|&cell| {
            [true, false].map(|pressed| InputEvent::PointerButton {
                button: MouseButton::Left,
                pressed,
                pos_px: Some(cell_click_pos(cell)),
            })
        })
        .collect();
    FrameInput {
        real_dt: dt,
        events,
        window_size_px: (1280, 720),
        ..Default::default()
    }
}

fn pending(r: &HeadlessRunner) -> &[u8] {
    &r.app().world().resources.expect::<PendingPlacements>().0
}

fn turrets(r: &HeadlessRunner) -> Vec<u8> {
    let mut cells: Vec<_> = r
        .app()
        .world()
        .query::<&Turret>()
        .iter()
        .map(|t| t.cell)
        .collect();
    cells.sort_unstable();
    cells
}

#[test]
fn ordered_placements_survive_zero_frames_and_are_taken_once_in_a_five_tick_frame() {
    let mut r = HeadlessRunner::new(build_app(42));
    r.frame_with(input(0.0, &[5, 2, 5]));
    r.frame_with(input(0.0, &[8, 0]));
    r.frame_with(input(0.0, &[]));
    assert_eq!(pending(&r), [5, 2, 5, 8, 0]);
    assert!(turrets(&r).is_empty());
    r.frame_with(input(5.0 * DT, &[]));
    assert!(pending(&r).is_empty());
    // 只有前三个可接受的意图买得起，重复格不扣款。每座塔都经过全部 5 次更新。
    assert_eq!(turrets(&r), [2, 5, 8]);
    let world = r.app().world();
    let state = lane(world).unwrap().1;
    assert_eq!((state.tick, state.money), (5, 0));
    assert!(
        world
            .query::<&Turret>()
            .iter()
            .all(|t| t.fire.remaining == 85)
    );
    r.frames(600);
    assert_eq!(turrets(&r), [2, 5, 8]);
    assert_eq!(lane(r.app().world()).unwrap().1.money, 50);
}

#[test]
fn pending_commands_wait_through_menu_and_rejected_step() {
    let mut r = HeadlessRunner::new(build_app(42));
    let mut open = input(0.0, &[4]);
    open.events.extend([
        InputEvent::KeyPressed(Key::Escape),
        InputEvent::KeyReleased(Key::Escape),
    ]);
    r.frame_with(open);
    let c = r
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<SimulationControl>();
    c.set_debug_paused(true);
    c.request_step();
    r.frame_with(input(5.0 * DT, &[6]));
    assert_eq!(pending(&r), [4]);
    r.press_key(Key::Space);
    r.frame();
    assert_eq!(pending(&r), [4]);
    assert!(turrets(&r).is_empty());
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .request_step();
    r.frame_with(input(0.0, &[]));
    assert_eq!(turrets(&r), [4]);
    assert!(pending(&r).is_empty());
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .set_debug_paused(false);
    r.frame_with(input(60.0, &[]));
    r.frame();
    let state = lane(r.app().world()).unwrap().1;
    assert_eq!((state.tick, state.money), (2, 100));
}

#[test]
fn restart_replaces_pending_commands_and_restarts_music_at_zero_ticks() {
    let mut r = HeadlessRunner::new(build_app(42));
    r.frame();
    let old = lane(r.app().world()).unwrap().0;
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::PlayMusic { .. }]
    ));
    // 仅提前压入真实结算层，入队、回车重开、生命周期和音频由原系统处理。
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(OutcomeScene::new(false, 42));
    r.frame_with(input(0.0, &[3, 7]));
    assert_eq!(pending(&r), [3, 7]);
    assert_eq!(
        r.app().world().resources.expect::<SceneStack>().top_name(),
        Some("GameOver")
    );
    let mut restart = input(0.0, &[]);
    restart.events = vec![
        InputEvent::KeyPressed(Key::Enter),
        InputEvent::KeyReleased(Key::Enter),
    ];
    r.frame_with(restart);
    assert_eq!(
        r.app().world().resources.expect::<SceneStack>().names(),
        ["Battle"]
    );
    assert!(pending(&r).is_empty());
    let (new, state) = lane(r.app().world()).unwrap();
    assert_ne!(old, new);
    assert_eq!((state.tick, state.money), (0, 150));
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::StopMusic, AudioRequest::PlayMusic { .. }]
    ));
    r.frame_with(input(5.0 * DT, &[]));
    assert!(turrets(&r).is_empty());
    assert!(r.take_audio_log().is_empty());
}

#[test]
fn same_first_frame_pointer_is_not_a_fixed_tick_command() {
    for (hz, applied) in [(30, 3), (60, 2), (144, 1)] {
        let mut r = HeadlessRunner::new(build_app(42));
        let dt = 1.0 / hz as f32;
        r.frame_with(input(dt, &[7]));
        assert_eq!(pending(&r), [7]);
        assert!(turrets(&r).is_empty());
        for _ in 0..3 {
            r.frame_with(input(dt, &[]));
            if !turrets(&r).is_empty() {
                break;
            }
        }
        let world = r.app().world();
        let tower = world.query::<&Turret>().iter().next().copied().unwrap();
        // 多 tick 外帧中，用实际冷却余量回推首次计时的 tick。
        let first = lane(world).unwrap().1.tick + 1 - (tower.fire.duration - tower.fire.remaining);
        assert_eq!((first, tower.cell), (applied, 7));
        eprintln!("raw {hz}Hz: cell={} applied={first}", tower.cell);
    }
}

// 与示例保持相同资产、gfx、音频和战斗顺序。在规则前后插入探针，不替换生产系统。
fn instrumented(before: System, after: System) -> App {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin::default())
        .add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
        .add_plugin(AudioPlugin)
        .add_plugin(LanePlugin)
        .add_system(Stage::FixedUpdate, before)
        .add_plugin(ScenePlugin::new(BattleScene { seed: 42 }))
        .add_system(Stage::FixedUpdate, after);
    assert!(app.startup_errors().is_empty());
    app
}

#[derive(Default)]
struct Reads([Vec<AnimationEvent>; 2]);

fn see<const ID: usize>(w: &mut World) {
    w.resources.expect_mut::<Reads>().0[ID].extend(
        w.events
            .this_tick::<AnimationEvent>()
            .iter()
            .map(|r| r.value.clone()),
    );
}

// 真实规则放置炮塔。只构造已经接触目标的行者和动画初态。
fn biting(app: &mut App, burst: bool) -> (Entity, Entity) {
    app.frame(input(0.0, &[4]));
    app.frame(input(DT, &[]));
    let w = app.world_mut();
    let target = w.query::<(Entity, &Turret)>().iter().next().unwrap().0;
    let assets = *w.resources.expect::<LaneAssets>();
    let mut animator = if burst {
        // 测试片段让同一实体在一个 tick 内进入三帧，包含两条完全相同的命中。
        let clip = w
            .resources
            .expect_mut::<Assets<AnimationClip>>()
            .add(AnimationClip {
                atlas: Some(assets.atlas),
                name: "c1-burst".into(),
                looping: false,
                frames: [BITE_EVENT, "footstep", BITE_EVENT]
                    .map(|name| AnimationFrame {
                        atlas_frame: 0,
                        duration_ticks: 1,
                        event: Some(name.into()),
                    })
                    .into(),
            });
        Animator::new(clip)
    } else {
        let mut a = Animator::new(assets.bite);
        a.ticks_in_frame = 19;
        a
    };
    if burst {
        animator.set_speed(2, 1);
    }
    let actor = w.spawn((
        Transform2D::new(cell_click_pos(4)),
        Walker {
            hp: 5,
            state: WalkerState::Biting(target),
        },
        Sprite::new(assets.atlas),
        animator,
    ));
    (target, actor)
}

fn observed(reverse: bool) -> [Vec<String>; 2] {
    let mut app = if reverse {
        instrumented(see::<1>, see::<0>)
    } else {
        instrumented(see::<0>, see::<1>)
    };
    app.insert_resource(Reads::default());
    let (target, actor) = biting(&mut app, true);
    app.frame(input(DT, &[]));
    assert_eq!(app.world().get::<Turret>(target).unwrap().hp, 1);
    let seen = app.world_mut().resources.remove::<Reads>().unwrap().0;
    seen.map(|batch| {
        batch
            .into_iter()
            .map(|e| {
                assert_eq!(e.entity, actor);
                e.event
            })
            .collect()
    })
}

#[test]
fn real_animation_enters_three_frames_and_only_two_bites_damage() {
    let forward = observed(false);
    let reverse = observed(true);
    eprintln!("animation observers: {forward:?} / {reverse:?}");
    assert_eq!(forward[0], [BITE_EVENT, "footstep", BITE_EVENT]);
    assert_eq!(reverse[1], forward[0]);
}

#[test]
fn both_readers_see_the_complete_animation_batch_across_battle() {
    let actual = [observed(false), observed(true)];
    let expected = [BITE_EVENT, "footstep", BITE_EVENT]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        actual,
        std::array::from_fn(|_| std::array::from_fn(|_| expected.clone()))
    );
}

#[test]
fn draining_manually_registered_legacy_animation_cannot_suppress_damage() {
    let mut app = instrumented(
        |w| {
            let n = w.events.this_tick::<AnimationEvent>().len();
            let mut old = w.events.get_mut::<AnimationEvent>().drain();
            if n > 0 {
                assert_eq!(old.next().unwrap().event, "legacy");
            }
            assert!(old.next().is_none());
        },
        |_| {},
    );
    app.world_mut().events.register::<AnimationEvent>();
    let (target, actor) = biting(&mut app, true);
    app.world_mut().events.send(AnimationEvent {
        entity: actor,
        event: "legacy".into(),
    });
    app.frame(input(DT, &[]));
    assert_eq!(app.world().get::<Turret>(target).unwrap().hp, 1);
}

// 在场景提交后采样。外帧返回时仅保留测试自己复制的记录。
fn capture_frame(app: &mut App) {
    app.insert_resource(Vec::<AnimationEvent>::new())
        .add_system(Stage::Render, |w| {
            let out = w.resources.expect_mut::<Vec<AnimationEvent>>();
            out.clear();
            out.extend(
                w.events
                    .frame_batch::<AnimationEvent>()
                    .iter()
                    .map(|r| r.value.clone()),
            );
        });
}

fn captured(w: &World) -> &[AnimationEvent] {
    assert!(w.events.this_tick::<AnimationEvent>().is_empty());
    assert!(w.events.frame_batch::<AnimationEvent>().is_empty());
    w.resources.expect::<Vec<AnimationEvent>>()
}

struct Cover;
impl Scene for Cover {
    fn name(&self) -> &'static str {
        "Cover"
    }
}

fn cover(app: &mut App) {
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Cover);
    app.frame(input(0.0, &[]));
}

fn resume_after_blocked_bite(extra_empty: bool) -> (u64, u32, u8) {
    // 真实按下与松开，行者由原有种子和战斗规则生成。只额外加入一层默认遮挡。
    let mut r = HeadlessRunner::new(build_app(42));
    capture_frame(r.app_mut());
    r.frames(598);
    r.frame_with(input(DT, &[8, 0]));
    r.frames(22);
    let w = r.app().world();
    assert_eq!(lane(w).unwrap().1.tick, 621);
    let (actor, target) = w
        .query::<(Entity, &Walker)>()
        .iter()
        .find_map(|(id, walker)| match walker.state {
            WalkerState::Biting(target) => Some((id, target)),
            WalkerState::Walking => None,
        })
        .unwrap();
    assert_eq!(w.get::<Turret>(target).unwrap().cell, 8);
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Cover);
    r.frame_with(input(0.0, &[]));
    r.app_mut()
        .world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .pop();
    r.frame();
    let w = r.app().world();
    assert_eq!(lane(w).unwrap().1.tick, 621);
    assert_eq!(w.get::<Turret>(target).unwrap().hp, 3);
    assert_eq!(
        captured(w),
        &[AnimationEvent {
            entity: actor,
            event: BITE_EVENT.into()
        }]
    );
    if extra_empty {
        r.frame_with(input(0.0, &[]));
    }
    r.frame();
    let w = r.app().world();
    (
        w.resources.expect::<Time>().fixed_tick,
        lane(w).unwrap().1.tick,
        w.get::<Turret>(target).unwrap().hp,
    )
}

#[test]
fn blocked_bite_must_not_depend_on_an_extra_empty_frame() {
    assert_eq!(
        [
            resume_after_blocked_bite(false),
            resume_after_blocked_bite(true)
        ],
        [(623, 622, 3); 2]
    );
}

#[test]
fn pure_battle_retention_is_not_the_same_as_unconsumed_animation() {
    let mut app = build_app(42);
    app.step_ticks(0);
    app.world_mut()
        .resources
        .expect_mut::<PendingPlacements>()
        .0
        .extend([0, 1]);
    let mut counts = [0, 0];
    app.step_ticks_with(10_000, |w| {
        for r in w.events.this_tick::<LaneFact>() {
            match r.value.kind {
                LaneFactKind::Shot { .. } => counts[0] += 1,
                LaneFactKind::Hit { .. } => counts[1] += 1,
            }
        }
        assert_eq!(w.resources.expect::<AudioQueue>().peek().len(), 1);
    });
    assert_eq!(counts, [40, 25]);
    let w = app.world();
    let state = lane(w).unwrap().1;
    let requests = w.resources.expect::<AudioQueue>().peek();
    let retained = w.events.this_tick::<AnimationEvent>().len();
    assert!(w.events.frame_batch::<AnimationEvent>().is_empty());
    eprintln!(
        "pure lane: {state:?} animation={retained} audio={}",
        requests.len()
    );
    assert_eq!(state.outcome, lane_demo::rules::Outcome::Won);
    assert_eq!(retained, 0);
    assert_eq!([state.shots, state.hits], counts);
    assert!(matches!(
        requests,
        [AudioRequest::PlayMusic { looped: true, .. }]
    ));
    assert_eq!(w.resources.expect::<SceneStack>().names(), ["Battle"]);
    let mut r = HeadlessRunner::new(app);
    r.frame_with(input(0.0, &[]));
    assert_eq!(
        r.app().world().resources.expect::<SceneStack>().top_name(),
        Some("Victory")
    );
    assert!(matches!(
        r.take_audio_log().as_slice(),
        [AudioRequest::PlayMusic { looped: true, .. }]
    ));
    r.frame_with(input(0.0, &[]));
    assert!(r.take_audio_log().is_empty());
}

#[test]
fn pure_blocking_cover_observes_all_real_entries_without_retaining_history() {
    let mut app = build_app(42);
    let (target, actor) = biting(&mut app, false);
    cover(&mut app);
    let mut seen = 0;
    app.step_ticks_with(10_000, |w| {
        for r in w.events.this_tick::<AnimationEvent>() {
            assert_eq!((r.tick, r.ordinal), (2 + 50 * seen, 0));
            assert_eq!(r.tick, w.resources.expect::<Time>().fixed_tick);
            assert_eq!(r.value.entity, actor);
            assert_eq!(r.value.event, BITE_EVENT);
            seen += 1;
        }
    });
    let w = app.world();
    assert_eq!(seen, 200);
    assert!(w.events.this_tick::<AnimationEvent>().is_empty());
    assert!(w.events.frame_batch::<AnimationEvent>().is_empty());
    assert_eq!(w.resources.expect::<Time>().fixed_tick, 10_001);
    assert_eq!(lane(w).unwrap().1.tick, 1);
    assert_eq!(w.get::<Turret>(target).unwrap().hp, 3);
}

#[path = "c1_lane/replay.rs"]
mod replay;

#[test]
fn identical_projectile_hits_produce_two_requests_without_replaying_on_empty_frames() {
    let mut r = HeadlessRunner::new(build_app(42));
    r.frame_with(input(0.0, &[]));
    r.take_audio_log();
    let w = r.app_mut().world_mut();
    let hit = w.resources.expect::<LaneAssets>().hit;
    let pos = cell_click_pos(4);
    let walker = w.spawn((
        Transform2D::new(pos),
        Walker {
            hp: 5,
            state: WalkerState::Walking,
        },
    ));
    for _ in 0..2 {
        w.spawn((
            Transform2D::new(pos - Vec2::X * lane_demo::rules::PROJECTILE_SPEED),
            lane_demo::rules::Projectile,
        ));
    }
    r.frame_with(input(DT * 5.0, &[]));
    let w = r.app().world();
    assert_eq!(lane(w).unwrap().1.hits, 2);
    assert_eq!(w.get::<Walker>(walker).unwrap().hp, 3);
    assert!(w.resources.expect::<AudioQueue>().peek().is_empty());
    let log = r.take_audio_log();
    assert_eq!(log.len(), 2);
    assert!(
        log.iter()
            .all(|a| matches!(a,AudioRequest::PlaySfx{clip,..} if *clip==hit))
    );
    for _ in 0..2 {
        r.frame_with(input(0.0, &[]));
        assert!(r.take_audio_log().is_empty());
    }
}

#[test]
fn replacing_battle_invalidates_old_actor_but_does_not_clear_the_event_bus() {
    let mut app = build_app(42);
    capture_frame(&mut app);
    let (old_target, old_actor) = biting(&mut app, false);
    cover(&mut app);
    let commands = app.world_mut().resources.expect_mut::<SceneCommands>();
    commands.pop();
    commands.replace(BattleScene { seed: 43 });
    app.frame(input(DT, &[]));
    let w = app.world();
    assert!(!w.contains(old_target) && !w.contains(old_actor));
    assert_eq!(lane(w).unwrap().1.tick, 0);
    assert_eq!(
        captured(w),
        &[AnimationEvent {
            entity: old_actor,
            event: BITE_EVENT.into()
        }]
    );
    app.frame(input(DT, &[]));
    let w = app.world();
    assert!(captured(w).is_empty());
    assert_eq!(lane(w).unwrap().1.tick, 1);
}

// C2 总控反例。先更新覆盖层，允许在同一外帧的下一步恢复下层战斗。
struct Curtain {
    through: u64,
    blocking: bool,
}
impl Scene for Curtain {
    fn name(&self) -> &'static str {
        "Curtain"
    }
    fn fixed_update(&mut self, w: &mut World) {
        self.blocking = w.resources.expect::<Time>().fixed_tick <= self.through;
    }
    fn blocks_update_below(&self) -> bool {
        self.blocking
    }
}

fn recovery(blocked: u32, frames: Option<&[u32]>) -> [Option<u8>; 3] {
    let mut app = build_app(42);
    app.step_ticks(599);
    app.world_mut()
        .resources
        .expect_mut::<PendingPlacements>()
        .0
        .extend([8, 0]);
    app.step_ticks(22);
    let target = app
        .world()
        .query::<(Entity, &Turret)>()
        .iter()
        .find(|(_, t)| t.cell == 8)
        .unwrap()
        .0;
    let through = 621 + u64::from(blocked);
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(Curtain {
            through,
            blocking: true,
        });
    app.frame(input(0.0, &[]));
    if let Some(tail) = frames {
        for _ in 0..blocked / 5 {
            app.frame(input(5.0 * DT, &[]));
        }
        for &steps in tail {
            app.frame(input(steps as f32 * DT, &[]));
        }
    } else {
        app.step_ticks(blocked + 1);
    }
    let hp = |app: &App, elapsed: u32| {
        let w = app.world();
        assert_eq!(
            w.resources.expect::<Time>().fixed_tick,
            through + u64::from(elapsed)
        );
        assert_eq!(lane(w).unwrap().1.tick, 621 + elapsed);
        w.get::<Turret>(target).map(|t| t.hp)
    };
    let first = hp(&app, 1);
    app.step_ticks(48);
    let before = hp(&app, 49);
    app.step_ticks(1);
    [first, before, hp(&app, 50)]
}

#[test]
fn covered_bites_expire_before_recovery_and_next_real_entry_still_damages() {
    let results = [1, 51, 101].map(|n| {
        [
            recovery(n, None),
            recovery(n, Some(&[2])),
            recovery(n, Some(&[1, 0, 1])),
        ]
    });
    assert_eq!(results, [[[Some(3), Some(3), Some(2)]; 3]; 3]);
}
