//! 对话框的回放与真实字体测试。
//!
//! 回放测试经 `HeadlessRunner::frame_ui` 注入原始 egui 事件，时间全部来自受控的 dt。
//! 真实字体测试在找不到系统中文字体时提示后跳过（`TRELLIA_DIALOGUE_FONT` 可指定）。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use trellia::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use trellia::prelude::*;

use super::font::{BodyFont, FONT_ENV, FontSource};
use super::reader::{Choice, Choices, Delivery, Intent, IntentKind, Phase};
use super::story::Story;
use super::widget::{DialogueUi, Mailbox, Target};
use super::{DialogueConfig, Field, KeyboardPolicy, build_app};

/// 背景可点击区域中，不被设置窗口、选项和对话框遮挡的一点（逻辑坐标）。
const BACKGROUND: Vec2 = Vec2::new(1100.0, 150.0);

struct ForceDiscard(bool);

// 测试用 UI 回调：要求 egui 丢弃首遍并重排，验证多遍布局不重复推进。
fn discard_hook(world: &mut World, ctx: &egui::Context) {
    if world.resources.get::<ForceDiscard>().is_some_and(|f| f.0) && ctx.current_pass_index() == 0 {
        ctx.request_discard("测试：强制多遍");
    }
}

/// 测试用编辑控件：存在该资源时在右上角显示一个单行输入框。
#[derive(Default)]
struct TestEditor {
    text: String,
    rect: Option<egui::Rect>,
}

fn editor_hook(world: &mut World, ctx: &egui::Context) {
    let Some(mut editor) = world.resources.remove::<TestEditor>() else {
        return;
    };
    egui::Area::new(egui::Id::new("test-editor"))
        .fixed_pos(Pos2::new(940.0, 20.0))
        .show(ctx, |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut editor.text).desired_width(200.0));
            editor.rect = Some(r.rect);
        });
    world.resources.insert(editor);
}

/// 测试用：存在时在对话框绘制之后的同一遍里再请求一次面板焦点（只一次）。
/// egui 会因此重建焦点控件，面板此前设置的锁定过滤器随之清空。
struct Refocus;

fn refocus_hook(world: &mut World, ctx: &egui::Context) {
    if world.resources.remove::<Refocus>().is_some() {
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(super::widget::PANEL_ID)));
    }
}

struct Harness {
    run: HeadlessRunner,
    /// 窗口物理像素尺寸。
    window: (f32, f32),
    ppp: f32,
    dt: f32,
    trace: String,
    steps: u32,
}

fn key(k: Key, pressed: bool, repeat: bool) -> Event {
    Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat,
        modifiers: Modifiers::NONE,
    }
}

fn button(p: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn press(p: Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(p), button(p, true)]
}

fn click_events(p: Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(p), button(p, true), button(p, false)]
}

impl Harness {
    fn with(config: DialogueConfig, window: (f32, f32), ppp: f32, dt: f32) -> Self {
        let mut h = Self::bare(config, window, ppp, dt);
        // 安装字体、应用首个交付并建立命中区域。
        h.idle(3);
        h
    }

    fn bare(config: DialogueConfig, window: (f32, f32), ppp: f32, dt: f32) -> Self {
        let mut app = build_app(config);
        app.insert_resource(ForceDiscard(false));
        trellia::scene::add_ui_hook(&mut app, discard_hook);
        trellia::scene::add_ui_hook(&mut app, editor_hook);
        trellia::scene::add_ui_hook(&mut app, refocus_hook);
        Self {
            run: trellia::run_headless(app),
            window,
            ppp,
            dt,
            trace: String::new(),
            steps: 0,
        }
    }

    fn new() -> Self {
        Self::with(DialogueConfig::default(), (1280.0, 720.0), 1.0, 1.0 / 60.0)
    }

