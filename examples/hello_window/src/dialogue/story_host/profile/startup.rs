//! UC-86。先检查目录，明确同意后才新建。持锁对象在场景交接前安装。
use super::*;
const TITLE: &str = "本地游戏资料 · 自动保存";
const INFO: &str = "一处剧情书签可覆盖。回溯、读书签和重开章节会保留引路灯。删除、替换或还原整份资料可能丢失点亮记录。";
const EMPTY: &str = "目录为空。取消不会写入任何文件。";
const CHECKING: &str = "正在核实本地游戏资料…";
const CREATE: &str = "新建本地资料";
const MAINTENANCE: &str = "进度已保存，目录维护未完成。请退出后检查资料目录。";
const INCOMPLETE: &str = "建档未完成，已保留文件。请退出后检查目录，或另选空目录新建。";
pub(super) fn diagnostic(e: Error) -> &'static str {
    match e {
        Error::Busy => "资料正在使用中，请关闭其他窗口后重新打开。",
        Error::Invalid => "资料格式或剧情不匹配，已停止写入。请检查专用目录。",
        Error::Conflict => "资料已变化或无法核实，已停止写入。请退出后检查目录。",
        Error::ReadOnly => "资料不可写。请检查目录权限和本地文件系统。",
        Error::Failed => "资料操作失败。请退出后检查目录、可用空间和权限。",
        Error::Unknown => "保存结果尚未核实，请退出后重新打开资料。",
        Error::Cleanup => MAINTENANCE,
        Error::Cancelled => "操作已取消",
        Error::Incomplete => INCOMPLETE,
        Error::Entropy => "无法生成本地玩家标识，未写入资料。请退出后重试。",
    }
}
fn chapter() -> Result<Arc<Chapter>, String> {
    // 仅容忍检出时的换行差异，改动内置章需要复核原资料规则。
    let normalized = std::str::from_utf8(FOG)
        .map_err(|e| e.to_string())?
        .replace("\r\n", "\n");
    let digest = normalized.bytes().fold(14695981039346656037u64, |n, b| {
        (n ^ u64::from(b)).wrapping_mul(1099511628211)
    });
    if digest != 0xa0e66b9b22a0f374 {
        return Err("内置章与资料规则不匹配".into());
    }
    Chapter::from_ron(FOG)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}
fn required(chapter: &Chapter) -> String {
    let mut text = String::from(story_ui::UI_TEXT);
    for label in [
        story_ui::PROFILE_TEXT,
        TITLE,
        INFO,
        EMPTY,
        CHECKING,
        CREATE,
        transaction::MESSAGES,
        "退出取消背景点击模拟步游戏按键旁白结局请选择0123456789SCEr操作仍在等待阅读请求已达上限资料已关闭已取消确认",
    ] {
        text.push_str(label);
    }
    for error in [
        Error::Busy,
        Error::Invalid,
        Error::Conflict,
        Error::ReadOnly,
        Error::Failed,
        Error::Unknown,
        Error::Cleanup,
        Error::Cancelled,
        Error::Incomplete,
        Error::Entropy,
    ] {
        text.push_str(diagnostic(error));
    }
    text.extend(chapter.display_texts());
    text
}
/// 装配使用独立本地资料的《雾里的回信》。对应 UC-86。
///
/// 目录应是玩家控制的已有本地专用目录，与手动存档目录分开。
/// 工作线程在开窗后检查、独占和核实目录，空目录须由玩家先确认新建。
///
/// # Errors
/// 路径语法、内置章、规则或字体检查失败时返回诊断。文件错误在窗口展示。
pub fn build_game_profile_app(
    font: FontSource,
    freeze: bool,
    keyboard: KeyboardPolicy,
    directory: PathBuf,
) -> Result<App, String> {
    if !store::valid_path(&directory) {
        return Err("资料目录须为本地专用目录的绝对路径".into());
    }
    let chapter = chapter()?;
    let font = BodyFont::load(font, &required(&chapter)).map_err(|e| e.to_string())?;
    Ok(assemble_profile(
        directory,
        chapter,
        DialogueConfig {
            font: Some(font),
            freeze,
            keyboard,
        },
    ))
}

