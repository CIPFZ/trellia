//! 可交互中文对话框示例（K1～K3，ADR-031）：《雾里的回信》。
//!
//! 分层：`segment` 字素与断行类别 → `layout` 段落排版 → `reader` 阅读状态 →
//! `shaping` egui 实测与网格截断 → `widget` 控件与输入 → 本模块的宿主场景。
//! 前四层不引用窗口，纯逻辑测试使用固定度量和受控时间。
//!
//! 背景是一个带计数器的可点击区域（游戏层，DrawList）；前景是说话人、正文、翻页提示、
//! 选择按钮、历史和阅读设置（egui）。
//!
//! 不负责：剧情运行时、存档回溯、配音、角色动画、编辑器、通用 UI 框架和输入法编辑控件。

mod font;
mod layout;
mod reader;
mod segment;
mod shaping;
mod story;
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

/// 示例配置。对应 UC-11、UC-25。
#[derive(Clone, Debug)]
pub struct DialogueConfig {
    /// 正文字体；`None` 时只用 egui 默认字体（中文显示为缺字框，仅供逻辑测试）。
    pub font: Option<BodyFont>,
    /// 阅读时冻结模拟并允许窗口静止等待（ADR-025 `WhenFrozen`）。
    pub freeze: bool,
}

impl Default for DialogueConfig {
    fn default() -> Self {
        Self {
            font: None,
            freeze: true,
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
        let presses: Vec<Vec2> = world
            .resources
            .expect::<Input>()
            .presses(MouseButton::Left)
            .collect();
        let field = world.resources.expect_mut::<Field>();
        for p in presses {
            field.presses += 1;
            if COUNTER_RECT.contains(p) {
                field.hits += 1;
            }
        }
    }
    fn draw(&mut self, world: &mut World) {
        let field = *world.resources.expect::<Field>();
        let list = world.resources.expect_mut::<DrawList>();
        list.rect(
            Layer::BACKGROUND,
            Rect::from_min_size(Vec2::ZERO, LOGICAL),
            Color::from_hex(0x1B_2433),
        );
        list.rect(Layer::WORLD, COUNTER_RECT, Color::from_hex(0x2E_4A62));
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
            format!("模拟步 {}", field.ticks),
            22.0,
            Color::from_hex(0xA0_B4C8),
            TextAlign::Center,
        );
    }
}

struct ReadingScene {
    freeze: bool,
}

impl Scene for ReadingScene {
    fn name(&self) -> &'static str {
        "Reading"
    }
    fn blocks_update_below(&self) -> bool {
        false
    }
    fn freezes_simulation(&self) -> bool {
        self.freeze
    }
    // 宿主：消费意图并交付下一等待点。每个外帧一次。
    fn update(&mut self, world: &mut World) {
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
        .insert_resource(DialogueUi::new(config.font, Settings::default()));
    if config.freeze {
        app.insert_resource(RepaintPolicy::WhenFrozen);
    }
    app.add_plugin(ScenePlugin::new(FieldScene));
    app.world_mut()
        .resources
        .expect_mut::<SceneCommands>()
        .push(ReadingScene {
            freeze: config.freeze,
        });
    app
}