    fn raw(&self, events: Vec<Event>) -> RawInput {
        let size = egui::vec2(self.window.0, self.window.1) / self.ppp;
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
            events,
            focused: true,
            ..RawInput::default()
        };
        raw.viewports
            .entry(raw.viewport_id)
            .or_default()
            .native_pixels_per_point = Some(self.ppp);
        raw
    }

    fn step(&mut self, events: Vec<Event>) {
        let raw = self.raw(events);
        self.run.frame_ui(raw, self.dt);
        self.steps += 1;
    }

    fn idle(&mut self, n: u32) {
        for _ in 0..n {
            self.step(Vec::new());
        }
    }

    fn tap(&mut self, k: Key) {
        self.step(vec![key(k, true, false), key(k, false, false)]);
    }

    fn click(&mut self, p: Pos2) {
        self.step(click_events(p));
    }

    fn world(&self) -> &World {
        self.run.app().world()
    }

    fn world_mut(&mut self) -> &mut World {
        self.run.app_mut().world_mut()
    }

    fn ui(&self) -> &DialogueUi {
        self.world().resources.expect::<DialogueUi>()
    }

    fn ui_mut(&mut self) -> &mut DialogueUi {
        self.world_mut().resources.expect_mut::<DialogueUi>()
    }

    fn story(&self) -> &Story {
        self.world().resources.expect::<Story>()
    }

    fn field(&self) -> Field {
        *self.world().resources.expect::<Field>()
    }

    fn phase(&self) -> Phase {
        self.ui().reader.phase()
    }

    fn shown(&self) -> u32 {
        self.ui().reader.shown()
    }

    fn rect(&self, t: Target) -> egui::Rect {
        self.ui()
            .target_rect(t)
            .unwrap_or_else(|| panic!("没有目标 {t:?}"))
    }

    fn body(&self) -> Pos2 {
        self.rect(Target::Body).center()
    }

    fn choice(&self, index: usize) -> Pos2 {
        let visit = self.ui().reader.choices().expect("没有选项").visit;
        self.rect(Target::Choice { visit, index }).center()
    }

    /// 逻辑坐标 → egui 点（经视口缩放与黑边）。
    fn logical(&self, p: Vec2) -> Pos2 {
        let px = self.world().resources.expect::<Viewport>().logical_to_px(p);
        Pos2::new(px.x / self.ppp, px.y / self.ppp)
    }

    /// 记录一行回放轨迹：动作次数、可见范围和背景计数。
    fn note(&mut self, label: &str) {
        let (phase, page, shown) = {
            let r = &self.ui().reader;
            (r.phase(), r.page(), r.shown())
        };
        let c = self.ui().reader.counts;
        let f = self.field();
        let line = self.ui().reader.line().map_or("-", |l| l.id);
        let _ = writeln!(
            self.trace,
            "{:>4} {label:<18} {line} {phase:?} page={page} shown={shown} \
             completes={} turns={} advances={} choices={} ignored={} hits={} presses={}",
            self.steps,
            c.completes,
            c.page_turns,
            c.advances,
            c.choices,
            c.ignored,
            f.hits,
            f.presses
        );
    }

    /// 用回车读到下一个选择点或结局。
    fn read_on(&mut self) {
        for _ in 0..400 {
            match self.phase() {
                Phase::Choice | Phase::Ended => return,
                Phase::Reveal | Phase::Full => self.tap(Key::Enter),
                Phase::Pending | Phase::Idle => self.idle(1),
            }
        }
        panic!("没有到达选择点或结局：{:?}", self.phase());
    }

    /// 等到阶段离开 Pending（交付往返一帧）。
    fn settle(&mut self) {
        for _ in 0..4 {
            if !matches!(self.phase(), Phase::Pending | Phase::Idle) {
                return;
            }
            self.idle(1);
        }
    }

    fn report(&self, name: &str) {
        deliver_report(&format!("{name}.log"), &self.trace);
    }
}

/// 明确要求输出报告的目录（环境变量，非空才算要求）。
const REPORT_ENV: &str = "TRELLIA_DIALOGUE_REPORT";

fn report_dir() -> Option<PathBuf> {
    std::env::var_os(REPORT_ENV)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// 写入一份报告。目录创建与文件写入的失败都如实返回。
fn write_report(dir: &Path, file: &str, content: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file);
    std::fs::write(&path, content)?;
    Ok(path)
}

/// 要求了报告时必须写成，否则测试失败；未要求时什么也不做。
fn deliver_report(file: &str, content: &str) {
    if let Some(dir) = report_dir()
        && let Err(e) = write_report(&dir, file, content)
    {
        panic!(
            "{REPORT_ENV} 要求的报告写入失败 {}: {e}",
            dir.join(file).display()
        );
    }
}

/// 测试专用的临时目录（位于工作区 target 下），每个测试一个子目录。
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/k-dialogue-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试目录");
    dir
}