fn assemble_profile(path: PathBuf, chapter: Arc<Chapter>, config: DialogueConfig) -> App {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(LOGICAL))
        .add_plugin(AudioPlugin)
        .insert_resource(Field::default())
        .insert_resource(RepaintPolicy::WhenFrozen)
        .insert_resource(Start {
            empty: None,
            create: false,
            error: None,
            covered: false,
        });
    add_ui_hook(&mut app, capture);
    add_ui_hook(&mut app, story_ui::capture);
    app.add_plugin(ScenePlugin::new(Startup {
        path: Some(path),
        chapter,
        config,
        fonts: false,
        initial: None,
    }))
    .add_system(Stage::Render, dispatch);
    add_ui_hook(&mut app, schedule);
    app
}
struct Start {
    empty: Option<store::Empty>,
    create: bool,
    error: Option<Error>,
    covered: bool,
}
pub(super) fn creating(world: &World) -> bool {
    world.resources.get::<Start>().is_some_and(|s| s.create)
}
pub(super) fn covered(world: &World) -> bool {
    world.resources.get::<Start>().is_some_and(|s| s.covered)
}

struct Startup {
    path: Option<PathBuf>,
    config: DialogueConfig,
    fonts: bool,
    chapter: Arc<Chapter>,
    initial: Option<(Session, Commit)>,
}
impl Startup {
    fn step(&mut self, world: &mut World) -> Result<(), Error> {
        let Some(worker) = world.resources.get::<Worker>() else {
            return Ok(());
        };
        if world.resources.expect::<AppExit>().requested
            || worker.root.input(|i| i.viewport().close_requested())
        {
            close(world);
            return Ok(());
        }
        if interrupted(world, &worker.root) || world.resources.expect::<Start>().covered {
            world.resources.expect_mut::<Start>().create = false;
            return Ok(());
        }
        let start = world.resources.expect_mut::<Start>();
        if start.error.is_some() {
            return Ok(());
        }
        if std::mem::take(&mut start.create) {
            let empty = start.empty.take().ok_or(Error::Conflict)?;
            let permit = empty.permit();
            let initial = Session::start(self.chapter.clone()).map_err(|_| Error::Invalid)?;
            let bytes = initial.0.snapshot().encode().map_err(|_| Error::Invalid)?;
            self.initial = Some(initial);
            return world.resources.expect_mut::<Worker>().send(
                Job::Create(empty, self.chapter.clone(), bytes),
                Some(permit),
            );
        }
        match world.resources.expect_mut::<Worker>().poll().transpose()? {
            Some(Delivery::Empty(empty)) => {
                world.resources.expect_mut::<Start>().empty = Some(empty)
            }
            Some(Delivery::Opened(store, current)) => self.enter(world, store, current)?,
            Some(Delivery::Ack(..)) => return Err(Error::Conflict),
            None => {}
        }
        Ok(())
    }
    fn enter(&mut self, world: &mut World, store: Box<Store>, current: State) -> Result<(), Error> {
        if !store.writable() {
            return Err(Error::Cleanup);
        }
        let (session, outbox) = if let Some((session, entry)) = self.initial.take() {
            if current.kind != Kind::Init
                || session.snapshot().encode().map_err(|_| Error::Invalid)? != current.current
            {
                return Err(Error::Conflict);
            }
            (session, entry.events)
        } else {
            (
                transaction::resume(&self.chapter, &current.current)?,
                Vec::new(),
            )
        };
        let view = session.view();
        let mut m = StoryMailbox::new(view, self.config.keyboard);
        let mut game = Game {
            access: Binding::new(),
            authority: self.chapter.clone(),
            lease: store.lease(),
            store: Some(store),
            stable: view.ticket(),
            choosing: false,
            current,
            plan: None,
            preview: None,
        };
        game.project(&mut m, view);
        world.resources.insert(game);
        world.resources.insert(m);
        world.resources.insert(Mailbox::default());
        world.resources.insert(DialogueUi::new(
            self.config.font.take(),
            Settings::default(),
            self.config.keyboard,
        ));
        let bell = world
            .resources
            .expect_mut::<Assets<AudioClip>>()
            .add(AudioBytes {
                bytes: Arc::from(
                    include_bytes!("../../../../../../assets/demo/blip.ogg").as_slice(),
                ),
                kind: AudioKind::Ogg,
            });
        world.resources.insert(Host {
            chapter: self.chapter.clone(),
            session,
            local: None,
            seen: BTreeSet::new(),
            slot: None,
            bell,
            outbox,
        });
        world.resources.remove::<Start>();
        let cmds = world.resources.expect_mut::<SceneCommands>();
        cmds.replace(FieldScene);
        cmds.push(ReadingScene {
            freeze: self.config.freeze,
            block_updates: false,
        });
        Ok(())
    }
}
impl Scene for Startup {
    fn name(&self) -> &'static str {
        "Profile"
    }
    fn freezes_simulation(&self) -> bool {
        true
    }
    fn on_exit(&mut self, world: &mut World) {
        if world.resources.remove::<Start>().is_some() {
            close(world)
        }
    }
    fn on_pause(&mut self, world: &mut World) {
        let start = world.resources.expect_mut::<Start>();
        start.covered = true;
        start.create = false;
    }
    fn on_resume(&mut self, world: &mut World) {
        world.resources.expect_mut::<Start>().covered = false;
        if let Some(worker) = world.resources.get::<Worker>() {
            worker.root.request_repaint();
        }
    }
    fn update(&mut self, world: &mut World) {
        if let Err(error) = self.step(world) {
            world.resources.expect_mut::<Start>().error = Some(error);
        }
    }
    fn ui(&mut self, world: &mut World, ctx: &Context) {
        if world.resources.expect::<AppExit>().requested
            || ctx.input(|i| i.viewport().close_requested())
        {
            return;
        }
        if let Some(path) = self.path.take() {
            ctx.plugin_or_default::<RootPass>();
            match Worker::start(ctx).and_then(|mut worker| {
                worker.send(Job::Open(path, self.chapter.clone()), None)?;
                Ok(worker)
            }) {
                Ok(worker) => {
                    world.resources.insert(worker);
                }
                Err(e) => world.resources.expect_mut::<Start>().error = Some(e),
            }
        }
        if !self.fonts {
            self.fonts = true;
            ctx.set_fonts(crate::dialogue::font::definitions(
                self.config.font.as_ref(),
            ));
            ctx.request_discard("安装正文字体");
            ctx.request_repaint();
            return;
        }
        let start = world.resources.expect_mut::<Start>();
        let empty = start.empty.is_some() && start.error.is_none();
        let mut quit = false;
        egui::Window::new(TITLE)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .max_width((ctx.content_rect().width() - 48.).clamp(100., 460.))
            .max_height((ctx.content_rect().height() - 60.).max(60.))
            .vscroll(true)
            .show(ctx, |ui| {
                if start.covered {
                    ui.disable();
                }
                ui.label(start.error.map(diagnostic).unwrap_or(if empty {
                    EMPTY
                } else {
                    CHECKING
                }));
                ui.push_id(empty, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if empty && ui.button(CREATE).clicked() {
                            start.create = true;
                            ctx.request_repaint();
                        }
                        quit = ui.button(if empty { "取消" } else { "退出" }).clicked();
                    })
                });
                ui.separator();
                ui.label(INFO);
            });
        if quit {
            world.resources.expect_mut::<AppExit>().requested = true;
            close(world);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
pub(in crate::dialogue) fn test_app(path: PathBuf, config: DialogueConfig) -> App {
    assemble_profile(path, chapter().unwrap(), config)
}
#[cfg(test)]
pub(in crate::dialogue) fn test_create(world: &mut World) {
    let start = world.resources.expect_mut::<Start>();
    assert!(start.empty.is_some(), "{:?}", start.error);
    start.create = true;
}
