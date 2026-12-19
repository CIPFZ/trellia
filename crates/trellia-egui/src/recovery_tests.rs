//! 经真实 eframe 钩子、egui 上下文和 Trellia 快照验证恢复边界。
use super::*;
use egui::{Event, ImeEvent, Key as K};
use trellia_core::MouseButton;

fn key(key: K, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Default::default(),
    }
}

fn input(w: &Window) -> &Input {
    w.world().resources.expect()
}

fn frame(w: &mut Window, events: Vec<Event>) {
    let mut r = visibility(Some(false), Some(false));
    r.events = events;
    w.event(STEP, 1, r);
}

fn recover(w: &mut Window, old: Vec<Event>, mixed: Vec<Event>) {
    let mut pending = visibility(None, Some(true));
    pending.events = old;
    w.logic_only(&mut pending);
    for _ in 0..3 {
        pending.append(visibility(Some(true), None));
        w.logic_only(&mut pending);
    }
    let mut first = visibility(Some(false), Some(false));
    first.events = mixed;
    pending.append(first);
    w.event(STEP, 1, pending);
}

#[test]
fn hidden_and_mixed_activations_do_not_reach_either_reader() {
    for (key, game_key) in [
        (K::Enter, Key::Enter),
        (K::Num1, Key::Digit1),
        (K::Escape, Key::Escape),
    ] {
        let mut w = Window::idle(app());
        let mut batch = raw(0.);
        keys(&mut batch, key);
        let tap = batch.events;
        recover(&mut w, tap.clone(), tap.clone());
        assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
        assert!(input(&w).focused());
        assert!(!w.ctx.input(|i| i.key_pressed(key) || i.key_down(key)));
        frame(&mut w, tap);
        assert_eq!(
            input(&w).events(),
            [Edge::KeyPressed(game_key), Edge::KeyReleased(game_key)]
        );
        assert_eq!(w.ctx.input(|i| i.num_presses(key)), 1);
        frame(&mut w, vec![]);
        assert!(input(&w).events().is_empty());
        w.settle();
    }
}

#[test]
fn held_keys_ignore_marked_and_unmarked_repeats_until_release() {
    for start in 0..3 {
        let mut w = Window::idle(app());
        let down = || key(K::Num1, true);
        if start == 0 {
            frame(&mut w, vec![down()]);
            assert!(input(&w).key_down(Key::Digit1));
        }
        recover(
            &mut w,
            if start == 1 { vec![down()] } else { vec![] },
            if start == 2 { vec![down()] } else { vec![] },
        );
        assert!(!input(&w).key_down(Key::Digit1));
        assert!(!input(&w).key_just_released(Key::Digit1));
        assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
        assert!(!w.ctx.input(|i| i.key_released(K::Num1)));
        for marked in [true, false, false] {
            let mut repeat_key = down();
            if let Event::Key { repeat, .. } = &mut repeat_key {
                *repeat = marked;
            }
            frame(&mut w, vec![repeat_key, Event::Text("1".into())]);
            assert!(input(&w).events().is_empty());
            assert!(
                w.ctx
                    .input(|i| i.raw.events.is_empty() && i.keys_down.is_empty())
            );
        }
        frame(
            &mut w,
            vec![
                key(K::Num1, false),
                down(),
                Event::Text("1".into()),
                key(K::Num1, false),
            ],
        );
        assert_eq!(
            input(&w).events(),
            [
                Edge::KeyPressed(Key::Digit1),
                Edge::KeyReleased(Key::Digit1)
            ]
        );
        assert_eq!(w.ctx.input(|i| i.num_presses(K::Num1)), 1);
    }
}