#[test]
fn replay_complete_turn_choose_history_and_pass_through() {
    let mut h = Harness::new();
    assert_eq!(h.ui().reader.line().map(|l| l.id), Some("S1"));
    assert_eq!(h.phase(), Phase::Reveal);
    h.note("start");

    // 逐字中点击对话框：只补全本页，背景不计数。
    h.idle(6);
    let partial = h.shown();
    assert!(partial > 0 && partial < h.ui().reader.layout().pages[0].graphemes);
    h.click(h.body());
    h.note("click body");
    assert_eq!(h.phase(), Phase::Full);
    assert_eq!(h.ui().reader.counts.completes, 1);
    assert_eq!(
        h.field(),
        Field {
            ticks: h.field().ticks,
            ..Field::default()
        }
    );

    // 背景点击照常计数，不影响对话。
    let bg = h.logical(BACKGROUND);
    h.click(bg);
    h.note("click background");
    assert_eq!((h.field().hits, h.field().presses), (1, 1));
    assert_eq!(h.phase(), Phase::Full);

    // 按住回车：首次按下推进到 C1，自动重复不再推进。
    h.step(vec![key(Key::Enter, true, false)]);
    h.note("enter");
    assert_eq!(h.ui().reader.counts.advances, 1);
    for _ in 0..3 {
        h.step(vec![key(Key::Enter, true, true)]);
    }
    h.step(vec![key(Key::Enter, false, false)]);
    h.settle();
    h.note("repeat");
    assert_eq!(h.phase(), Phase::Choice);
    assert_eq!(h.ui().reader.counts.advances, 1);
    assert!(h.ui().stats.repeats >= 1);

    // Tab / 方向键切焦点，回车选择“先去渡口”。
    h.tap(Key::Tab);
    assert_eq!(h.ui().reader.focus(), 1);
    h.tap(Key::ArrowUp);
    assert_eq!(h.ui().reader.focus(), 0);
    h.tap(Key::ArrowDown);
    h.tap(Key::Enter);
    h.settle();
    h.note("choose leave");
    assert_eq!(h.story().path, ["S1", "S3"]);
    assert!(!h.story().lit());

    // 历史：打开后暂停逐字，点击被模态层拦截，Esc 返回后继续。
    h.idle(8);
    let body = h.body();
    h.tap(Key::H);
    assert!(h.ui().reader.history_open());
    let frozen = h.shown();
    assert!(frozen > 0);
    h.idle(30);
    h.click(body);
    h.tap(Key::Enter);
    h.note("history");
    assert_eq!(h.shown(), frozen);
    assert_eq!(h.phase(), Phase::Reveal);
    assert_eq!(h.field().presses, 1, "历史层下的点击不穿透");
    assert!(h.ui().stats.history_laid > 0);
    h.tap(Key::Escape);
    assert!(!h.ui().reader.history_open());
    h.idle(10);
    h.note("history closed");
    assert!(h.shown() > frozen);

    // 历史按钮与返回按钮（指针）。
    h.click(h.rect(Target::HistoryOpen).center());
    assert!(h.ui().reader.history_open());
    h.click(h.rect(Target::HistoryClose).center());
    assert!(!h.ui().reader.history_open());

    // 读到 C2：未点灯时只有漂流瓶；外来、过期意图被拒绝且不改变位置。
    h.read_on();
    h.note("C2");
    let options: Vec<&str> = h
        .ui()
        .reader
        .choices()
        .unwrap()
        .options
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(options, ["bottle"]);
    let visit = h.ui().reader.choices().unwrap().visit;
    let rejected = h.story().rejected;
    h.world_mut()
        .resources
        .expect_mut::<Mailbox>()
        .intents
        .push(Intent {
            point: "C2",
            visit: visit - 1,
            seq: 999,
            kind: IntentKind::Choose("signal"),
        });
    h.idle(2);
    assert_eq!(h.story().rejected, rejected + 1);
    assert_eq!(h.phase(), Phase::Choice);
    h.click(h.choice(0));
    h.read_on();
    h.note("end");
    assert_eq!(h.ui().reader.ending(), Some("E2"));
    assert_eq!(h.story().path, ["S1", "S3", "S4", "S6"]);

    // 重新开始。
    h.click(h.rect(Target::Restart).center());
    h.idle(2);
    assert_eq!(h.ui().reader.line().map(|l| l.id), Some("S1"));
    assert_eq!(h.field().hits, 1);
    h.note("restart");
    h.report("replay_main");
}

#[test]
fn replay_page_turns_in_a_small_box() {
    let mut h = Harness::new();
    {
        let ui = h.ui_mut();
        ui.settings.width = 0.4;
        ui.settings.font_size = 40.0;
    }
    h.idle(2);
    let pages = h.ui().reader.layout().pages.len();
    assert!(pages >= 2, "大字号窄框应分页：{pages}");
    h.note("small box");
    for page in 0..pages {
        assert_eq!(h.ui().reader.page(), page);
        assert_eq!(h.phase(), Phase::Reveal);
        h.tap(Key::Space);
        assert_eq!(h.phase(), Phase::Full);
        h.tap(Key::Space);
        h.note("turn");
    }
    let c = h.ui().reader.counts;
    assert_eq!(
        (c.completes, c.page_turns, c.advances),
        (pages as u32, pages as u32 - 1, 1)
    );
    h.settle();
    assert_eq!(h.phase(), Phase::Choice);
    h.report("replay_pages");
}

fn shared() -> Harness {
    Harness::with(
        DialogueConfig {
            keyboard: KeyboardPolicy::Shared,
            ..DialogueConfig::default()
        },
        (1280.0, 720.0),
        1.0,
        1.0 / 60.0,
    )
}

#[test]
fn exclusive_keyboard_never_reaches_the_game() {
    let mut h = Harness::new();
    for k in [
        Key::Space,
        Key::Enter,
        Key::H,
        Key::Escape,
        Key::Tab,
        Key::Enter,
    ] {
        h.tap(k);
    }
    h.read_on();
    h.tap(Key::Enter);
    h.settle();
    assert_eq!(h.field().keys, 0);
    assert!(h.ui().reader.counts.choices >= 1);
}

