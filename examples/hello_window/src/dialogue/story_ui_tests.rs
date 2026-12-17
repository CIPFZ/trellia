use super::*;
use crate::dialogue::{DialogueConfig, story_host::assemble};
use trellia::egui::{Event, Modifiers, PointerButton, RawInput};
use trellia::prelude::HeadlessRunner;
use trellia::story::{Chapter, Session};

fn step(run: &mut HeadlessRunner, events: Vec<Event>) {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 720.))),
        events,
        focused: true,
        ..RawInput::default()
    };
    run.frame_ui(raw, 0.016);
}
fn ui(run: &HeadlessRunner) -> &DialogueUi {
    run.app().world().resources.expect::<DialogueUi>()
}
fn click(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}
fn tap(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .into()
}
fn chapter(nodes: &str) -> Arc<Chapter> {
    let src = format!(
        r#"(format:1, work:"W",chapter:"c",version:"v",start:"a",vars:[],nodes:[{nodes}])"#
    );
    Arc::new(Chapter::from_ron(src.as_bytes()).unwrap())
}
fn start(c: Arc<Chapter>) -> HeadlessRunner {
    let app = assemble(c, DialogueConfig::default()).unwrap();
    let mut run = trellia::run_headless(app);
    for _ in 0..3 {
        step(&mut run, vec![]);
    }
    run
}

