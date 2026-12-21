//! # `sprites`
//!
//! M3 / M4 验收示例：N 个行者占位精灵以不同速度播放走路动画并向左移动（UC-22、UC-26），
//! 窗口任意缩放保持 letterbox（UC-20），按 [`FLIP_KEY`] 全体水平翻转（UC-24），
//! 悬停描边、点选行者或点击空白清除选中（UC-21、UC-40），空格切换停走，
//! 鼠标点击处画一个圆并持续 1 秒、同时播放 `blip.ogg`（UC-12、UC-40、UC-50），
//! Esc 推入半透明暂停场景（UC-11、UC-61），F1 调试面板（UC-70、UC-71），标题栏显示帧耗时。

#![forbid(unsafe_code)]

use trellia::egui_backend::WindowStatus;
use trellia::prelude::*;

/// 翻转键（SPEC.md 13 M3，ADR-007：v1 `Key` 枚举不含字母键）。
pub const FLIP_KEY: Key = Key::F2;

/// 点击标记存活的 tick 数（1 秒）。
pub const CLICK_MARK_TICKS: u32 = 60;

const WALKER_SPEEDS: [(u32, u32); 4] = [(1, 2), (1, 1), (3, 2), (2, 1)];

/// 行者的水平速度（逻辑像素 / tick，向左）。
#[derive(Clone, Copy, Debug)]
struct Walk(f32);

/// 存在时只停住行者位移，便于对照悬停和选中状态。对应 UC-26、40、41。
pub struct StandingStill;

const HOVER: Color = Color::rgb(0.12, 0.9, 1.);
const SELECTED: Color = Color::rgb(1., 0.65, 0.08);

#[derive(Clone, Copy, Default)]
struct Selection {
    hovered: Option<Entity>,
    selected: Option<Entity>,
}

fn label(entity: Option<Entity>) -> String {
    entity.map_or_else(|| "-".into(), |e| e.id().to_string())
}

/// 点击标记：到期后销毁。
#[derive(Clone, Copy, Debug)]
pub struct ClickMark(pub Timer);

/// 当前是否翻转。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flipped(pub bool);

/// 示例音效句柄。
#[derive(Clone, Copy, Debug)]
pub struct Sounds {
    /// 点击音效。
    pub blip: Handle<AudioBytes>,
}

/// 示例插件：加载资产、生成行者、绘制背景与标题。对应 UC-20、UC-22、UC-30、UC-70。
pub struct SpritesPlugin {
    /// 精灵数量。
    pub count: usize,
}

impl Plugin for SpritesPlugin {
    fn name(&self) -> &'static str {
        "SpritesPlugin"
    }

    fn build(&self, app: &mut App) {
        match load(app.world_mut()) {
            Ok(loaded) => {
                spawn_walkers(app.world_mut(), loaded.atlas, loaded.walk, self.count);
                app.insert_resource(Sounds { blip: loaded.blip });
            }
            Err(e) => app.record_startup_error(e),
        }
        app.insert_resource(Flipped::default())
            .insert_resource(Selection::default())
            .add_system(Stage::Render, background_system)
            .add_system(Stage::Render, title_system);
    }
}

/// 已加载的示例资产。
struct Loaded {
    atlas: Handle<Atlas>,
    walk: Handle<AnimationClip>,
    blip: Handle<AudioBytes>,
}