#[test]
fn shared_keyboard_goes_to_game_and_pointer_drives_dialogue() {
    let mut h = shared();
    h.tap(Key::Enter);
    h.tap(Key::Space);
    assert_eq!(h.field().keys, 2, "按键交给游戏");
    assert_eq!(h.ui().reader.counts, Default::default(), "对话不响应");
    assert_eq!(h.phase(), Phase::Reveal);

    // 鼠标推进对话；点击对话框不会把键盘拿走。
    h.click(h.body());
    assert_eq!(h.ui().reader.counts.completes, 1);
    h.tap(Key::Enter);
    assert_eq!(h.field().keys, 3);
    assert_eq!(h.phase(), Phase::Full);

    // 模态历史期间临时持有键盘：Esc 只关闭历史，游戏收不到。
    h.click(h.rect(Target::HistoryOpen).center());
    h.idle(1);
    assert!(h.ui().reader.history_open());
    h.tap(Key::Escape);
    assert!(!h.ui().reader.history_open());
    assert_eq!(h.field().keys, 3, "Esc 只产生一次操作");
    // 返回后交还键盘。
    h.idle(1);
    h.tap(Key::Enter);
    assert_eq!(h.field().keys, 4);
    assert_eq!(h.phase(), Phase::Full);
    assert_eq!(h.ui().reader.counts.advances, 0);
}

#[test]
fn focused_editor_takes_keyboard_priority_then_returns_it() {
    let mut h = Harness::new();
    h.world_mut().resources.insert(TestEditor::default());
    h.idle(2);
    let field = h
        .world()
        .resources
        .expect::<TestEditor>()
        .rect
        .unwrap()
        .center();
    h.click(field);
    h.step(vec![
        Event::Text("你好".into()),
        key(Key::Enter, true, false),
        key(Key::Enter, false, false),
        key(Key::Space, true, false),
        key(Key::Space, false, false),
    ]);
    assert_eq!(h.world().resources.expect::<TestEditor>().text, "你好");
    assert_eq!(
        h.ui().reader.counts,
        Default::default(),
        "编辑框持有焦点时对话不响应"
    );
    assert_eq!((h.field().keys, h.field().presses), (0, 0), "游戏也收不到");

    // 单行编辑框在回车时交出焦点，帧末焦点回到对话框：之后的 Esc 既不交给游戏，也不改变对话。
    h.tap(Key::Escape);
    assert_eq!(h.ui().reader.counts, Default::default());
    assert_eq!(h.field().keys, 0);
    h.idle(1);
    h.tap(Key::Enter);
    assert_eq!(
        h.ui().reader.counts.completes,
        1,
        "焦点回到对话框后回车只生效一次"
    );
    assert_eq!(h.field().keys, 0);
}

#[test]
fn panel_keeps_navigation_keys_after_focus_is_rebuilt_mid_pass() {
    let mut h = Harness::new();
    h.read_on();
    assert_eq!(h.phase(), Phase::Choice);
    // 焦点控件在面板绘制之后被重建；帧末重新锁定，下一帧的 Tab 仍归面板，egui 不把焦点移走。
    h.world_mut().resources.insert(Refocus);
    h.idle(1);
    h.tap(Key::Tab);
    assert_eq!(h.ui().reader.focus(), 1);
    h.tap(Key::Enter);
    h.settle();
    assert_eq!(h.story().path, ["S1", "S3"], "Tab 之后回车选中第二项");
    assert_eq!(h.field().keys, 0);
}

#[test]
fn focus_loss_and_restore_do_not_misfire() {
    let mut h = Harness::new();
    // 按住回车：首次按下补全本页。
    h.step(vec![key(Key::Enter, true, false)]);
    assert_eq!(h.ui().reader.counts.completes, 1);
    // 失焦期间与恢复后的自动重复都不推进。
    h.step(vec![Event::WindowFocused(false)]);
    h.step(vec![key(Key::Enter, true, true)]);
    h.step(vec![
        Event::WindowFocused(true),
        key(Key::Enter, true, true),
    ]);
    h.step(vec![key(Key::Enter, false, false)]);
    let c = h.ui().reader.counts;
    assert_eq!((c.completes, c.advances), (1, 0));
    // 恢复后新的按下照常生效一次。
    h.tap(Key::Enter);
    assert_eq!(h.ui().reader.counts.advances, 1);
    assert_eq!(h.field().keys, 0);
}

#[test]
fn every_branch_is_reachable_by_pointer() {
    let table = [
        ("light", "signal", ["S1", "S2", "S4", "S5"], "E1"),
        ("light", "bottle", ["S1", "S2", "S4", "S6"], "E2"),
        ("leave", "bottle", ["S1", "S3", "S4", "S6"], "E2"),
    ];
    for (c1, c2, path, ending) in table {
        let mut h = Harness::new();
        for want in [c1, c2] {
            h.read_on();
            let index = h
                .ui()
                .reader
                .choices()
                .unwrap()
                .options
                .iter()
                .position(|c| c.id == want)
                .unwrap();
            h.click(h.choice(index));
        }
        h.read_on();
        assert_eq!(h.ui().reader.ending(), Some(ending));
        assert_eq!(h.story().path, path);
        assert_eq!(h.field().presses, 0, "{c1}/{c2}: 对话内点击不穿透");
    }
}