#[test]
fn h2_restore_retained_text_and_reject_stale_press() {
    let line = "小狐é👩‍🌾🇨🇳！\\n".repeat(14);
    let c = chapter(&format!(
        r#"("a",Line(text:"{line}",next:"b")),("b",Choice(options:[(id:"ok",label:"确认",next:"z")])),("z",End)"#
    ));
    let mut run = start(c);
    for _ in 0..100 {
        if ui(&run).reader.phase() == Phase::Choice {
            break;
        }
        step(&mut run, tap(Key::Enter));
    }
    assert_eq!(ui(&run).reader.phase(), Phase::Choice);
    step(&mut run, tap(Key::S));
    step(&mut run, vec![]);
    let target = Target::Choice { visit: 2, index: 0 };
    let p = ui(&run).target_rect(target).unwrap().center();
    step(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
    run.app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>()
        .settings
        .width = 0.53;
    step(&mut run, vec![click(p, false)]);
    assert_eq!(ui(&run).reader.phase(), Phase::Choice);
    step(&mut run, tap(Key::Enter));
    step(&mut run, vec![]);
    assert_eq!(ui(&run).reader.phase(), Phase::Ended);
    step(&mut run, tap(Key::L));
    step(&mut run, vec![]);
    let r = &ui(&run).reader;
    assert_eq!(r.phase(), Phase::Choice);
    assert_eq!(r.page() + 1, r.layout().pages.len());
    assert!(r.page() > 0);
    assert_eq!(r.shown(), r.layout().pages[r.page()].graphemes);
    assert_eq!(
        r.text().as_deref(),
        Some(line.replace("\\n", "\n").as_str())
    );
}
#[test]
fn no_body_and_scroll_to_last_option() {
    let opts = (0..32)
        .map(|i| {
            format!(
                r#"(id:"o{i}",label:"{}",next:"{}")"#,
                if i == 10 {
                    "长标签\\n".repeat(28)
                } else {
                    "同名".to_owned()
                },
                if i == 31 { "z" } else { "a" }
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let c = chapter(&format!(r#"("a",Choice(options:[{opts}])),("z",End)"#));
    let mut run = start(c);
    assert!(ui(&run).reader.text().is_none());
    for i in 0..32 {
        if i > 0 {
            step(&mut run, tap(Key::ArrowDown));
        }
        let rect = ui(&run)
            .target_rect(Target::Choice { visit: 1, index: i })
            .unwrap();
        assert!(rect.is_positive() && rect.top() >= 0. && rect.bottom() <= 720.);
        assert_eq!(ui(&run).reader.focus(), i);
    }
    let p = ui(&run)
        .target_rect(Target::Choice {
            visit: 1,
            index: 31,
        })
        .unwrap()
        .center();
    step(
        &mut run,
        vec![Event::PointerMoved(p), click(p, true), click(p, false)],
    );
    step(&mut run, vec![]);
    assert_eq!(ui(&run).reader.ending(), Some("z"));
    assert!(ui(&run).reader.text().is_none());
    let (e, _) = Session::start(chapter(r#"("a",End)"#)).unwrap();
    assert!(project(e.view()).page.text.is_none());
}

fn pointer(run: &mut HeadlessRunner, t: Target) {
    let p = ui(run).target_rect(t).unwrap().center();
    step(
        run,
        vec![Event::PointerMoved(p), click(p, true), click(p, false)],
    );
}
fn looping(keyboard: KeyboardPolicy) -> HeadlessRunner {
    let c = chapter(r#"("a",Line(text:"again",next:"a"))"#);
    let app = assemble(
        c,
        DialogueConfig {
            keyboard,
            ..Default::default()
        },
    )
    .unwrap();
    let mut run = trellia::run_headless(app);
    for _ in 0..3 {
        step(&mut run, vec![]);
    }
    pointer(&mut run, Target::Body);
    pointer(&mut run, Target::Body);
    step(&mut run, vec![]);
    pointer(&mut run, Target::Story(Tool::Skip));
    step(&mut run, vec![]);
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    run
}

#[test]
fn skip_is_cancelled_only_by_its_own_keyboard_or_complete_click() {
    let mut run = looping(KeyboardPolicy::Shared);
    let t = Target::Story(Tool::Skip);
    let p = ui(&run).target_rect(t).unwrap().center();
    for ev in [
        tap(Key::K),
        tap(Key::Escape),
        vec![click(p, true)],
        vec![Event::PointerGone, click(p, false)],
        vec![click(p, true)],
        vec![click(Pos2::new(10., 300.), false)],
    ] {
        step(&mut run, ev);
        assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    }
    step(&mut run, vec![Event::PointerMoved(p), click(p, true)]);
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    step(&mut run, vec![click(p, false)]);
    assert_eq!(ui(&run).reader.phase(), Phase::Reveal);
}

#[test]
fn editor_and_ime_cannot_cancel_skip() {
    let mut run = looping(KeyboardPolicy::Exclusive);
    let mut events = vec![Event::Ime(egui::ImeEvent::Preedit {
        text: "wo".into(),
        active_range_chars: None,
    })];
    events.extend(tap(Key::K));
    step(&mut run, events);
    let mut events = vec![Event::Ime(egui::ImeEvent::Commit("我".into()))];
    events.extend(tap(Key::Escape));
    step(&mut run, events);
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    trellia::scene::add_ui_hook(run.app_mut(), |_, ctx| {
        egui::Area::new(Id::new("k31-editor")).show(ctx, |a| {
            a.text_edit_singleline(&mut String::new()).request_focus();
        });
    });
    step(&mut run, vec![]);
    step(&mut run, tap(Key::K));
    step(&mut run, tap(Key::Escape));
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
}

#[test]
fn rejected_back_preserves_modal_and_clock() {
    let c = chapter(r#"("a",Line(text:"long enough for typing",next:"a"))"#);
    let (other, _) = Session::start(c.clone()).unwrap();
    let mut run = start(c);
    step(&mut run, tap(Key::Enter));
    step(&mut run, tap(Key::Enter));
    step(&mut run, vec![]);
    step(&mut run, tap(Key::H));
    step(&mut run, vec![]);
    assert!(ui(&run).reader.history_open());
    let prior = ui(&run).reader.clock().elapsed();
    let ctrl = &mut run
        .app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>()
        .ctrl;
    Arc::make_mut(ctrl.display.as_mut().unwrap()).marks[0].0 =
        other.view().checkpoints().next().unwrap().0;
    pointer(&mut run, Target::Story(Tool::Back(0)));
    assert_eq!(ui(&run).reader.phase(), Phase::Pending);
    for _ in 0..5 {
        step(&mut run, vec![]);
    }
    let r = &ui(&run).reader;
    assert_eq!(r.phase(), Phase::Reveal);
    assert!(r.history_open() && r.clock().paused());
    assert_eq!(r.clock().elapsed(), prior);
    assert!(r.next_deadline().is_none());
    assert!(!ui(&run).ctrl.message.is_empty());
    step(&mut run, tap(Key::Escape));
    assert!(!ui(&run).reader.clock().paused());
}

#[test]
fn blocked_ui_retains_galleys_without_advancing_or_claiming_focus() {
    let (s, _) = Session::start(chapter(
        r#"("a",Choice(options:[(id:"ok",label:"visible",next:"z")])),("z",End)"#,
    ))
    .unwrap();
    let mut world = World::new();
    let mode = KeyboardPolicy::Exclusive;
    world
        .resources
        .insert(Viewport::new(crate::dialogue::LOGICAL));
    world.resources.insert(Mailbox::default());
    world.resources.insert(StoryMailbox::new(s.view(), mode));
    world
        .resources
        .insert(DialogueUi::new(None, Settings::default(), mode));
    let ctx = egui::Context::default();
    let frame = |w: &mut World, focused: bool, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 720.))),
            events,
            focused,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |a| {
            capture(w, a.ctx());
            dialogue_ui(w, a.ctx());
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="visible"))
    };
    for _ in 0..3 {
        frame(&mut world, true, vec![]);
    }
    assert!(frame(&mut world, true, vec![]));
    let frames = world.resources.expect::<DialogueUi>().stats.frames;
    for focused in [false, true] {
        if focused {
            crate::dialogue::story_host::cover(&mut world, true);
        }
        assert!(frame(&mut world, focused, tap(Key::Enter)));
        let ui = world.resources.expect::<DialogueUi>();
        assert_eq!(ui.stats.frames, frames);
        assert_eq!(ui.reader.phase(), Phase::Choice);
        assert!(ui.reader.clock().paused());
        assert!(!ctx.memory(|m| m.has_focus(Id::new(PANEL_ID))));
    }
}

#[test]
fn modal_return_keeps_scrolled_focus_and_review_never_commits() {
    let opts = (0..32)
        .map(|i| format!(r#"(id:"o{i}",label:"同名",next:"z")"#))
        .collect::<Vec<_>>()
        .join(",");
    let mut run = start(chapter(&format!(
        r#"("a",Line(text:"正文",next:"c")),("c",Choice(options:[{opts}])),("z",End)"#
    )));
    step(&mut run, tap(Key::Enter));
    step(&mut run, tap(Key::Enter));
    step(&mut run, vec![]);
    step(&mut run, tap(Key::ArrowUp));
    let target = Target::Choice {
        visit: 2,
        index: 31,
    };
    let rect = ui(&run).target_rect(target).unwrap();
    pointer(&mut run, Target::Story(Tool::Review));
    step(&mut run, vec![]);
    assert!(ui(&run).reader.history_open());
    assert!(ui(&run).ctrl.review);
    assert!(ui(&run).target_rect(Target::Story(Tool::Back(0))).is_none());
    pointer(&mut run, Target::HistoryClose);
    step(&mut run, vec![]);
    assert_eq!(ui(&run).reader.phase(), Phase::Choice);
    assert_eq!(ui(&run).reader.focus(), 31);
    assert_eq!(ui(&run).target_rect(target), Some(rect));
}

#[test]
fn history_open_and_close_invalidate_previously_painted_tools() {
    let mut run = start(chapter(r#"("a",Line(text:"read",next:"z")),("z",End)"#));
    step(&mut run, tap(Key::S));
    step(&mut run, vec![]);
    step(&mut run, tap(Key::Enter));
    step(&mut run, tap(Key::Enter));
    step(&mut run, vec![]);
    assert_eq!(ui(&run).reader.phase(), Phase::Ended);
    let load = ui(&run)
        .target_rect(Target::Story(Tool::Restore))
        .unwrap()
        .center();
    let mut events = tap(Key::H);
    events.extend([
        Event::PointerMoved(load),
        click(load, true),
        click(load, false),
    ]);
    step(&mut run, events);
    assert_eq!(ui(&run).reader.phase(), Phase::Ended);
    assert!(ui(&run).reader.history_open());
    step(&mut run, vec![]);
    let old_back = ui(&run)
        .target_rect(Target::Story(Tool::Back(0)))
        .unwrap()
        .center();
    let mut close = tap(Key::Escape);
    close.extend([
        Event::PointerMoved(old_back),
        click(old_back, true),
        click(old_back, false),
    ]);
    step(&mut run, close);
    step(&mut run, vec![]);
    assert!(!ui(&run).reader.history_open());
    assert_eq!(ui(&run).reader.phase(), Phase::Ended);
}
#[test]
fn narrow_window_shared_pointer_reaches_last_option() {
    let c = chapter(
        r#"("a",Choice(options:[(id:"left",label:"第一项",next:"a"),(id:"right",label:"第二项",next:"z")])),("z",End)"#,
    );
    let mut run = trellia::run_headless(
        assemble(
            c,
            DialogueConfig {
                keyboard: KeyboardPolicy::Shared,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    run.app_mut()
        .world_mut()
        .resources
        .expect_mut::<DialogueUi>()
        .settings
        .font_size = 40.;
    let small = |r: &mut HeadlessRunner, events: Vec<Event>| {
        r.frame_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 180.))),
                events,
                focused: true,
                ..Default::default()
            },
            0.016,
        );
    };
    for _ in 0..3 {
        small(&mut run, vec![]);
    }
    let target = |i| Target::Choice { visit: 1, index: i };
    let p = ui(&run)
        .target_rect(target(0))
        .expect("first choice")
        .center();
    small(
        &mut run,
        vec![
            Event::PointerMoved(p),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -400.),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let last = ui(&run).target_rect(target(1)).expect("last choice");
    assert!(last.height() > 20. && last.bottom() <= 180.);
    let p = last.center();
    small(
        &mut run,
        vec![Event::PointerMoved(p), click(p, true), click(p, false)],
    );
    small(&mut run, vec![]);
    assert_eq!(ui(&run).reader.ending(), Some("z"));
}

mod preview {
    use super::*;

    // 从 egui 的绘制列表检查可读文本及裁剪矩形，不依赖机器是否安装中文字体。
    #[derive(Default)]
    struct Painted(Vec<(String, Rect, Rect)>);

    fn frame(run: &mut HeadlessRunner, events: Vec<Event>) {
        resized(run, 320., events);
    }
    fn resized(run: &mut HeadlessRunner, width: f32, events: Vec<Event>) {
        run.frame_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(width, width * 9. / 16.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            0.016,
        );
    }
    fn start(nodes: &str) -> HeadlessRunner {
        let mut app = assemble(chapter(nodes), DialogueConfig::default()).unwrap();
        let w = app.world_mut();
        w.resources.expect_mut::<StoryMailbox>().external = true;
        let settings = &mut w.resources.expect_mut::<DialogueUi>().settings;
        settings.width = 0.3;
        settings.font_size = 40.;
        app.insert_resource(Painted::default());
        trellia::scene::add_ui_hook(&mut app, |w, ctx| {
            let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
            let text = &mut w.resources.expect_mut::<Painted>().0;
            text.clear();
            ctx.graphics(|g| {
                for layer in layers {
                    if let Some(list) = g.get(layer) {
                        for item in list.all_entries() {
                            if let egui::Shape::Text(t) = &item.shape {
                                let rect = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                                text.push((t.galley.text().to_owned(), rect, item.clip_rect));
                            }
                        }
                    }
                }
            });
        });
        let mut run = trellia::run_headless(app);
        for _ in 0..4 {
            frame(&mut run, vec![]);
        }
        run
    }
    fn painted(run: &HeadlessRunner) -> &[(String, Rect, Rect)] {
        &run.app().world().resources.expect::<Painted>().0
    }
    fn press(run: &mut HeadlessRunner, target: Target) {
        let p = ui(run).target_rect(target).expect("目标存在").center();
        frame(
            run,
            vec![Event::PointerMoved(p), click(p, true), click(p, false)],
        );
        frame(run, vec![]);
    }
    fn enter(run: &mut HeadlessRunner) {
        frame(run, tap(Key::Enter));
        frame(run, vec![]);
    }

    #[test]
    fn f3_history_scroll_and_review_after_back() {
        let mut nodes = String::new();
        for (i, id) in ('a'..='g').enumerate() {
            let next = (id as u8 + 1) as char;
            nodes.push_str(&format!(
                r#"("{id}",Line(text:"row{i}",revision:Some("SECRET"),next:"{next}")),"#
            ));
        }
        nodes.push_str(
            r#"("h",Choice(options:[(id:"o",label:"yes",next:"SECRET")])),("SECRET",End)"#,
        );
        let mut run = start(&nodes);
        for _ in 0..14 {
            if ui(&run).reader.phase() == Phase::Choice {
                break;
            }
            enter(&mut run);
        }
        assert_eq!(ui(&run).reader.phase(), Phase::Choice);
        press(&mut run, Target::HistoryOpen);
        let mut rows = [false; 7];
        for _ in 0..180 {
            for (s, rect, clip) in painted(&run) {
                if rect.is_positive()
                    && clip.contains_rect(*rect)
                    && let Some(i) = s.strip_prefix("row").and_then(|n| n.parse::<usize>().ok())
                {
                    rows[i] = true;
                }
            }
            if rows.iter().all(|v| *v) {
                break;
            }
            frame(
                &mut run,
                vec![
                    Event::PointerMoved(Pos2::new(160., 135.)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., 4.),
                        phase: egui::TouchPhase::Move,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(rows, [true; 7]);
        let mut buttons = Vec::new();
        for i in 0..7 {
            let r = ui(&run).target_rect(Target::Story(Tool::Back(i))).unwrap();
            assert!(r.is_positive() && r.bottom() <= 180. && r.right() <= 320.);
            assert!(buttons.iter().all(|old| !r.intersects(*old)));
            buttons.push(r);
        }
        press(&mut run, Target::Story(Tool::Back(0)));
        assert_eq!(ui(&run).reader.text().as_deref(), Some("row0"));
        if ui(&run).reader.phase() == Phase::Reveal {
            enter(&mut run);
        }
        press(&mut run, Target::Story(Tool::Settings));
        assert!(ui(&run).reader.clock().paused());
        assert!(ui(&run).target_rect(Target::Story(Tool::Review)).is_none());
        frame(&mut run, tap(Key::Enter));
        press(&mut run, Target::Story(Tool::Settings));
        assert!(!ui(&run).reader.clock().paused());
        assert_eq!(ui(&run).reader.text().as_deref(), Some("row0"));
        press(&mut run, Target::Story(Tool::Review));
        assert!(ui(&run).reader.history_open());
        assert!(ui(&run).ctrl.review);
        assert_eq!(ui(&run).reader.text().as_deref(), Some("row0"));
        assert!(painted(&run).iter().all(|(s, _, _)| !s.contains("SECRET")));
    }

    fn check_notice(run: &HeadlessRunner, message: &str) {
        let (_, ink, clip) = painted(run)
            .iter()
            .find(|(s, _, _)| s == message)
            .expect("状态文案存在");
        assert!(ink.is_positive() && clip.contains_rect(*ink));
        assert!(
            painted(run)
                .iter()
                .all(|(s, r, _)| s == message || !ink.intersects(*r))
        );
        for (target, r, _) in &ui(run).targets {
            if !matches!(target, Target::Body) {
                assert!(!ink.intersects(*r), "{target:?} overlaps {message}");
            }
        }
    }

    #[test]
    fn f3_notices_and_settings_do_not_activate_underlying_targets() {
        let mut run = start(r#"("a",Line(text:"word",speaker:"speaker",next:"z")),("z",End)"#);
        enter(&mut run);
        press(&mut run, Target::Story(Tool::Restore));
        check_notice(&run, "操作未完成");
        press(&mut run, Target::Story(Tool::Save));
        check_notice(&run, "已保存");
        let settings = Target::Story(Tool::Settings);
        let old = ui(&run).target_rect(settings).unwrap().center();
        frame(&mut run, vec![Event::PointerMoved(old), click(old, true)]);
        resized(&mut run, 520., vec![click(old, false)]);
        assert!(!ui(&run).ctrl.preferences);
        frame(&mut run, vec![]);
        press(&mut run, settings);
        let p = ui(&run).target_rect(settings).unwrap().center();
        let body = Pos2::new(150., 90.);
        frame(
            &mut run,
            vec![
                Event::PointerMoved(p),
                click(p, true),
                click(p, false),
                Event::PointerMoved(body),
                click(body, true),
                click(body, false),
            ],
        );
        frame(&mut run, vec![]);
        assert!(!ui(&run).ctrl.preferences);
        assert_eq!(ui(&run).reader.phase(), Phase::Full);
        assert_eq!(ui(&run).reader.text().as_deref(), Some("word"));
    }

    #[test]
    fn f3_choice_only_long_label_focus_end_and_restore() {
        let opts = (0..32)
            .map(|i| {
                let label = if i == 0 {
                    "W".repeat(24)
                } else {
                    format!("i{i}")
                };
                format!(r#"(id:"o{i}",label:"{label}",next:"SECRET")"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        let mut run = start(&format!(r#"("a",Choice(options:[{opts}])),("SECRET",End)"#));
        assert!(ui(&run).reader.text().is_none());
        frame(&mut run, tap(Key::S));
        frame(&mut run, vec![]);
        check_notice(&run, "已保存");
        for i in 0..32 {
            if i > 0 {
                frame(&mut run, tap(Key::ArrowDown));
            }
            assert_eq!(ui(&run).reader.focus(), i);
            let rect = ui(&run)
                .target_rect(Target::Choice { visit: 1, index: i })
                .unwrap();
            let text: String = painted(&run)
                .iter()
                .filter(|(s, ink, clip)| {
                    s != "▶"
                        && ink.is_positive()
                        && clip.contains_rect(*ink)
                        && rect.contains_rect(*ink)
                })
                .map(|(s, _, _)| s.as_str())
                .collect();
            assert_eq!(
                text,
                if i == 0 {
                    "W".repeat(24)
                } else {
                    format!("i{i}")
                }
            );
        }
        press(
            &mut run,
            Target::Choice {
                visit: 1,
                index: 31,
            },
        );
        assert_eq!(ui(&run).reader.ending(), Some("SECRET"));
        assert!(painted(&run).iter().all(|(s, _, _)| !s.contains("SECRET")));
        frame(&mut run, tap(Key::L));
        step(&mut run, vec![]);
        frame(&mut run, vec![]);
        assert_eq!(ui(&run).reader.phase(), Phase::Choice);
        assert_eq!(ui(&run).reader.focus(), 0);
        assert!(ui(&run).reader.text().is_none());
        assert_eq!(ui(&start(r#"("a",End)"#)).reader.ending(), Some("a"));
    }
}

#[path = "story_ui/local_tests.rs"]
mod local_tests;