#[test]
fn only_observed_release_rearms_keys_after_hidden_blur() {
    for lost in [true, false] {
        let mut w = Window::idle(app());
        frame(&mut w, vec![key(K::Enter, true)]);
        let end = if lost {
            vec![Event::WindowFocused(false), Event::WindowFocused(true)]
        } else {
            vec![key(K::Enter, false)]
        };
        recover(&mut w, end, vec![]);
        assert!(input(&w).focused());
        assert!(!input(&w).key_down(Key::Enter));
        assert_eq!(input(&w).key_just_released(Key::Enter), lost);
        if lost {
            assert_eq!(
                input(&w).events(),
                [Edge::Focused(false), Edge::Focused(true), Edge::PointerGone]
            );
        }
        frame(&mut w, vec![key(K::Enter, true)]);
        assert_eq!(input(&w).key_just_pressed(Key::Enter), !lost);
        frame(&mut w, vec![key(K::Enter, false)]);
        assert_eq!(input(&w).key_just_released(Key::Enter), !lost);
        frame(&mut w, vec![key(K::Enter, true), key(K::Enter, false)]);
        assert!(input(&w).key_just_pressed(Key::Enter));
    }
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

#[test]
fn button_release_after_uncover_cannot_click_or_finish_drag() {
    let p = egui::pos2(30., 30.);
    for when in 0..3 {
        let mut a = app();
        a.insert_resource(0_usize);
        add_ui_hook(&mut a, |w, c| {
            egui::Area::new("capture".into())
                .fade_in(false)
                .fixed_pos(egui::pos2(10., 10.))
                .show(c, |ui| {
                    if ui
                        .allocate_response(egui::vec2(90., 90.), egui::Sense::click_and_drag())
                        .clicked()
                    {
                        *w.resources.expect_mut::<usize>() += 1;
                    }
                });
        });
        let mut w = Window::idle(a);
        frame(&mut w, vec![Event::PointerMoved(p), pointer(p, true)]);
        assert!(w.ctx.input(|i| i.pointer.any_down()));
        let up = || vec![pointer(p, false)];
        recover(
            &mut w,
            if when == 0 { up() } else { vec![] },
            if when == 1 { up() } else { vec![] },
        );
        if when == 2 {
            frame(&mut w, up());
        }
        assert!(
            !w.ctx
                .input(|i| i.pointer.any_down() || i.pointer.any_click())
        );
        assert!(w.ctx.dragged_id().is_none());
        assert_eq!(*w.world().resources.expect::<usize>(), 0);
        frame(&mut w, vec![Event::PointerMoved(p), pointer(p, true)]);
        frame(&mut w, up());
        assert_eq!(*w.world().resources.expect::<usize>(), 1);
    }
}

#[test]
fn game_drag_cancel_does_not_inject_release_click() {
    let mut w = Window::idle(app());
    let p = egui::pos2(512., 256.);
    frame(&mut w, vec![pointer(p, true)]);
    assert!(input(&w).mouse_down(MouseButton::Left));
    recover(
        &mut w,
        vec![Event::PointerMoved(p), pointer(p, false)],
        vec![pointer(p, true), pointer(p, false)],
    );
    assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
    assert!(!input(&w).mouse_down(MouseButton::Left));
    assert!(!input(&w).mouse_just_released(MouseButton::Left));
    assert!(input(&w).mouse_pos.is_none());
    frame(&mut w, vec![pointer(p, true), pointer(p, false)]);
    assert_eq!(input(&w).presses(MouseButton::Left).count(), 1);
}

#[test]
fn preedit_is_cancelled_and_next_commit_works() {
    let mut a = app();
    a.insert_resource(String::new());
    add_ui_hook(&mut a, |w, ctx| {
        egui::Area::new("edit".into())
            .fade_in(false)
            .show(ctx, |ui| {
                ui.text_edit_singleline(w.resources.expect_mut::<String>())
                    .request_focus();
            });
    });
    let mut w = Window::new(a);
    frame(&mut w, vec![]);
    frame(&mut w, vec![]);
    let preedit = |text: &str| {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    };
    let commit = |text: &str| Event::Ime(ImeEvent::Commit(text.into()));
    frame(&mut w, vec![commit("甲乙"), preedit("old")]);
    assert_eq!(w.world().resources.expect::<String>(), "甲乙old");
    recover(
        &mut w,
        vec![
            preedit("hidden"),
            commit("hidden"),
            Event::Paste("paste".into()),
        ],
        vec![
            Event::Text("mixed".into()),
            commit("mixed"),
            Event::Ime(ImeEvent::DeleteSurrounding {
                before_chars: 1,
                after_chars: 0,
            }),
        ],
    );
    assert_eq!(w.world().resources.expect::<String>(), "甲乙");
    frame(&mut w, vec![commit("新")]);
    assert_eq!(w.world().resources.expect::<String>(), "甲乙新");
}

#[test]
fn lifecycle_survives_filter_without_activation_or_replay_growth() {
    let mut w = Window::idle(app());
    let mut pending = visibility(None, Some(true));
    let shot = Event::Screenshot {
        viewport_id: ROOT,
        user_data: Default::default(),
        image: Arc::new(egui::ColorImage::filled([1, 1], egui::Color32::BLACK)),
    };
    pending.events = vec![shot.clone(), Event::WindowFocused(false)];
    for _ in 0..24 {
        let mut next = visibility(Some(true), Some(false));
        next.focused = false;
        next.viewports
            .get_mut(&ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        next.hovered_files.push(Default::default());
        next.events = vec![
            Event::Zoom(2.),
            Event::Rotate(0.2),
            Event::Cut,
            Event::Copy,
            Event::Paste("x".into()),
            Event::Text("x".into()),
            key(K::Enter, true),
        ];
        pending.append(next);
        w.logic_only(&mut pending);
        assert_eq!(
            pending.events,
            [
                shot.clone(),
                Event::WindowFocused(false),
                Event::PointerGone
            ]
        );
        assert!(!pending.focused);
        assert!(pending.hovered_files.is_empty());
        assert!(pending.viewport().close_requested());
    }
}

#[test]
fn hidden_enter_does_not_activate_keyboard_focused_button() {
    let mut a = app();
    a.insert_resource(0_usize);
    add_ui_hook(&mut a, |w, c| {
        egui::Area::new("button".into())
            .fade_in(false)
            .show(c, |ui| {
                let response = ui.button("confirm");
                response.request_focus();
                if response.clicked() {
                    *w.resources.expect_mut::<usize>() += 1;
                }
            });
    });
    let mut w = Window::new(a);
    for _ in 0..3 {
        frame(&mut w, vec![]);
    }
    let enter = || vec![key(K::Enter, true), key(K::Enter, false)];
    recover(&mut w, enter(), enter());
    assert_eq!(*w.world().resources.expect::<usize>(), 0);
    frame(&mut w, enter());
    assert_eq!(*w.world().resources.expect::<usize>(), 1);
    assert!(!input(&w).key_just_pressed(Key::Enter));
}

#[test]
fn hidden_root_ui_does_not_rearm_until_visible_and_child_is_untouched() {
    let mut w = Window::idle(app());
    let mut hidden = visibility(Some(false), Some(true));
    keys(&mut hidden, K::Enter);
    w.event(STEP, 4, hidden);
    assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
    let mut child = raw(0.);
    child.viewport_id = egui::ViewportId::from_hash_of("child");
    child
        .viewports
        .insert(child.viewport_id, Default::default());
    keys(&mut child, K::Enter);
    let original = child.events.clone();
    w.b.raw_input_hook(&w.ctx, &mut child);
    assert_eq!(child.events, original);
    frame(&mut w, original.clone());
    assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
    frame(&mut w, original);
    assert!(input(&w).key_just_pressed(Key::Enter));
}

#[test]
fn normal_gaps_partial_occlusion_and_focus_do_not_start_a_fence() {
    for (min, occ) in [
        (Some(false), Some(false)),
        (None, None),
        (None, Some(false)),
    ] {
        let mut w = Window::idle(app());
        let mut visible = visibility(min, occ);
        visible.events = vec![Event::WindowFocused(false), Event::WindowFocused(true)];
        keys(&mut visible, K::Num1);
        w.event(Duration::from_secs(300), 1, visible);
        assert_eq!(
            input(&w).events(),
            [
                Edge::Focused(false),
                Edge::Focused(true),
                Edge::KeyPressed(Key::Digit1),
                Edge::KeyReleased(Key::Digit1)
            ]
        );
    }
}

#[test]
fn real_blur_and_ordinary_pointer_gone_still_release() {
    for hidden_blur in [false, true] {
        let mut w = Window::idle(app());
        let p = egui::pos2(512., 256.);
        frame(&mut w, vec![key(K::Num1, true), pointer(p, true)]);
        assert!(input(&w).key_down(Key::Digit1));
        assert!(input(&w).mouse_down(MouseButton::Left));
        if hidden_blur {
            recover(
                &mut w,
                vec![Event::WindowFocused(false)],
                vec![Event::WindowFocused(true)],
            );
        } else {
            frame(&mut w, vec![Event::PointerGone]);
        }
        assert!(input(&w).mouse_just_released(MouseButton::Left));
        assert_eq!(input(&w).key_just_released(Key::Digit1), hidden_blur);
        assert_eq!(input(&w).key_down(Key::Digit1), !hidden_blur);
        frame(&mut w, vec![]);
        assert!(!input(&w).mouse_just_released(MouseButton::Left));
        assert!(!input(&w).key_just_released(Key::Digit1));
    }
}

use egui::TouchPhase::{self, Cancel, End, Move, Start};

fn touch(device: u64, id: u64, phase: TouchPhase) -> Event {
    Event::Touch {
        device_id: egui::TouchDeviceId(device),
        id: egui::TouchId(id),
        phase,
        pos: egui::pos2(200. + 40. * id as f32, 100.),
        force: None,
    }
}

#[test]
fn every_visible_contact_cancelled_once_across_logic_replays() {
    let mut w = Window::idle(app());
    frame(&mut w, vec![Event::PointerMoved(egui::pos2(240., 100.))]);
    frame(
        &mut w,
        vec![touch(2, 1, Start), touch(1, 2, Start), touch(1, 1, Start)],
    );
    assert!(
        w.ctx
            .input(|i| i.any_touches() && i.multi_touch().is_some())
    );
    let mut batch = visibility(None, Some(true));
    batch.events = vec![touch(1, 1, End), touch(2, 1, Move), touch(1, 3, Start)];
    for _ in 0..32 {
        w.logic_only(&mut batch);
        let cancels: Vec<_> = batch
            .events
            .iter()
            .filter(|e| matches!(e, Event::Touch { .. }))
            .cloned()
            .collect();
        assert_eq!(
            cancels,
            [
                touch(1, 1, Cancel),
                touch(1, 2, Cancel),
                touch(2, 1, Cancel)
            ]
        );
        batch.append(visibility(None, Some(true)));
    }
    batch.append(visibility(Some(false), Some(false)));
    batch.events.push(touch(1, 2, End));
    w.event(STEP, 4, batch);
    assert!(
        !w.ctx
            .input(|i| i.any_touches() || i.multi_touch().is_some())
    );
    frame(&mut w, vec![]);
    assert!(
        !w.ctx
            .input(|i| i.any_touches() || i.multi_touch().is_some())
    );
    frame(
        &mut w,
        vec![
            Event::PointerMoved(egui::pos2(240., 100.)),
            touch(1, 1, Start),
        ],
    );
    assert!(
        w.ctx
            .input(|i| i.any_touches() && i.multi_touch().is_none())
    );
    frame(&mut w, vec![touch(1, 2, Start)]);
    assert_eq!(w.ctx.input(|i| i.multi_touch().unwrap().num_touches), 2);
    frame(&mut w, vec![touch(1, 1, End), touch(1, 2, Cancel)]);
    assert!(!w.ctx.input(|i| i.any_touches()));
}

#[test]
fn late_touch_tail_cannot_release_a_new_mouse_press() {
    for when in 0..3 {
        for phase in [End, Cancel] {
            let mut w = Window::idle(app());
            let p = egui::pos2(240., 100.);
            let q = egui::pos2(512., 256.);
            let start = || vec![touch(1, 1, Start), Event::PointerMoved(p), pointer(p, true)];
            if when == 0 {
                frame(&mut w, start());
            }
            recover(
                &mut w,
                if when == 1 { start() } else { vec![] },
                if when == 2 { start() } else { vec![] },
            );
            assert!(!w.ctx.input(|i| i.any_touches()));
            assert!(!input(&w).mouse_just_released(MouseButton::Left));
            frame(&mut w, vec![pointer(q, true)]);
            assert!(input(&w).mouse_down(MouseButton::Left));
            let mut late = vec![
                touch(1, 1, Move),
                Event::PointerMoved(p),
                touch(1, 1, phase),
            ];
            if phase == End {
                late.push(pointer(q, false));
            }
            late.push(Event::PointerGone);
            late.extend([key(K::Enter, true), key(K::Enter, false)]);
            frame(&mut w, late);
            assert!(input(&w).mouse_down(MouseButton::Left));
            assert!(!input(&w).mouse_just_released(MouseButton::Left));
            assert!(input(&w).key_just_pressed(Key::Enter));
            assert!(!w.ctx.input(|i| {
                i.raw
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::Touch { .. }))
            }));
            frame(&mut w, vec![pointer(q, false)]);
            assert!(input(&w).mouse_just_released(MouseButton::Left));
        }
    }
}

