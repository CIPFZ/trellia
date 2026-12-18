//! 可交互中文对话框示例（K1～K3，ADR-031）：《雾里的回信》。
//!
//! 分层：`segment` 字素与断行类别 → `layout` 段落排版 → `reader` 阅读状态 →
//! `shaping` egui 实测与网格截断 → `widget` 控件与输入 → 本模块的宿主场景。
//! 前四层不引用窗口，纯逻辑测试使用固定度量和受控时间。
//!
//! 背景是一个带计数器的可点击区域（游戏层，DrawList）；前景是说话人、正文、翻页提示、
//! 选择按钮、历史和阅读设置（egui）。
//!
//! 可选 story 模式接入 trellia-story（UC-83、UC-84），提供进程内保存、恢复、回溯与跳过。
//! 试读模式只使用启动时校验的独立章，存读与已读均不跨窗口。
//! 内置章可使用手动存档槽（UC-85）或独立的本地游戏资料（UC-86），两者目录和进度互不共用。
//! 不负责跨设备同步、配音、角色动画、编辑器、通用 UI 框架和输入法编辑控件。

mod font;
mod layout;
mod reader;
mod segment;
mod shaping;
mod story;
#[cfg(feature = "story")]
mod story_host;
#[cfg(feature = "story")]
pub use story_host::{Launch, build_game_profile_app, build_story_app, build_story_app_with};
mod widget;

#[cfg(test)]
mod tests;

pub use font::{BodyFont, FONT_ENV, FontError, FontSource};

use trellia::egui_backend::RepaintPolicy;
use trellia::prelude::*;

use story::Story;
use widget::{DialogueUi, Mailbox, Settings};

/// 设计分辨率。
pub const LOGICAL: Vec2 = Vec2::new(1280.0, 720.0);

/// 背景可点击区域（逻辑坐标）。对应 UC-40。
pub const COUNTER_RECT: Rect = Rect {
    min: Vec2::new(80.0, 70.0),
    max: Vec2::new(1200.0, 400.0),
};

/// 对话期间的键盘归属，由宿主决定，与模拟暂停、阅读时钟相互独立（ADR-031 第 9 条）。
/// 对应 UC-40～42。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardPolicy {
    /// 视觉小说式：没有其他控件持有焦点时，对话框收回键盘，回车、空格总归对话。
    #[default]
    Exclusive,
    /// 非阻塞对白：对话框不主动取得键盘，按键照常交给游戏；只有模态历史打开期间临时持有。
    /// 对话用鼠标推进。
    Shared,
}

/// 示例配置。对应 UC-11、UC-25。
#[derive(Clone, Debug)]
pub struct DialogueConfig {
    /// 正文字体；`None` 时只用 egui 默认字体（中文显示为缺字框，仅供逻辑测试）。
    pub font: Option<BodyFont>,
    /// 阅读时冻结模拟并允许窗口静止等待（ADR-025 `WhenFrozen`）。
    pub freeze: bool,
    /// 键盘归属。
    pub keyboard: KeyboardPolicy,
}

impl Default for DialogueConfig {
    fn default() -> Self {
        Self {
            font: None,
            freeze: true,
            keyboard: KeyboardPolicy::Exclusive,
        }
    }
}

/// 字体验证需要覆盖的全部固定文案（对白、说话人与选项）。界面符号由默认字体回退。对应 UC-25。
#[must_use]
pub fn required_text() -> String {
    story::script_text()
}

/// 背景游戏层的状态：点击计数与模拟步数。对应 UC-11、UC-40。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    /// 落在可点击区域内的游戏按下次数。
    pub hits: u32,
    /// 游戏收到的全部左键按下次数（含区域外）。
    pub presses: u32,
    /// 已执行的固定步数。
    pub ticks: u64,
    /// 游戏收到的键盘按下次数。
    pub keys: u32,
}

/// 故事进度：走过的对白与已到达的结局，供原生验收脚本核对（UC-40）。
pub fn progress(world: &World) -> (Vec<&'static str>, Option<&'static str>) {
    world
        .resources
        .get::<Story>()
        .map(|s| (s.path.clone(), s.ending()))
        .unwrap_or_default()
}

struct FieldScene;