/// 加载行者图集、走路片段与点击音效。三个资产容器需同时可变借用，故临时取出再放回。
fn load(world: &mut World) -> Result<Loaded, AssetError> {
    let Some(server) = world.resources.get::<AssetServer>().cloned() else {
        return Err(AssetError::RootNotFound("assets".into()));
    };
    let mut images = world
        .resources
        .remove::<Assets<Image>>()
        .unwrap_or_default();
    let mut atlases = world
        .resources
        .remove::<Assets<Atlas>>()
        .unwrap_or_default();
    let mut clips = world
        .resources
        .remove::<Assets<AnimationClip>>()
        .unwrap_or_default();
    let result =
        load_atlas(&server, &mut images, &mut atlases, "demo/walker.atlas.ron").and_then(|atlas| {
            let walk = load_clip(
                &server,
                &atlases,
                &mut clips,
                atlas,
                "demo/walker_walk.anim.ron",
            )?;
            Ok((atlas, walk))
        });
    world.resources.insert(images);
    world.resources.insert(atlases);
    world.resources.insert(clips);
    let (atlas, walk) = result?;
    let blip = server.load_audio("demo/blip.ogg")?;
    let blip = world
        .resources
        .expect_mut::<Assets<AudioBytes>>()
        .add_with_path("demo/blip.ogg", blip);
    Ok(Loaded { atlas, walk, blip })
}

fn spawn_walkers(
    world: &mut World,
    atlas: Handle<Atlas>,
    walk: Handle<AnimationClip>,
    count: usize,
) {
    let cols = ((count as f32 * 16.0 / 9.0).sqrt().ceil() as usize).max(1);
    let rows = count.div_ceil(cols).max(1);
    for i in 0..count {
        let (c, r) = (i % cols, i / cols);
        let x = (c as f32 + 0.5) * 1280.0 / cols as f32;
        let y = 120.0 + (r as f32 + 1.0) * 560.0 / rows as f32;
        let mut animator = Animator::new(walk);
        let (num, den) = WALKER_SPEEDS[i % WALKER_SPEEDS.len()];
        animator.set_speed(num, den);
        world.spawn((
            Transform2D::new(Vec2::new(x, y)),
            Sprite::new(atlas),
            Pickable,
            animator,
            Walk(0.4 + (i % 5) as f32 * 0.3),
        ));
    }
}

/// 主场景：行者移动、点击标记、输入。对应 UC-11、UC-24、UC-40、UC-50。
pub struct SpritesScene;

impl Scene for SpritesScene {
    fn name(&self) -> &'static str {
        "Sprites"
    }

    fn on_pause(&mut self, world: &mut World) {
        world.resources.expect_mut::<Selection>().hovered = None;
    }

    fn fixed_update(&mut self, world: &mut World) {
        if !world.resources.contains::<StandingStill>() {
            for (t, walk) in world.entities.query_mut::<(&mut Transform2D, &Walk)>() {
                t.pos.x -= walk.0;
                if t.pos.x < -40.0 {
                    t.teleport(Vec2::new(1320.0, t.pos.y));
                }
            }
        }
        for (e, mark) in world.entities.query_mut::<(Entity, &mut ClickMark)>() {
            if mark.0.tick() {
                world.commands.despawn(e);
            }
        }
    }

    /// 每帧一次处理输入（同帧多个 tick 共享输入快照，放在 update 避免重复响应）。
    fn update(&mut self, world: &mut World) {
        let input = world.resources.expect::<Input>();
        let pause = input.key_just_pressed(Key::Escape);
        let flip = input.key_just_pressed(FLIP_KEY);
        let stop = input.key_just_pressed(Key::Space);
        let clicks: Vec<_> = input.presses(MouseButton::Left).collect();
        let hovered = hovered_sprite(world).map(|hit| hit.entity);
        world.resources.expect_mut::<Selection>().hovered = hovered;
        if stop && world.resources.remove::<StandingStill>().is_none() {
            world.resources.insert(StandingStill);
        }
        if pause {
            world
                .resources
                .expect_mut::<SceneCommands>()
                .push(PauseScene);
        }
        if flip {
            let flipped = world.resources.expect_mut::<Flipped>();
            flipped.0 = !flipped.0;
            let value = flipped.0;
            for sprite in world.entities.query_mut::<&mut Sprite>() {
                sprite.flip_x = value;
            }
        }
        for pos in clicks {
            let selected = pick_sprite(world, pos).map(|hit| hit.entity);
            world.resources.expect_mut::<Selection>().selected = selected;
            world.commands.spawn((
                Transform2D::new(pos),
                ClickMark(Timer::once(CLICK_MARK_TICKS)),
            ));
            if let Some(sounds) = world.resources.get::<Sounds>().copied() {
                world
                    .resources
                    .expect_mut::<AudioQueue>()
                    .play_sfx(sounds.blip);
            }
        }
    }

    fn draw(&mut self, world: &mut World) {
        let Some(mut list) = world.resources.remove::<DrawList>() else {
            return;
        };
        let selection = *world.resources.expect::<Selection>();
        let time = world.resources.expect::<Time>();
        let feet = |e| world.get::<Transform2D>(e).map(|t| t.lerp(time.alpha));
        // 行者图集每帧均为 64 × 96，脚底中心为锚点。
        if let Some(p) = selection.hovered.and_then(feet) {
            list.rect_stroke(
                Layer::OVERLAY,
                Rect::from_center_size(p - Vec2::new(0., 48.), Vec2::new(68., 100.)),
                HOVER,
                3.,
            );
        }
        if let Some(p) = selection.selected.and_then(feet) {
            list.rect(
                Layer::OVERLAY,
                Rect::from_center_size(p + Vec2::new(0., 9.), Vec2::new(64., 6.)),
                SELECTED,
            );
        }
        list.text(
            Layer::OVERLAY,
            Vec2::new(32., 28.),
            format!("Hover {}", label(selection.hovered)),
            26.,
            HOVER,
        );
        list.text(
            Layer::OVERLAY,
            Vec2::new(240., 28.),
            format!("Selected {}", label(selection.selected)),
            26.,
            SELECTED,
        );
        list.text(
            Layer::OVERLAY,
            Vec2::new(500., 32.),
            "Click to select or clear    Space: walk / stop    F2: flip    Esc: pause",
            20.,
            Color::WHITE,
        );
        for (t, _) in world.entities.query::<(&Transform2D, &ClickMark)>().iter() {
            list.circle(
                Layer::OVERLAY,
                t.pos,
                24.0,
                Color::from_hex(0xFD_CB6E).with_alpha(0.8),
            );
        }
        world.resources.insert(list);
    }
}