#[test]
fn stale_presses_are_cancelled() {
    let mut h = Harness::new();
    h.read_on();
    let cancelled = h.ui().stats.cancelled;

    // 按下后失焦，再释放：不选择。
    h.step(press(h.choice(0)));
    h.step(vec![Event::WindowFocused(false)]);
    h.step(vec![Event::WindowFocused(true), button(h.choice(0), false)]);
    assert_eq!(h.phase(), Phase::Choice);

    // 按在选项 0，释放在选项 1：不选择。
    h.step(press(h.choice(0)));
    let other = h.choice(1);
    h.step(vec![Event::PointerMoved(other), button(other, false)]);
    assert_eq!(h.phase(), Phase::Choice);

    // 按下后窗口尺寸变化，在旧位置释放：不选择。
    h.step(press(h.choice(0)));
    let old = h.choice(0);
    h.window = (1000.0, 720.0);
    h.step(vec![button(old, false)]);
    assert_eq!(h.phase(), Phase::Choice);

    // 尺寸变化当帧的按下被忽略，之后正常。
    h.window = (1280.0, 720.0);
    h.step(click_events(old));
    assert_eq!(h.phase(), Phase::Choice);
    assert!(h.ui().stats.unstable_presses >= 1);
    assert_eq!(h.ui().reader.counts.choices, 0);
    assert!(h.ui().stats.cancelled >= cancelled + 3);
    h.click(h.choice(0));
    assert_eq!(h.ui().reader.counts.choices, 1);

    // 按下后状态改变（新的等待点），旧按下作废。
    h.settle();
    assert_eq!(h.phase(), Phase::Reveal);
    let completes = h.ui().reader.counts.completes;
    h.step(press(h.body()));
    h.tap(Key::Enter);
    h.step(vec![button(h.body(), false)]);
    assert_eq!(h.ui().reader.counts.completes, completes + 1);
    assert_eq!(h.phase(), Phase::Full);
    assert_eq!(h.field().presses, 0);
}

#[test]
fn multipass_layout_does_not_repeat_actions() {
    let mut h = Harness::new();
    h.world_mut().resources.expect_mut::<ForceDiscard>().0 = true;
    let (passes, frames) = (h.ui().stats.passes, h.ui().stats.frames);
    h.click(h.body());
    h.tap(Key::Enter);
    h.idle(3);
    let s = h.ui().stats;
    assert!(
        s.passes - passes >= 2 * (s.frames - frames),
        "每个外帧至少两遍"
    );
    let c = h.ui().reader.counts;
    assert_eq!((c.completes, c.advances), (1, 1));
    assert_eq!(h.story().accepted, 1);
    assert_eq!(h.phase(), Phase::Choice);
}

#[test]
fn independent_inputs_in_one_frame_both_apply() {
    let mut h = Harness::new();
    let p = h.body();
    let mut events = click_events(p);
    events.extend(click_events(p));
    h.step(events);
    let c = h.ui().reader.counts;
    assert_eq!((c.completes, c.advances), (1, 1));

    let mut h = Harness::new();
    h.step(vec![
        key(Key::Space, true, false),
        key(Key::Space, false, false),
        key(Key::Enter, true, false),
        key(Key::Enter, false, false),
    ]);
    let c = h.ui().reader.counts;
    assert_eq!((c.completes, c.advances), (1, 1));
}

#[test]
fn layout_follows_visible_rect_at_scales_and_letterbox() {
    for ppp in [1.0, 1.5, 2.0] {
        for (w, hgt) in [
            (1280.0, 720.0),
            (1600.0, 720.0),
            (1280.0, 960.0),
            (640.0, 720.0),
        ] {
            let window = (w * ppp, hgt * ppp);
            let mut h = Harness::with(DialogueConfig::default(), window, ppp, 1.0 / 60.0);
            let vp = *h.world().resources.expect::<Viewport>();
            let min = vp.offset_px / ppp;
            let size = vp.logical_size * vp.scale / ppp;
            let visible =
                egui::Rect::from_min_size(Pos2::new(min.x, min.y), egui::vec2(size.x, size.y));
            let panel = h.rect(Target::Body);
            assert!(
                visible.expand(0.5).contains_rect(panel),
                "ppp={ppp} {w}x{hgt}: {panel:?} 不在 {visible:?}"
            );
            // 每行都不超过正文区宽度。
            let lay = h.ui().reader.layout().clone();
            assert!(
                lay.lines
                    .iter()
                    .all(|l| l.overflow || l.width <= panel.width())
            );
            h.click(h.body());
            assert_eq!(h.phase(), Phase::Full, "ppp={ppp} {w}x{hgt}");
            // 黑边上的点击不归对话框，也不在游戏画面内。
            let bg = h.logical(BACKGROUND);
            h.click(bg);
            assert_eq!(h.field().hits, 1, "ppp={ppp} {w}x{hgt}");
        }
    }
}