#[test]
fn recovery_does_not_click_a_touched_control_but_the_next_gesture_does() {
    let mut a = app();
    a.insert_resource(0_usize);
    add_ui_hook(&mut a, |w, c| {
        egui::Area::new("touch".into())
            .fade_in(false)
            .fixed_pos(egui::pos2(210., 70.))
            .show(c, |ui| {
                if ui
                    .allocate_response(egui::vec2(90., 90.), egui::Sense::click())
                    .clicked()
                {
                    *w.resources.expect_mut::<usize>() += 1;
                }
            });
    });
    let mut w = Window::idle(a);
    let p = egui::pos2(240., 100.);
    let start = || vec![touch(1, 1, Start), Event::PointerMoved(p), pointer(p, true)];
    let end = || vec![touch(1, 1, End), pointer(p, false), Event::PointerGone];
    frame(&mut w, start());
    recover(&mut w, end(), vec![]);
    assert!(
        !w.ctx
            .input(|i| i.any_touches() || i.pointer.any_down() || i.pointer.any_click())
    );
    assert_eq!(*w.world().resources.expect::<usize>(), 0);
    frame(&mut w, start());
    frame(&mut w, end());
    assert_eq!(*w.world().resources.expect::<usize>(), 1);
}

#[test]
fn hidden_press_survives_blur_until_observed_release() {
    for blur_after in [false, true] {
        let mut w = Window::idle(app());
        let blur = || vec![Event::WindowFocused(false), Event::WindowFocused(true)];
        recover(
            &mut w,
            vec![key(K::Enter, true)],
            if blur_after { vec![] } else { blur() },
        );
        if blur_after {
            frame(&mut w, blur());
        }
        frame(
            &mut w,
            vec![key(K::Enter, true), key(K::Num1, true), key(K::Num1, false)],
        );
        assert!(!input(&w).key_just_pressed(Key::Enter));
        assert!(input(&w).key_just_pressed(Key::Digit1));
        frame(
            &mut w,
            vec![
                key(K::Enter, false),
                key(K::Enter, true),
                key(K::Enter, false),
            ],
        );
        assert_eq!(
            input(&w).events(),
            [Edge::KeyPressed(Key::Enter), Edge::KeyReleased(Key::Enter)]
        );
    }
}