/// 半透明暂停覆盖层：下方画面冻结但可见，Esc 返回。对应 UC-11、UC-61。
pub struct PauseScene;

impl Scene for PauseScene {
    fn name(&self) -> &'static str {
        "Paused"
    }

    fn freezes_simulation(&self) -> bool {
        true
    }

    fn update(&mut self, world: &mut World) {
        if world
            .resources
            .expect::<Input>()
            .key_just_pressed(Key::Escape)
        {
            world.resources.expect_mut::<SceneCommands>().pop();
        }
    }

    fn draw(&mut self, world: &mut World) {
        let list = world.resources.expect_mut::<DrawList>();
        list.rect(
            Layer::OVERLAY,
            Rect::from_min_size(Vec2::ZERO, Vec2::new(1280.0, 720.0)),
            Color::BLACK.with_alpha(0.55),
        );
        list.text_aligned(
            Layer::OVERLAY,
            Vec2::new(640.0, 320.0),
            "PAUSED  (Esc)",
            64.0,
            Color::WHITE,
            TextAlign::Center,
        );
    }
}

fn background_system(world: &mut World) {
    world.resources.expect_mut::<DrawList>().rect(
        Layer::BACKGROUND,
        Rect::from_min_size(Vec2::ZERO, Vec2::new(1280.0, 720.0)),
        Color::from_hex(0x2D_3436),
    );
}

fn title_system(world: &mut World) {
    let frame = world.resources.expect::<Time>().frame;
    let count = world.entities.query::<&Walk>().iter().count();
    let selection = *world.resources.expect::<Selection>();
    if frame.is_multiple_of(30)
        && let Some(status) = world.resources.get_mut::<WindowStatus>()
    {
        status.title = format!(
            "sprites | {count} sprites | Hover {} | Selected {} | {:.2} ms",
            label(selection.hovered),
            label(selection.selected),
            status.cpu_frame_ms
        );
    }
}

