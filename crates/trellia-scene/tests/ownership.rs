//! 按场景实例清理，覆盖嵌套回调和 ECS 提交边界（UC-04、60～62）。
#![forbid(unsafe_code)]

use trellia_core::{App, Entity, FrameInput, World};
use trellia_scene::{
    Scene, SceneCommands, SceneOwner, ScenePlugin, SceneStack, egui, run_ui_hooks,
};

struct Item(u8);
#[derive(Default)]
struct Trace(Vec<(&'static str, u8, Vec<u8>)>);

fn items(w: &World) -> Vec<u8> {
    let mut v: Vec<_> = w.query::<&Item>().iter().map(|i| i.0).collect();
    v.sort_unstable();
    v
}

struct Layer(u8, Option<SceneOwner>);

impl Layer {
    fn record(&self, w: &mut World, event: &'static str) {
        assert_eq!(SceneOwner::current(w), self.1);
        let visible = items(w);
        w.resources
            .expect_mut::<Trace>()
            .0
            .push((event, self.0, visible));
    }
}

impl Scene for Layer {
    fn name(&self) -> &'static str {
        "same"
    }
    fn on_enter(&mut self, w: &mut World) {
        let owner = SceneOwner::current(w).unwrap();
        self.1 = Some(owner.clone());
        self.record(w, "enter");
        owner.spawn(w, (Item(self.0),)).unwrap();
        owner.defer(&mut w.commands, (Item(self.0 + 1),));
    }
    fn on_pause(&mut self, w: &mut World) {
        self.record(w, "pause");
    }
    fn on_resume(&mut self, w: &mut World) {
        self.record(w, "resume");
    }
    fn on_exit(&mut self, w: &mut World) {
        self.record(w, "exit");
        let owner = self.1.as_ref().unwrap();
        owner.spawn(w, (Item(91),)).unwrap();
        owner.defer(&mut w.commands, (Item(92),));
    }
    fn blocks_update_below(&self) -> bool {
        false
    }
    fn fixed_update(&mut self, w: &mut World) {
        assert_eq!(SceneOwner::current(w), self.1);
    }
    fn update(&mut self, w: &mut World) {
        assert_eq!(SceneOwner::current(w), self.1);
    }
    fn draw(&mut self, w: &mut World) {
        assert_eq!(SceneOwner::current(w), self.1);
    }
    fn ui(&mut self, w: &mut World, _: &egui::Context) {
        self.record(w, "ui");
    }
}

fn start() -> App {
    let mut app = App::new();
    app.insert_resource(Trace::default())
        .add_plugin(ScenePlugin::new(Layer(10, None)));
    app.world_mut().spawn((Item(0),));
    app.frame(FrameInput::default());
    app
}

fn top(app: &App) -> SceneOwner {
    assert!(SceneOwner::current(app.world()).is_none());
    app.world()
        .resources
        .expect::<SceneStack>()
        .top_owner()
        .unwrap()
}

fn commands(app: &mut App) -> &mut SceneCommands {
    app.world_mut().resources.expect_mut::<SceneCommands>()
}

#[test]
fn same_name_layers_keep_their_own_callbacks_and_survive_pause() {
    let mut app = start();
    let lower = top(&app);
    commands(&mut app).push(Layer(20, None));
    app.frame(FrameInput::default());
    let upper = top(&app);
    assert_ne!(upper, lower);
    egui::Context::default()
        .run_ui(Default::default(), |ui| {
            run_ui_hooks(app.world_mut(), ui.ctx());
        })
        .textures_delta
        .clear();
    assert!(SceneOwner::current(app.world()).is_none());
    app.step_ticks(1);
    lower.spawn(app.world_mut(), (Item(12),)).unwrap();
    commands(&mut app).pop();
    app.frame(FrameInput::default());
    assert_eq!(top(&app), lower);
    let trace = &app.world().resources.expect::<Trace>().0;
    assert!(trace.contains(&("pause", 10, vec![0, 10, 11])));
    assert!(trace.contains(&("ui", 10, vec![0, 10, 11, 20, 21])));
    assert!(trace.contains(&("ui", 20, vec![0, 10, 11, 20, 21])));
    assert!(trace.ends_with(&[
        ("exit", 20, vec![0, 10, 11, 12, 20, 21]),
        ("resume", 10, vec![0, 10, 11, 12]),
    ]));
    assert_eq!(items(app.world()), [0, 10, 11, 12]);
}

#[test]
fn same_batch_replace_clear_and_reenter_never_reveal_retired_entities() {
    let mut app = start();
    let old = top(&app);
    let w = app.world_mut();
    for _ in w.entities.query::<&Item>().iter() {
        old.defer(&mut w.commands, (Item(93),));
    }
    w.commands.spawn((Item(1),));
    let q = commands(&mut app);
    q.push(Layer(20, None));
    q.replace(Layer(30, None));
    q.clear();
    q.push(Layer(10, None));
    assert!(!app.frame(FrameInput::default()).exit_requested);
    assert_ne!(old, top(&app));
    assert!(app.world().resources.expect::<Trace>().0.ends_with(&[
        ("exit", 20, vec![0, 10, 11, 20]),
        ("enter", 30, vec![0, 10, 11]),
        ("exit", 30, vec![0, 10, 11, 30]),
        ("exit", 10, vec![0, 10, 11]),
        ("enter", 10, vec![0]),
    ]));
    assert_eq!(items(app.world()), [0, 1, 10, 11]);
    commands(&mut app).clear();
    assert!(app.frame(FrameInput::default()).exit_requested);
    assert_eq!(items(app.world()), [0, 1]);
}

#[test]
fn expired_and_foreign_owners_are_inert_even_after_slot_reuse() {
    let mut app = start();
    let owner = top(&app);
    let mut other = start();
    let w = other.world_mut();
    assert!(owner.spawn(w, (Item(40),)).is_none());
    owner.defer(&mut w.commands, (Item(41),));
    other.frame(FrameInput::default());
    assert_eq!(items(other.world()), [0, 10, 11]);

    let w = app.world_mut();
    let dead = owner.spawn(w, (Item(50),)).unwrap();
    w.despawn(dead).unwrap();
    let global = w.spawn((Item(51),));
    assert_eq!(dead.id(), global.id());
    assert_ne!(dead, global);
    w.commands.despawn(dead);
    commands(&mut app).replace(Layer(10, None));
    app.frame(FrameInput::default());
    let w = app.world_mut();
    assert!(owner.spawn(w, (Item(52),)).is_none());
    owner.defer(&mut w.commands, (Item(53),));
    app.frame(FrameInput::default());
    assert!(app.world().contains(global));
    assert_eq!(items(app.world()), [0, 10, 11, 51]);
}

#[test]
fn mixed_commands_keep_fifo_and_fixed_step_replay() {
    fn replay() -> Vec<Entity> {
        let mut app = start();
        let owner = top(&app);
        let w = app.world_mut();
        w.commands.spawn((Item(30),));
        owner.defer(&mut w.commands, (Item(31),));
        w.commands.spawn((Item(32),));
        app.step_ticks(1);
        let mut ids: Vec<_> = app
            .world()
            .query::<(Entity, &Item)>()
            .iter()
            .filter(|(_, i)| i.0 >= 30)
            .map(|(e, i)| (i.0, e))
            .collect();
        ids.sort_by_key(|(i, _)| *i);
        assert_eq!(ids.len(), 3);
        assert!(ids.windows(2).all(|pair| pair[0].1.id() < pair[1].1.id()));
        for _ in 0..40 {
            commands(&mut app).replace(Layer(10, None));
            app.frame(FrameInput::default());
            assert_eq!(items(app.world()), [0, 10, 11, 30, 32]);
        }
        app.world().query::<Entity>().iter().collect()
    }
    assert_eq!(replay(), replay());
}