#[test]
fn long_choices_wrap_instead_of_overflowing() {
    const LONG: &str = "沿着河岸一直往下游走，直到看见那盏在雾里忽明忽暗、像是在回答什么的小灯为止";
    let mut h = Harness::with(DialogueConfig::default(), (640.0, 720.0), 1.0, 1.0 / 60.0);
    h.read_on();
    let visit = h.ui().reader.choices().unwrap().visit;
    h.world_mut()
        .resources
        .expect_mut::<Mailbox>()
        .deliveries
        .push(Delivery::Choices(Choices {
            id: "C1",
            visit,
            options: vec![
                Choice {
                    id: "light",
                    label: LONG,
                },
                Choice {
                    id: "leave",
                    label: "先去渡口",
                },
            ],
        }));
    h.idle(2);
    let long = h.rect(Target::Choice { visit, index: 0 });
    let short = h.rect(Target::Choice { visit, index: 1 });
    assert!(
        long.height() > short.height() * 1.5,
        "{long:?} vs {short:?}"
    );
    assert!((long.width() - short.width()).abs() < 0.5);
    assert!(long.max.y <= short.min.y);
}

#[test]
fn still_states_request_no_repaint() {
    let mut h = Harness::new();
    // 逐字期间按下一个字素出现的时刻申请刷新，期限不超过 1/cps。
    h.idle(2);
    let s = h.ui().stats;
    assert!(s.repaint_after >= 2);
    assert!(s.last_delay.unwrap() <= std::time::Duration::from_millis(50));
    for (label, setup) in [("full", Key::Space), ("history", Key::H)] {
        let mut h = Harness::new();
        h.tap(Key::Space);
        if setup == Key::H {
            h.tap(Key::H);
        }
        h.idle(2);
        let before = h.ui().stats;
        h.idle(120);
        let after = h.ui().stats;
        assert_eq!(
            (after.repaint_now, after.repaint_after),
            (before.repaint_now, before.repaint_after),
            "{label}"
        );
    }
    // 选择等待同样静止。
    let mut h = Harness::new();
    h.read_on();
    h.idle(2);
    let before = h.ui().stats;
    h.idle(120);
    let after = h.ui().stats;
    assert_eq!(
        (after.repaint_now, after.repaint_after),
        (before.repaint_now, before.repaint_after)
    );
}

#[test]
fn reveal_matches_across_frame_rates() {
    // 1/3 秒与 2/3 秒是 30/60/144Hz 的公共时刻，且不落在字素边界（20 字/秒）。
    let sample = |dt: f32, per_third: u32| {
        let mut h = Harness::bare(DialogueConfig::default(), (1280.0, 720.0), 1.0, dt);
        // 从交付帧（计时起点）开始计数。
        while h.ui().reader.line().is_none() {
            h.idle(1);
        }
        assert_eq!(h.shown(), 0);
        let mut out = Vec::new();
        for _ in 0..2 {
            h.idle(per_third);
            out.push(h.shown());
        }
        out
    };
    let a = sample(1.0 / 30.0, 10);
    let b = sample(1.0 / 60.0, 20);
    let c = sample(1.0 / 144.0, 48);
    assert_eq!(a, [6, 13]);
    assert_eq!(a, b);
    assert_eq!(a, c);
}

#[test]
fn hidden_resume_rebases_without_catch_up() {
    let mut h = Harness::new();
    h.idle(4);
    let before = h.shown();
    h.world_mut()
        .resources
        .expect_mut::<SimulationControl>()
        .request_clock_reset();
    h.dt = 10.0;
    h.idle(1);
    h.dt = 1.0 / 60.0;
    assert_eq!(h.ui().stats.interrupts, 1);
    assert_eq!(h.shown(), before);
    assert_eq!(h.phase(), Phase::Reveal);
    h.idle(10);
    assert!(h.shown() > before);

    // 对照：没有中断确认时，长间隔照常累加（例如普通卡顿）。
    let mut h = Harness::new();
    h.dt = 10.0;
    h.idle(1);
    assert_eq!(h.phase(), Phase::Full);
}

#[test]
fn settings_changes_keep_progress() {
    let mut h = Harness::new();
    h.idle(12);
    let before = h.ui().reader.anchor();
    let builds = h.ui().cache_stats().builds;
    for (width, size) in [(0.5, 24.0), (0.5, 36.0), (1.0, 18.0), (0.9, 24.0)] {
        let ui = h.ui_mut();
        ui.settings.width = width;
        ui.settings.font_size = size;
        h.idle(1);
        assert!(h.ui().reader.anchor() >= before, "宽度 {width} 字号 {size}");
    }
    assert!(h.ui().cache_stats().builds > builds);
    // 回到原设置命中缓存。
    let hits = h.ui().cache_stats().hits;
    h.ui_mut().settings.width = 0.5;
    h.idle(1);
    assert!(h.ui().cache_stats().hits > hits);
}

// ---------------------------------------------------------------------------
// 真实字体

/// 测试字体的选择结果。
enum TestFont {
    Ready(BodyFont),
    Skip(String),
}