#[test]
fn blocked_navigation_and_commands_do_not_consume_unrelated_text() {
    for (k, mods) in [
        (K::ArrowLeft, egui::Modifiers::NONE),
        (K::Enter, egui::Modifiers::NONE),
        (K::A, egui::Modifiers::CTRL),
        (K::A, egui::Modifiers::MAC_CMD),
    ] {
        let mut w = Window::idle(app());
        let mut down = key(k, true);
        if let Event::Key { modifiers, .. } = &mut down {
            *modifiers = mods;
        }
        recover(&mut w, vec![down.clone()], vec![]);
        let text = Event::Text("独立".into());
        frame(&mut w, vec![down, text.clone(), key(k, false)]);
        assert_eq!(w.ctx.input(|i| i.raw.events.clone()), [text]);
        assert!(input(&w).events().is_empty());
    }
}

#[test]
fn secondary_tail_preserves_independent_mouse_release() {
    let mut w = Window::idle(app());
    let p = egui::pos2(512., 256.);
    recover(&mut w, vec![touch(1, 1, Start), touch(1, 2, Start)], vec![]);
    frame(&mut w, vec![pointer(p, true)]);
    // 次触点结束不带模拟鼠标序列，即便后面紧挨着独立的真实松开。
    frame(
        &mut w,
        vec![touch(1, 2, End), pointer(p, false), Event::PointerGone],
    );
    assert!(matches!(
        input(&w).events(),
        [
            Edge::PointerButton {
                button: MouseButton::Left,
                pressed: false,
                ..
            },
            Edge::PointerGone
        ]
    ));
}