impl Scene for FieldScene {
    fn name(&self) -> &'static str {
        "Field"
    }
    fn fixed_update(&mut self, world: &mut World) {
        world.resources.expect_mut::<Field>().ticks += 1;
    }
    fn update(&mut self, world: &mut World) {
        let input = world.resources.expect::<Input>();
        let presses: Vec<Vec2> = input.presses(MouseButton::Left).collect();
        let keys = input
            .events()
            .iter()
            .filter(|e| matches!(e, GameInputEvent::KeyPressed(_)))
            .count() as u32;
        #[cfg(feature = "story")]
        let keys = if let Some(m) = world.resources.get::<story_host::StoryMailbox>() {
            if m.history || m.blocked() || m.modal() {
                return;
            }
            if m.blocks_field_keys() { 0 } else { keys }
        } else {
            keys
        };
        let field = world.resources.expect_mut::<Field>();
        field.keys += keys;
        for p in presses {
            field.presses += 1;
            if COUNTER_RECT.contains(p) {
                field.hits += 1;
            }
        }
    }
    fn draw(&mut self, world: &mut World) {
        #[cfg(feature = "story")]
        let choosing = story_host::choosing(world);
        let field = *world.resources.expect::<Field>();
        let list = world.resources.expect_mut::<DrawList>();
        list.rect(
            Layer::BACKGROUND,
            Rect::from_min_size(Vec2::ZERO, LOGICAL),
            Color::from_hex(0x1B_2433),
        );
        list.rect(Layer::WORLD, COUNTER_RECT, Color::from_hex(0x2E_4A62));
        // 正式选择按钮覆盖计数区域，保留底板和交互，避免按钮间露出半行字。
        #[cfg(feature = "story")]
        if choosing {
            return;
        }
        list.text_aligned(
            Layer::OVERLAY,
            Vec2::new(640.0, 200.0),
            format!("背景点击 {}", field.hits),
            40.0,
            Color::WHITE,
            TextAlign::Center,
        );
        list.text_aligned(
            Layer::OVERLAY,
            Vec2::new(640.0, 260.0),
            format!("模拟步 {} · 游戏按键 {}", field.ticks, field.keys),
            22.0,
            Color::from_hex(0xA0_B4C8),
            TextAlign::Center,
        );
    }
}

struct ReadingScene {
    freeze: bool,
    block_updates: bool,
}

impl Scene for ReadingScene {
    fn name(&self) -> &'static str {
        "Reading"
    }
    fn blocks_update_below(&self) -> bool {
        self.block_updates
    }
    fn freezes_simulation(&self) -> bool {
        self.freeze
    }
    // 本示例的阅读层上方只允许模态场景。栈顶被替换不会触发本层恢复。
    #[cfg(feature = "story")]
    fn on_pause(&mut self, world: &mut World) {
        story_host::cover(world, true)
    }
    #[cfg(feature = "story")]
    fn on_resume(&mut self, world: &mut World) {
        story_host::cover(world, false)
    }
    #[cfg(feature = "story")]
    fn on_exit(&mut self, world: &mut World) {
        story_host::exit(world)
    }
    // 宿主：消费意图并交付下一等待点。每个外帧一次。
    fn update(&mut self, world: &mut World) {
        #[cfg(feature = "story")]
        if world.resources.contains::<story_host::StoryMailbox>() {
            story_host::update(world);
            return;
        }
        let Some(mut mailbox) = world.resources.remove::<Mailbox>() else {
            return;
        };
        let story = world.resources.expect_mut::<Story>();
        if std::mem::take(&mut mailbox.restart) {
            story.restart();
        }
        for intent in std::mem::take(&mut mailbox.intents) {
            story.handle(&intent);
        }
        mailbox.deliveries.extend(story.take_outbox());
        world.resources.insert(mailbox);
    }
    fn ui(&mut self, world: &mut World, ctx: &trellia::egui::Context) {
        widget::dialogue_ui(world, ctx);
    }
}

/// 组装示例 App：背景场景 + 阅读覆盖层。对应 UC-11、UC-20、UC-25、UC-40～42、UC-61。
#[must_use]
pub fn build_app(config: DialogueConfig) -> App {
    let mut app = App::new();
    app.add_plugin(GfxPlugin::new(LOGICAL))
        .insert_resource(Field::default())
        .insert_resource(Story::new())
        .insert_resource(Mailbox::default())
        .insert_resource(DialogueUi::new(
            config.font,
            Settings::default(),
            config.keyboard,
        ));
    if config.freeze {
        app.insert_resource(RepaintPolicy::WhenFrozen);
    }
    app.add_plugin(ScenePlugin::new(FieldScene));
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(ReadingScene {
            freeze: config.freeze,
            block_updates: false,
        });
    app
}
