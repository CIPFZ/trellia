//! 真实工作台的外帧边界，含 eframe 跳过 UI 并把输入带到下一帧的路径。
use super::*;
use std::time::Duration;
use trellia_animation::{Control, Op, Verdict};

fn raw(t: f64, events: Vec<Event>) -> RawInput {
    RawInput {
        time: Some(t),
        events,
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1280., 800.),
        )),
        ..Default::default()
    }
}
fn run(app: &mut Workbench, ctx: &Context, mut input: RawInput, passes: usize) -> Duration {
    app.filter_input(ctx, &mut input);
    let mut n = 0;
    let mut out = ctx.run_ui(input, |ui| {
        app.show(ui);
        n += 1;
        if n < passes {
            ui.ctx().request_discard("重排");
        }
    });
    out.textures_delta.clear();
    assert!(n >= passes);
    out.viewport_output[&ViewportId::ROOT].repaint_delay
}
fn fox(live: bool) -> (Workbench, Context) {
    let ctx = Context::default();
    ctx.options_mut(|o| o.max_passes = 3.try_into().unwrap());
    let mut app = Workbench::new(&ctx);
    app.navigate(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox"));
    app.finish_loading(&ctx);
    run(&mut app, &ctx, raw(0., vec![]), 1);
    if live {
        app.document.as_mut().unwrap().preview.begin().unwrap();
    }
    for _ in 0..6 {
        run(&mut app, &ctx, raw(1., vec![]), 1);
    }
    (app, ctx)
}
fn wave() -> (Workbench, Context) {
    let (mut app, ctx) = fox(true);
    let p = &mut app.document.as_mut().unwrap().preview;
    p.advance(
        0,
        &[Op {
            instance: 1,
            seq: 1,
            at: 0,
            expect: None,
            control: Control::Trigger(100),
        }],
    )
    .unwrap();
    run(&mut app, &ctx, raw(1.1, vec![]), 1);
    assert_eq!(app.document.as_ref().unwrap().preview.end(), 720);
    (app, ctx)
}
fn hidden(t: f64, minimize: bool) -> RawInput {
    let mut r = raw(t, vec![]);
    let v = r.viewports.get_mut(&ViewportId::ROOT).unwrap();
    v.minimized = Some(minimize);
    v.occluded = Some(!minimize);
    r
}
fn hide(app: &mut Workbench, ctx: &Context, with_ui: bool) -> RawInput {
    let mut h = hidden(2., !with_ui);
    if with_ui {
        run(app, ctx, h, 1);
        RawInput::default()
    } else {
        app.filter_input(ctx, &mut h);
        let _ = ctx.run_logic(&h, |_| {});
        h
    }
}
#[test]
fn restore_both_paths_and_cross_marker_once() {
    for with_ui in [false, true] {
        let (mut app, ctx) = wave();
        let mut pending = hide(&mut app, &ctx, with_ui);
        pending.append(raw(6.1, vec![]));
        run(&mut app, &ctx, pending, 3);
        for (t, at, count) in [
            (6.1, 720, 0),
            (6.2, 1440, 0),
            (6.25, 1800, 1),
            (6.3, 2160, 1),
        ] {
            run(&mut app, &ctx, raw(t, vec![]), 3);
            let p = &app.document.as_ref().unwrap().preview;
            assert_eq!((p.end(), p.history().len()), (at, count));
        }
    }
}
#[test]
fn hidden_does_not_schedule_play_or_seek() {
    for seek in [false, true] {
        let (mut app, ctx) = wave();
        if seek {
            let d = app.document.as_mut().unwrap();
            for _ in 0..400 {
                d.preview.advance(1, &[]).unwrap();
            }
            run(&mut app, &ctx, raw(1.2, vec![key(Key::ArrowLeft)]), 1);
        }
        let mut delay = Duration::ZERO;
        for i in 0..6 {
            delay = run(&mut app, &ctx, hidden(2. + i as f64, false), 1);
        }
        assert_eq!(delay, Duration::MAX);
        let d = app.document.as_ref().unwrap();
        assert_eq!(d.preview.end(), if seek { 1120 } else { 720 });
        if seek {
            assert!(d.preview.reviewing());
            assert_eq!(d.preview.status().unwrap().time, 1120);
            run(&mut app, &ctx, raw(8., vec![]), 1);
            run(&mut app, &ctx, raw(8.1, vec![]), 1);
            let p = &app.document.as_ref().unwrap().preview;
            assert_eq!(p.status().unwrap().time, 1000);
            assert!(p.history().is_empty() && !p.playing());
        }
    }
}
#[test]
fn clip_pause_focus_and_normal_long_frame() {
    for ui in [false, true] {
        let (mut app, ctx) = fox(false);
        app.document.as_mut().unwrap().preview.play();
        run(&mut app, &ctx, raw(1., vec![]), 1);
        run(&mut app, &ctx, raw(1.1, vec![]), 1);
        hide(&mut app, &ctx, ui);
        run(&mut app, &ctx, raw(6.1, vec![]), 1);
        assert_eq!(app.document.as_ref().unwrap().preview.position(), 720);
        let mut lost = raw(6.2, vec![]);
        lost.focused = false;
        run(&mut app, &ctx, lost, 1);
        assert_eq!(app.document.as_ref().unwrap().preview.position(), 1440);
        app.document.as_mut().unwrap().preview.pause();
        hide(&mut app, &ctx, ui);
        run(&mut app, &ctx, raw(10., vec![]), 1);
        assert_eq!(app.document.as_ref().unwrap().preview.position(), 1440);
    }
    let (mut app, ctx) = wave();
    run(&mut app, &ctx, raw(6.1, vec![]), 1);
    let p = &app.document.as_ref().unwrap().preview;
    assert_eq!((p.end(), p.history().len()), (36720, 2));
}
fn click(p: egui::Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(p), pointer(p, true), pointer(p, false)]
}
#[test]
fn hidden_discards_uncommitted_input() {
    let (mut app, ctx) = fox(true);
    let p = app.canvas.center();
    run(&mut app, &ctx, raw(1., vec![pointer(p, true)]), 1);
    let mut h = hidden(2., true);
    h.events = click(p);
    h.events.push(key(Key::Space));
    app.filter_input(&ctx, &mut h);
    let _ = ctx.run_logic(&h, |_| {});
    h.append(raw(6., vec![pointer(p, false)]));
    run(&mut app, &ctx, h, 1);
    run(&mut app, &ctx, raw(6.1, vec![]), 1);
    let preview = &app.document.as_ref().unwrap().preview;
    assert!(preview.playing() && preview.receipts().is_empty());
}
#[test]
fn click_precedes_next_pause_and_paused_click_is_not_queued() {
    let (mut app, ctx) = fox(true);
    let p = app.canvas.center();
    run(&mut app, &ctx, raw(1.1, click(p)), 1);
    assert_eq!(app.document.as_ref().unwrap().preview.receipts().len(), 1);
    run(&mut app, &ctx, raw(1.2, vec![key(Key::Space)]), 1);
    run(&mut app, &ctx, raw(1.3, click(p)), 1);
    let d = app.document.as_mut().unwrap();
    assert!(!d.preview.playing());
    d.preview.play();
    run(&mut app, &ctx, raw(1.4, vec![]), 1);
    assert_eq!(app.document.as_ref().unwrap().preview.receipts().len(), 1);
}
#[test]
fn two_clicks_same_generation_in_three_passes() {
    let (mut app, ctx) = fox(true);
    let p = app.canvas.center();
    let mut events = click(p);
    events.extend(click(p));
    run(&mut app, &ctx, raw(1., events), 3);
    run(&mut app, &ctx, raw(1.25, vec![]), 3);
    let preview = &app.document.as_ref().unwrap().preview;
    assert_eq!(
        preview
            .receipts()
            .iter()
            .map(|a| (a.seq, a.verdict))
            .collect::<Vec<_>>(),
        [(1, Verdict::Accepted), (2, Verdict::Stale)]
    );
    assert_eq!(preview.history().len(), 1);
    assert_eq!(preview.history()[0].time, 1800);
}
#[test]
fn escape_or_focus_loss_cancels_press() {
    for escape in [true, false] {
        let (mut app, ctx) = fox(true);
        let p = app.canvas.center();
        run(&mut app, &ctx, raw(1., vec![pointer(p, true)]), 1);
        let mut r = raw(
            1.01,
            if escape {
                vec![key(Key::Escape)]
            } else {
                vec![Event::WindowFocused(false)]
            },
        );
        r.focused = escape;
        run(&mut app, &ctx, r, 1);
        run(&mut app, &ctx, raw(1.02, vec![pointer(p, false)]), 1);
        run(&mut app, &ctx, raw(1.03, vec![]), 1);
        assert!(app.document.as_ref().unwrap().preview.receipts().is_empty());
    }
}