#[test]
fn blocked_printable_key_filters_only_one_adjacent_text_in_the_same_batch() {
    for k in [K::Space, K::A, K::IntlBackslash] {
        let mut w = Window::idle(app());
        recover(&mut w, vec![key(k, true)], vec![]);
        let text = Event::Text("甲".into());
        let commit = Event::Ime(ImeEvent::Commit("乙".into()));
        frame(
            &mut w,
            vec![
                key(k, true),
                text.clone(),
                text.clone(),
                key(k, true),
                commit.clone(),
                key(k, true),
            ],
        );
        assert_eq!(
            w.ctx.input(|i| i.raw.events.clone()),
            [text.clone(), commit]
        );
        // 跨批或独立提交无法追溯来源，不能盲目过滤。
        frame(&mut w, vec![text.clone()]);
        assert_eq!(w.ctx.input(|i| i.raw.events.clone()), [text]);
    }
}

#[test]
fn close_during_mixed_batch_still_exits_on_first_pass() {
    let mut w = Window::idle(app());
    let mut r = visibility(None, Some(true));
    w.logic_only(&mut r);
    r.append(visibility(Some(false), Some(false)));
    r.viewports
        .get_mut(&ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    keys(&mut r, K::Enter);
    let before = w.time().frame;
    w.event(STEP, 4, r);
    assert!(w.b.repaint.closing);
    assert_eq!(w.time().frame, before + 1);
    assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
}

#[test]
fn deferred_child_cannot_consume_pending_root_events_or_weaken_held_key_guard() {
    let mut w = Window::idle(app());
    let mut pending = visibility(None, Some(true));
    pending.events.push(Event::WindowFocused(false));
    w.logic_only(&mut pending);
    // eframe 的 prepare_raw_input 将根上一次仅运行逻辑的结果追加到下一批之前，
    // 下一批也可能是 deferred 子视口的输入。
    let mut child = raw(0.);
    child.viewport_id = egui::ViewportId::from_hash_of("child");
    child
        .viewports
        .insert(child.viewport_id, Default::default());
    keys(&mut child, K::Escape);
    let original = child.events.clone();
    // 独立输入没有此前的根前缀，不能按长度截断。
    w.b.raw_input_hook(&w.ctx, &mut child);
    assert_eq!(child.events, original);
    pending.append(child);
    w.b.raw_input_hook(&w.ctx, &mut pending);
    assert_eq!(pending.events, original);
    // 第二个子批次即使恰好与前缀相同也必须原样保留。
    pending.events = vec![Event::WindowFocused(false), Event::PointerGone];
    w.b.raw_input_hook(&w.ctx, &mut pending);
    assert_eq!(
        pending.events,
        [Event::WindowFocused(false), Event::PointerGone]
    );
    frame(
        &mut w,
        vec![key(K::Enter, true), Event::WindowFocused(true)],
    );
    assert_eq!(
        input(&w).events(),
        [Edge::Focused(false), Edge::Focused(true), Edge::PointerGone]
    );
    frame(&mut w, vec![key(K::Enter, true)]);
    assert!(input(&w).events().is_empty());
}

#[test]
fn interrupted_touch_between_blocked_key_and_text_breaks_adjacency() {
    let mut w = Window::idle(app());
    recover(&mut w, vec![key(K::A, true), touch(1, 1, Start)], vec![]);
    let text = Event::Text("新".into());
    frame(
        &mut w,
        vec![
            key(K::A, true),
            touch(1, 1, End),
            Event::PointerGone,
            text.clone(),
        ],
    );
    assert_eq!(w.ctx.input(|i| i.raw.events.clone()), [text]);
}

#[test]
fn visibility_alone_does_not_finish_a_pending_recovery_before_root_ui() {
    let mut w = Window::idle(app());
    let mut pending = visibility(Some(true), None);
    w.logic_only(&mut pending);
    // 合成持续仅运行逻辑的情况。当前 Glow 通常已在可见时进入 UI。
    for key in [K::Escape, K::Num1] {
        pending.append(visibility(Some(false), Some(false)));
        keys(&mut pending, key);
        w.logic_only(&mut pending);
        assert_eq!(pending.events, [Event::PointerGone]);
    }
    pending.append(visibility(Some(false), Some(false)));
    keys(&mut pending, K::Enter);
    w.event(STEP, 4, pending);
    assert_eq!(input(&w).events(), [Edge::CancelHeld, Edge::PointerGone]);
    frame(&mut w, vec![key(K::Enter, true)]);
    assert!(input(&w).key_just_pressed(Key::Enter));
}