/// 显式指定（参数或环境变量）的字体必须可用，否则返回错误；未指定时才允许因缺少系统字体而跳过。
fn choose_font(
    requested: Option<FontSource>,
    system: Option<FontSource>,
    required: &str,
) -> Result<TestFont, String> {
    if let Some(source) = requested {
        return BodyFont::load(source, required)
            .map(TestFont::Ready)
            .map_err(|e| format!("显式指定的字体不可用（{FONT_ENV}）：{e}"));
    }
    let Some(source) = system else {
        return Ok(TestFont::Skip(format!(
            "未找到系统中文字体，可设置 {FONT_ENV}"
        )));
    };
    Ok(match BodyFont::load(source, required) {
        Ok(font) => TestFont::Ready(font),
        Err(e) => TestFont::Skip(format!("系统字体不可用：{e}")),
    })
}

fn required_with_sample() -> String {
    let mut required = super::required_text();
    required.push_str(SAMPLE);
    required
}

fn real_font() -> Option<BodyFont> {
    match choose_font(
        FontSource::requested(None),
        FontSource::system(),
        &required_with_sample(),
    ) {
        Ok(TestFont::Ready(font)) => Some(font),
        Ok(TestFont::Skip(why)) => {
            eprintln!("跳过：{why}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

const SAMPLE: &str = "“你好，世界！”她说——（真的？）《雾》……Café e\u{301} 2026年12月";

fn real_harness(font: &BodyFont, window: (f32, f32), ppp: f32) -> Harness {
    Harness::with(
        DialogueConfig {
            font: Some(font.clone()),
            ..DialogueConfig::default()
        },
        window,
        ppp,
        1.0 / 60.0,
    )
}

#[test]
fn real_font_layout_respects_rules_at_all_sizes() {
    let Some(font) = real_font() else { return };
    for ppp in [1.0, 1.5, 2.0] {
        for (w, size) in [(480.0, 24.0), (1280.0, 24.0), (640.0, 36.0), (1280.0, 16.0)] {
            let mut h = real_harness(&font, (w * ppp, 720.0 * ppp), ppp);
            h.ui_mut().settings.font_size = size;
            h.idle(2);
            let text = h.ui().reader.line().unwrap().text.clone();
            let lay = h.ui().reader.layout().clone();
            let ends = super::segment::grapheme_ends(&text);
            for line in &lay.lines {
                let piece = &text[line.range.clone()];
                let first = piece.chars().next().unwrap();
                assert!(
                    !"，。！？；：、”）》…—".contains(first) || line.range.start == 0,
                    "行首禁则：{piece}"
                );
                let last = piece.chars().last().unwrap();
                assert!(
                    !"“（《".contains(last) || line.range.end == text.len(),
                    "行尾禁则：{piece}"
                );
                for s in &line.safe {
                    assert!(
                        ends.contains(&(line.range.start + s.byte)),
                        "安全边界落在字素内"
                    );
                }
            }
            // 逐字显示时可见字形数单调不减。
            let mut prev = 0;
            for shown in 0..=lay.pages[0].graphemes {
                let glyphs: usize = lay.visible_lines(0, shown).iter().map(|v| v.1).sum();
                assert!(glyphs >= prev);
                prev = glyphs;
            }
        }
    }
}

#[test]
fn real_font_long_history_lays_out_only_the_viewport() {
    let Some(font) = real_font() else { return };
    let mut h = real_harness(&font, (1280.0, 720.0), 1.0);
    for i in 0..1000 {
        let text = format!("第{i}条：{SAMPLE}");
        h.world_mut()
            .resources
            .expect_mut::<Story>()
            .push_history(Some("小狐狸"), text);
    }
    h.tap(Key::H);
    h.idle(2);
    let laid = h.ui().stats.history_laid;
    let per_frame = laid / 3;
    assert!(per_frame < 60, "每帧只排视口附近：{per_frame}");
    // 静止时只命中缓存，不再排版。
    let builds = h.ui().history_stats().builds;
    h.idle(60);
    assert_eq!(h.ui().history_stats().builds, builds);
    assert!(h.ui().history_stats().peak_bytes <= 256 * 1024 + 64 * 1024);
}

/// 性能测量：只在设置 `TRELLIA_DIALOGUE_REPORT=目录` 时运行并写入 `perf.txt`，平时直接通过。
/// 墙钟只用于报告，不参与任何断言。
/// `TRELLIA_DIALOGUE_REPORT=target/k-dialogue cargo test --release -p hello_window perf_report -- --nocapture`
#[test]
fn perf_report_when_requested() {
    if report_dir().is_none() {
        return;
    }
    let font = match choose_font(
        FontSource::requested(None),
        FontSource::system(),
        &required_with_sample(),
    ) {
        Ok(TestFont::Ready(font)) => font,
        Ok(TestFont::Skip(why)) => panic!("{REPORT_ENV} 要求性能测量，但没有可用字体：{why}"),
        Err(e) => panic!("{e}"),
    };
    let mut out = String::new();
    let mut h = real_harness(&font, (1280.0, 720.0), 2.0);
    let t = std::time::Instant::now();
    for (width, size) in [
        (0.4, 18.0),
        (0.6, 24.0),
        (0.8, 32.0),
        (1.0, 40.0),
        (0.9, 24.0),
    ] {
        h.ui_mut().settings.width = width;
        h.ui_mut().settings.font_size = size;
        h.idle(1);
    }
    let relayout = t.elapsed();
    let s = h.ui().cache_stats();
    let _ = writeln!(
        out,
        "relayout x5: {relayout:?}; builds={} hits={} bytes={} peak={} build_time={:?}",
        s.builds, s.hits, s.bytes, s.peak_bytes, s.build_time
    );
    h.tap(Key::Space);
    h.idle(2);
    let before = h.ui().stats;
    let t = std::time::Instant::now();
    h.idle(600);
    let idle = t.elapsed();
    let after = h.ui().stats;
    let _ = writeln!(
        out,
        "idle 600 frames: {idle:?} ({:?}/frame); repaint_now +{} repaint_after +{} cache builds +{}",
        idle / 600,
        after.repaint_now - before.repaint_now,
        after.repaint_after - before.repaint_after,
        h.ui().cache_stats().builds - s.builds
    );
    for i in 0..1000 {
        h.world_mut()
            .resources
            .expect_mut::<Story>()
            .push_history(None, format!("第{i}条：{SAMPLE}"));
    }
    h.tap(Key::H);
    let t = std::time::Instant::now();
    h.idle(120);
    let hist = t.elapsed();
    let hs = h.ui().history_stats();
    let _ = writeln!(
        out,
        "history 1000 entries, 120 frames: {hist:?}; laid={} builds={} peak_bytes={}",
        h.ui().stats.history_laid,
        hs.builds,
        hs.peak_bytes
    );
    println!("{out}");
    deliver_report("perf.txt", &out);
}

#[test]
fn explicit_font_failures_fail_instead_of_skipping() {
    let dir = scratch("fonts");
    let ubuntu = egui::FontDefinitions::default().font_data["Ubuntu-Light"]
        .font
        .to_vec();
    let valid = dir.join("valid.ttf");
    std::fs::write(&valid, &ubuntu).unwrap();
    let corrupt = dir.join("corrupt.ttf");
    std::fs::write(&corrupt, &ubuntu[..512]).unwrap();
    let missing = dir.join("missing.ttf");
    let at = |p: &Path| Some(FontSource::parse(&p.to_string_lossy()));

    for (source, why) in [
        (at(&missing), "不可读"),
        (at(&corrupt), "无法解析"),
        (at(&valid), "缺字"),
    ] {
        let err = choose_font(source, None, "a字").err();
        assert!(err.is_some(), "显式字体{why}时必须失败");
        assert!(err.unwrap().contains(FONT_ENV));
    }
    // 显式字体可用时不再看系统字体。
    assert!(matches!(
        choose_font(at(&valid), at(&missing), "a"),
        Ok(TestFont::Ready(_))
    ));
    // 未指定：没有系统字体、或系统字体不可用时明确跳过。
    assert!(matches!(
        choose_font(None, None, "a"),
        Ok(TestFont::Skip(_))
    ));
    assert!(matches!(
        choose_font(None, at(&missing), "a"),
        Ok(TestFont::Skip(why)) if why.contains("missing.ttf")
    ));
    assert!(matches!(
        choose_font(None, at(&valid), "a"),
        Ok(TestFont::Ready(_))
    ));
}

#[test]
fn report_write_errors_are_reported() {
    let dir = scratch("reports");
    let path = write_report(&dir.join("nested/out"), "perf.txt", "数据").expect("正常写入");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "数据");
    // 目录位置已被普通文件占用：创建目录失败。
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    assert!(write_report(&blocker, "perf.txt", "数据").is_err());
    assert!(write_report(&blocker.join("sub"), "perf.txt", "数据").is_err());
    // 目标文件名已被目录占用：写入失败。
    std::fs::create_dir_all(dir.join("taken/replay_main.log")).unwrap();
    assert!(write_report(&dir.join("taken"), "replay_main.log", "轨迹").is_err());
}

#[test]
fn digits_and_cjk_share_a_baseline_in_ui_text() {
    let Some(font) = real_font() else {
        return;
    };
    let ctx = egui::Context::default();
    ctx.set_fonts(super::font::definitions(Some(&font)));
    ctx.run_ui(RawInput::default(), |_| {})
        .textures_delta
        .clear();
    // 设置窗口与计数文字用默认比例族；正文用正文字体族。两者的数字与汉字都应落在同一基线上。
    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Name(super::font::BODY_FAMILY.into()),
    ] {
        for size in [14.0, 22.0, 40.0] {
            let galley = ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    "排版 3 次 命中 4162".into(),
                    egui::FontId::new(size, family.clone()),
                    egui::Color32::WHITE,
                )
            });
            let row = &galley.rows[0].row;
            let base = |c: char| row.glyphs.iter().find(|g| g.chr == c).unwrap().pos.y;
            let drift = (base('3') - base('排')).abs();
            assert!(
                drift <= 0.5,
                "{family:?} {size}: 数字与汉字基线相差 {drift}"
            );
        }
    }
}