#[test]
fn click_uses_last_visible_attachment_before_advance() {
    let (mut app, ctx) = fox(true);
    let p = app.canvas.center();
    run(&mut app, &ctx, raw(1., click(p)), 1);
    run(&mut app, &ctx, raw(1.24, vec![]), 1);
    let d = app.document.as_ref().unwrap();
    let hand = d.pose().parts().last().unwrap();
    assert_eq!(hand.attachment, 4);
    let v = hand.origin + (hand.u + hand.v) * 0.5;
    let pos = p + egui::Vec2::from(app.view.offset()) + egui::vec2(v.x, v.y) * app.view.zoom();
    run(&mut app, &ctx, raw(1.25, click(pos)), 3);
    let d = app.document.as_ref().unwrap();
    assert_eq!(d.pose().parts().last().unwrap().attachment, 3);
    assert_eq!(d.preview.receipts()[1].verdict, Verdict::Busy);
    assert_eq!(d.preview.history().len(), 1);
}

#[test]
fn modal_and_composition_never_deliver_canvas_clicks() {
    let (mut app, ctx) = fox(true);
    let p = app.canvas.center();
    app.prompt();
    run(&mut app, &ctx, raw(1., vec![]), 1);
    let mut events = click(p);
    events.push(Event::Ime(ImeEvent::Preedit {
        text: "shou".into(),
        active_range_chars: None,
    }));
    events.push(key(Key::Escape));
    run(&mut app, &ctx, raw(1.01, events), 1);
    assert!(app.dialog);
    run(
        &mut app,
        &ctx,
        raw(1.02, vec![Event::Ime(ImeEvent::Commit("手".into()))]),
        1,
    );
    run(&mut app, &ctx, raw(1.03, vec![key(Key::Escape)]), 1);
    assert!(!app.dialog);
    assert!(app.document.as_ref().unwrap().preview.receipts().is_empty());
}