/// 组装示例 App。
#[must_use]
pub fn build_app(count: usize) -> App {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin::default())
        .add_plugin(GfxPlugin::new(Vec2::new(1280.0, 720.0)))
        .add_plugin(SpritePickingPlugin)
        .add_plugin(AudioPlugin)
        .add_plugin(SpritesPlugin { count })
        .add_plugin(ScenePlugin::new(SpritesScene))
        .add_plugin(DevtoolsPlugin::default());
    app
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite_count(runner: &HeadlessRunner) -> usize {
        runner
            .last_draw_list()
            .iter()
            .filter(|c| matches!(c.kind, DrawKind::Sprite { .. }))
            .count()
    }

    fn circles(runner: &HeadlessRunner) -> Vec<Vec2> {
        runner
            .last_draw_list()
            .iter()
            .filter_map(|c| match c.kind {
                DrawKind::Circle { center, .. } => Some(center),
                _ => None,
            })
            .collect()
    }

    fn walker_x(runner: &HeadlessRunner) -> f32 {
        runner
            .app()
            .world()
            .query::<(&Transform2D, &Walk)>()
            .iter()
            .map(|(t, _)| t.pos.x)
            .sum()
    }

    fn top(runner: &HeadlessRunner) -> Option<&'static str> {
        runner
            .app()
            .world()
            .resources
            .expect::<SceneStack>()
            .top_name()
    }

    fn control_mut(runner: &mut HeadlessRunner) -> &mut SimulationControl {
        runner
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<SimulationControl>()
    }

    #[test]
    fn hover_outline_selection_underline_and_empty_click() {
        let mut app = build_app(2);
        app.insert_resource(StandingStill);
        app.world_mut().resources.remove::<Sounds>();
        let mut r = trellia::run_headless(app);
        let a = Vec2::new(320., 632.);
        let b = Vec2::new(960., 632.);
        let stationary = walker_x(&r);
        r.frame();
        let state = |r: &HeadlessRunner| *r.app().world().resources.expect::<Selection>();
        let left = pick_sprite(r.app().world(), a).unwrap().entity;
        let right = pick_sprite(r.app().world(), b).unwrap().entity;
        r.click(a);
        assert_eq!(state(&r).selected, Some(left));
        r.frame_with(FrameInput {
            window_size_px: (1280, 720),
            mouse_pos_px: Some((b.x, b.y)),
            ..Default::default()
        });
        assert_eq!(state(&r).hovered, Some(right));
        assert_eq!(state(&r).selected, Some(left));
        for (entity_x, color) in [(a.x, SELECTED), (b.x, HOVER)] {
            assert!(r.last_draw_list().iter().any(|cmd| matches!(cmd.kind,
                DrawKind::Rect{ rect,color:c,..} if c == color && (rect.center().x - entity_x).abs() < 0.01)));
        }
        r.frame_with(FrameInput {
            window_size_px: (1280, 720),
            mouse_pos_px: Some((a.x, a.y)),
            events: [a, b]
                .into_iter()
                .flat_map(|p| {
                    [true, false].map(|pressed| InputEvent::PointerButton {
                        button: MouseButton::Left,
                        pressed,
                        pos_px: Some(p),
                    })
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(state(&r).hovered, Some(left));
        assert_eq!(state(&r).selected, Some(right));
        r.press_key(Key::Escape);
        r.click(a);
        assert_eq!(state(&r).hovered, None);
        assert_eq!(state(&r).selected, Some(right));
        r.press_key(Key::Escape);
        r.click(Vec2::ZERO);
        assert_eq!(state(&r).selected, None);
        assert!(r.take_audio_log().is_empty());
        assert!((walker_x(&r) - stationary).abs() < 0.01);
        r.press_key(Key::Space);
        r.frames(2);
        assert!(walker_x(&r) < stationary);
    }

    #[test]
    fn draws_requested_sprite_count() {
        let mut runner = trellia::run_headless(build_app(10));
        runner.frames(5);
        assert_eq!(sprite_count(&runner), 10);
    }

    #[test]
    fn click_draws_circle_for_one_second() {
        let mut runner = trellia::run_headless(build_app(1));
        runner.click(Vec2::new(300.0, 200.0));
        assert_eq!(circles(&runner), vec![Vec2::new(300.0, 200.0)]);
        runner.frames(CLICK_MARK_TICKS - 1);
        assert_eq!(circles(&runner).len(), 1, "1 秒内仍可见");
        runner.frames(1);
        assert!(circles(&runner).is_empty(), "1 秒后消失");
    }

    #[test]
    fn two_clicks_produce_exactly_two_marks_and_sounds() {
        let mut r = trellia::run_headless(build_app(1));
        let points = [Vec2::new(210.0, 400.0), Vec2::new(150.0, 400.0)];
        let events = points
            .into_iter()
            .flat_map(|p| {
                [true, false].map(|pressed| InputEvent::PointerButton {
                    button: MouseButton::Left,
                    pressed,
                    pos_px: Some(p),
                })
            })
            .collect();
        r.frame_with(FrameInput {
            window_size_px: (1280, 720),
            real_dt: Time::FIXED_DT * 0.25,
            events,
            ..Default::default()
        });
        assert_eq!(circles(&r), points);
        r.frame_with(FrameInput {
            window_size_px: (1280, 720),
            real_dt: Time::FIXED_DT * 5.0,
            ..Default::default()
        });
        assert_eq!(circles(&r), points);
        let log = r.take_audio_log();
        assert_eq!(log.len(), 2);
        let blip = r.app().world().resources.expect::<Sounds>().blip;
        assert!(
            log.iter()
                .all(|req| matches!(req, AudioRequest::PlaySfx{clip,..} if *clip==blip))
        );
    }

    #[test]
    fn flip_key_toggles_all_sprites() {
        let mut runner = trellia::run_headless(build_app(3));
        runner.press_key(FLIP_KEY);
        let flipped = runner
            .last_draw_list()
            .iter()
            .filter(|c| matches!(c.kind, DrawKind::Sprite { flip_x: true, .. }))
            .count();
        assert_eq!(flipped, 3);
    }

    #[test]
    fn audio_request_recorded() {
        let mut runner = trellia::run_headless(build_app(1));
        runner.frames(2);
        runner.click(Vec2::new(640.0, 360.0));
        runner.frames(2);
        let log = runner.take_audio_log();
        let blip = runner.app().world().resources.expect::<Sounds>().blip;
        assert_eq!(log.len(), 1);
        assert!(matches!(log[0], AudioRequest::PlaySfx { clip, .. } if clip == blip));
    }

    #[test]
    fn escape_pauses_and_resumes() {
        let mut runner = trellia::run_headless(build_app(4));
        runner.frames(3);
        runner.press_key(Key::Escape);
        runner.frame();
        assert_eq!(top(&runner), Some("Paused"));
        let frozen = walker_x(&runner);
        runner.frames(30);
        assert!((walker_x(&runner) - frozen).abs() < 1e-3, "暂停时画面冻结");
        assert_eq!(sprite_count(&runner), 4, "下方场景仍可见");
        runner.press_key(Key::Escape);
        runner.frames(2);
        assert_eq!(top(&runner), Some("Sprites"));
        assert!(walker_x(&runner) < frozen, "恢复后继续移动");
    }

    #[test]
    fn devtools_step_advances_one_tick_while_paused() {
        let mut runner = trellia::run_headless(build_app(1));
        runner.press_key(Key::F1);
        control_mut(&mut runner).set_debug_paused(true);
        assert!(!control_mut(&mut runner).is_paused());
        let tick = runner.app().world().resources.expect::<Time>().fixed_tick;
        control_mut(&mut runner).request_step();
        runner.frames(5);
        assert!(control_mut(&mut runner).reasons().debug);
        assert!(!control_mut(&mut runner).step_pending());
        let time = runner.app().world().resources.expect::<Time>();
        assert_eq!(time.fixed_tick, tick + 1);
    }
}
