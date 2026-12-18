use super::*;
use crate::dialogue::{reader::Phase, widget::Target};
use trellia::egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};

struct Demo(HeadlessRunner);
fn key(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            pressed,
            physical_key: None,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .to_vec()
}
fn click(pos: Pos2) -> Vec<Event> {
    let mut events = vec![Event::PointerMoved(pos)];
    events.extend([true, false].map(|pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }));
    events
}
impl Demo {
    fn new(cfg: DialogueConfig) -> Self {
        let mut app = assemble(Arc::new(Chapter::from_ron(FOG).unwrap()), cfg).unwrap();
        trellia::scene::add_ui_hook(&mut app, |_, ctx| {
            if ctx.current_pass_index() == 0 {
                ctx.request_discard("重复绘制")
            }
        });
        let mut d = Self(trellia::run_headless(app));
        d.idle();
        d.idle();
        d.idle();
        d
    }
    fn world(&self) -> &World {
        self.0.app().world()
    }
    fn ui(&self) -> &DialogueUi {
        self.world().resources.expect::<DialogueUi>()
    }
    fn view(&self) -> View<'_> {
        self.world().resources.expect::<Host>().session.view()
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.0.frame_ui(
            RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            0.,
        );
    }
    fn idle(&mut self) {
        self.frame(vec![])
    }
    fn tap(&mut self, k: Key) {
        self.frame(key(k))
    }
    fn op(&mut self, k: Key) {
        let prior = self.view().ticket();
        self.tap(k);
        assert_eq!(prior, self.view().ticket());
        assert_eq!(self.ui().reader.phase(), Phase::Pending);
        self.idle();
        assert_ne!(self.view().ticket(), prior);
    }
    fn advance(&mut self) {
        self.tap(Key::Enter);
        assert_eq!(self.ui().reader.phase(), Phase::Full);
        self.op(Key::Enter)
    }
    fn check(&self, id: &str) {
        let view = self.view();
        assert_eq!(view.point().node(), id);
        assert_eq!(self.ui().reader.text().as_deref(), view.point().text());
    }
}

#[test]
fn round_trip_via_ui() {
    let mut d = Demo::new(DialogueConfig::default());
    assert!(
        d.world()
            .resources
            .get::<crate::dialogue::story::Story>()
            .is_none()
    );
    d.check("S1");
    d.advance();
    d.check("C1");
    d.op(Key::Enter);
    d.check("S2");
    d.advance();
    d.check("S4");
    d.advance();
    d.check("C2");
    d.tap(Key::S);
    d.idle();
    d.tap(Key::ArrowDown);
    d.op(Key::Enter);
    d.check("S6");
    d.advance();
    d.check("E2");
    d.op(Key::L);
    d.check("C2");
    assert_eq!(d.view().checkpoints().count(), 1);
    d.op(Key::Enter);
    d.check("S5");
    d.advance();
    d.check("E1");
    assert_eq!(d.0.take_audio_log().len(), 1);
}

impl Demo {
    fn click(&mut self, target: Target) {
        let p = self.ui().target_rect(target).expect("可定位按钮").center();
        self.frame(click(p))
    }
    fn field(&self) -> Field {
        *self.world().resources.expect::<Field>()
    }
    fn mailbox(&mut self) -> &mut StoryMailbox {
        self.0
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<StoryMailbox>()
    }
    fn scenes(&mut self) -> &mut SceneCommands {
        self.0
            .app_mut()
            .world_mut()
            .resources
            .expect_mut::<SceneCommands>()
    }
}

#[test]
fn shared_pointer_only_restores_and_history_blocks_background() {
    use super::story_ui::Tool;
    let mut d = Demo::new(DialogueConfig {
        keyboard: KeyboardPolicy::Shared,
        ..DialogueConfig::default()
    });
    d.tap(Key::Enter);
    assert_eq!(d.field().keys, 1);
    assert_eq!(d.ui().reader.phase(), Phase::Reveal);
    let body = d.ui().target_rect(Target::Body).unwrap().center();
    d.frame([click(body), click(body)].concat());
    assert_eq!(d.ui().reader.phase(), Phase::Pending);
    d.idle();
    d.idle();
    d.check("C1");
    d.click(Target::Story(Tool::Save));
    d.idle();
    assert_eq!(d.mailbox().saved.as_deref(), Some("C1"));
    d.click(Target::Choice { visit: 2, index: 1 });
    d.idle();
    d.check("S3");
    d.click(Target::Story(Tool::Restore));
    d.idle();
    d.check("C1");
    d.click(Target::HistoryOpen);
    d.idle();
    assert!(d.ui().reader.history_open());
    d.frame(click(Pos2::new(1279., 1.)));
    assert_eq!(d.field().presses, 0);
    d.tap(Key::Escape);
    assert!(!d.ui().reader.history_open());
    assert_eq!(d.field().keys, 1);
}

#[test]
fn replay_back_skip_and_restart() {
    let mut d = Demo::new(DialogueConfig::default());
    d.advance();
    d.op(Key::Enter);
    d.advance();
    assert_eq!(d.0.take_audio_log().len(), 1);
    // S4 是未读。跳过不移动，失败回到原揭字进度。
    d.tap(Key::K);
    d.idle();
    d.check("S4");
    assert_eq!(d.ui().reader.phase(), Phase::Reveal);
    d.advance();
    d.check("C2");
    for target in ["S4", "S2", "C1"] {
        d.tap(Key::H);
        d.op(Key::B);
        d.check(target);
        assert!(!d.ui().reader.history_open());
    }
    d.tap(Key::ArrowDown);
    d.op(Key::Enter);
    d.check("S3");
    d.advance();
    d.check("S4");
    d.op(Key::K);
    d.check("C2");
    assert_eq!(d.view().point().options().count(), 1);
    assert_eq!(d.0.take_audio_log().len(), 1);
    d.op(Key::Enter);
    d.advance();
    d.check("E2");
    d.op(Key::R);
    d.check("S1");
    d.op(Key::K);
    d.check("C1");
    d.op(Key::Enter);
    d.op(Key::K);
    d.check("C2");
    assert!(d.0.take_audio_log().is_empty());
}

struct Overlay(bool);
impl Scene for Overlay {
    fn name(&self) -> &'static str {
        "Modal"
    }
    fn blocks_draw_below(&self) -> bool {
        self.0
    }
    fn blocks_update_below(&self) -> bool {
        !self.0
    }
}

#[test]
fn menu_blocks_delivery_and_does_not_retrigger_on_close() {
    let mut d = Demo::new(DialogueConfig::default());
    d.tap(Key::Enter);
    d.tap(Key::Enter);
    d.mailbox().save();
    d.scenes().push(Overlay(false));
    d.idle();
    assert_eq!(d.view().point().node(), "C1");
    assert_eq!(d.mailbox().saved.as_deref(), Some("C1"));
    assert!(d.mailbox().blocked());
    assert_eq!(d.ui().reader.phase(), Phase::Pending);
    d.scenes().push(Overlay(true));
    d.tap(Key::Enter);
    d.scenes().replace(Overlay(true));
    d.idle();
    d.scenes().pop();
    d.idle();
    assert!(d.mailbox().blocked());
    d.scenes().pop();
    d.tap(Key::Enter);
    d.idle();
    d.check("C1");
    assert_eq!(d.view().sequence(), 1);
    assert_eq!(d.ui().reader.phase(), Phase::Choice);
}

#[test]
fn same_frame_exit_suppresses_cue() {
    let mut d = Demo::new(DialogueConfig::default());
    d.advance();
    d.op(Key::Enter);
    d.check("S2");
    d.tap(Key::Enter);
    d.tap(Key::Enter);
    d.scenes().clear();
    d.idle();
    assert!(d.0.take_audio_log().is_empty());
    assert!(!d.world().resources.contains::<Host>());
}

#[test]
fn rejection_retry_requires_original_binding_ticket_and_attempt() {
    let mut d = Demo::new(DialogueConfig::default());
    let m = d.mailbox();
    let wrong = || Op::Apply(Action::Choose("missing".into()));
    let first = m.submit(wrong()).unwrap();
    assert!(m.submit(wrong()).is_err());
    let world = d.0.app_mut().world_mut();
    update(world);
    let m = d.mailbox();
    assert!(matches!(m.take(Some(&first)), Some(Reply::Reject(_))));
    let second = m.submit(wrong()).unwrap();
    assert_eq!(first.ticket, second.ticket);
    assert_ne!(first.attempt, second.attempt);
    update(d.0.app_mut().world_mut());
    let m = d.mailbox();
    assert!(m.take(Some(&first)).is_none());
    let mut foreign = second.clone();
    foreign.binding = Binding::new();
    assert!(m.take(Some(&foreign)).is_none());
    let (other, _) = Session::start(Arc::new(Chapter::from_ron(FOG).unwrap())).unwrap();
    let mut same_visit = second.clone();
    same_visit.ticket = other.view().ticket();
    assert!(m.take(Some(&same_visit)).is_none());
    assert!(matches!(m.take(Some(&second)), Some(Reply::Reject(_))));
    assert!(m.take(Some(&second)).is_none());
    assert_eq!(d.view().sequence(), 0);
    let m = d.mailbox();
    m.attempt = u64::MAX;
    m.skipping = Some(second);
    assert!(m.submit(Op::Apply(Action::SkipRead)).is_err());
    assert!(m.skip().is_none());
    assert!(matches!(m.slot, Slot::Idle));
}

#[test]
fn cancel_only_own_skip_while_obscured() {
    let bytes=br#"(format:1,work:"w",chapter:"c",version:"r",start:"a",vars:[],nodes:[("a",Line(text:"again",next:"a"))])"#;
    let app = assemble(
        Arc::new(Chapter::from_ron(bytes).unwrap()),
        DialogueConfig::default(),
    )
    .unwrap();
    let mut d = Demo(trellia::run_headless(app));
    d.idle();
    d.idle();
    d.idle();
    d.advance();
    d.tap(Key::K);
    d.idle();
    assert_eq!(d.view().visit(), 10);
    assert_eq!(d.ui().reader.phase(), Phase::Pending);
    let run = d.mailbox().skip().unwrap();
    cover(d.0.app_mut().world_mut(), true);
    d.scenes().push(Overlay(true));
    d.tap(Key::Escape);
    assert_eq!(d.mailbox().skip().as_ref(), Some(&run));
    d.mailbox().cancel_skip(&run);
    d.scenes().pop();
    d.idle();
    d.idle();
    assert_eq!(d.view().visit(), 10);
    assert_ne!(d.ui().reader.phase(), Phase::Pending);
    d.tap(Key::K);
    d.mailbox().cancel_skip(&run);
    d.idle();
    assert_eq!(d.view().visit(), 18);
    d.tap(Key::K);
    d.idle();
    assert_eq!(d.view().visit(), 26);
    assert!(d.mailbox().skip().is_none());
}

#[test]
fn simulation_update_and_keyboard_are_independent() {
    for freeze in [true, false] {
        for block in [true, false] {
            for keyboard in [KeyboardPolicy::Shared, KeyboardPolicy::Exclusive] {
                let app = assemble_layer(
                    Arc::new(Chapter::from_ron(FOG).unwrap()),
                    DialogueConfig {
                        font: None,
                        freeze,
                        keyboard,
                    },
                    block,
                )
                .unwrap();
                let mut d = Demo(trellia::run_headless(app));
                d.idle();
                d.idle();
                d.idle();
                d.0.frame_ui(
                    RawInput {
                        events: key(Key::Enter),
                        focused: true,
                        ..Default::default()
                    },
                    0.06,
                );
                let exclusive = keyboard == KeyboardPolicy::Exclusive;
                assert_eq!(d.field().ticks > 1, !block && !freeze);
                assert_eq!(d.field().keys, u32::from(!block && !exclusive));
                assert_eq!(
                    d.ui().reader.phase(),
                    if exclusive {
                        Phase::Full
                    } else {
                        Phase::Reveal
                    }
                );
                d.frame(click(Pos2::new(1100., 150.)));
                assert_eq!(d.field().hits, u32::from(!block));
                if !exclusive {
                    d.click(Target::Body)
                }
                d.click(Target::Body);
                d.idle();
                d.check("C1");
                assert_eq!(d.view().sequence(), 1);
            }
        }
    }
}

#[test]
fn only_story_choices_hide_counter_labels() {
    fn labels(d: &Demo) -> Vec<&str> {
        d.0.last_draw_list()
            .iter()
            .filter_map(|cmd| match &cmd.kind {
                DrawKind::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
    let mut d = Demo::new(DialogueConfig::default());
    assert_eq!(labels(&d).len(), 2);
    d.advance();
    d.check("C1");
    assert!(labels(&d).is_empty());
    assert!(d.0.last_draw_list().iter().any(|cmd| matches!(
        &cmd.kind, DrawKind::Rect { rect, .. } if *rect == crate::dialogue::COUNTER_RECT
    )));
    d.frame(click(Pos2::new(1100., 150.)));
    assert_eq!(d.field().hits, 1);
    assert!(labels(&d).is_empty());
    d.op(Key::Enter);
    assert_eq!(labels(&d), ["背景点击 1", "模拟步 0 · 游戏按键 0"]);

    let mut fixed = Demo(trellia::run_headless(crate::dialogue::build_app(
        DialogueConfig::default(),
    )));
    for _ in 0..3 {
        fixed.idle();
    }
    fixed.tap(Key::Enter);
    fixed.tap(Key::Enter);
    fixed.idle();
    assert_eq!(fixed.ui().reader.phase(), Phase::Choice);
    assert_eq!(labels(&fixed).len(), 2);
}

#[test]
fn f2_preview_rejects_hidden_invalid_text_before_font_io() {
    let raw = r#"(format:1,work:"w",chapter:"c",version:"v",start:"E",vars:[],nodes:[
       ("E",End), ("Z",Choice(options:[(id:"o",label:"bad\nlabel",next:"E")]))])"#;
    let chapter = Chapter::from_ron(raw.as_bytes()).unwrap();
    let err = build_story_app_with(
        FontSource::parse("no-font"),
        true,
        KeyboardPolicy::Exclusive,
        Launch::Preview(Arc::new(chapter)),
    )
    .err()
    .unwrap();
    assert!(err.contains("display control Z Label o"), "{err}");
    assert!(!err.contains("bad"));
}

#[test]
fn f4_preview_is_bound_to_one_chapter_and_never_inherits_a_slot() {
    let open = |text: &str| {
        let src = format!(
            r#"(format:1,work:"fog",version:"r1",chapter:"river",start:"S1",
            vars:[], nodes:[("S1",Line(text:"{text}",cue:"unknown",next:"E")),("E",End)])"#
        );
        let chapter = Arc::new(Chapter::from_ron(src.as_bytes()).unwrap());
        let (c, external) = Launch::Preview(chapter.clone()).prepare().unwrap();
        assert!(external && Arc::ptr_eq(&chapter, &c));
        let app = assemble_mode(c, DialogueConfig::default(), external).unwrap();
        let mut demo = Demo(trellia::run_headless(app));
        for _ in 0..3 {
            demo.idle();
        }
        assert!(demo.mailbox().external);
        assert!(Arc::ptr_eq(
            &chapter,
            &demo.world().resources.expect::<Host>().chapter
        ));
        demo
    };
    let mut first = open("旧稿");
    first.tap(Key::S);
    first.idle();
    first.advance();
    first.check("E");
    let mut next = open("新稿");
    let fresh = next.world().resources.expect::<Host>();
    assert!(fresh.slot.is_none() && fresh.seen.is_empty());
    first.op(Key::L);
    assert_eq!(first.ui().reader.text().as_deref(), Some("旧稿"));
    let host = first.world().resources.expect::<Host>();
    assert!(host.slot.is_some() && host.seen.len() == 1);
    let ticket = next.view().ticket();
    for k in [Key::K, Key::L] {
        next.tap(k);
        next.idle();
    }
    assert_eq!(next.ui().reader.text().as_deref(), Some("新稿"));
    assert_eq!(next.view().ticket(), ticket);
    assert!(first.0.take_audio_log().is_empty() && next.0.take_audio_log().is_empty());
}

#[test]
fn f2_preview_counts_bytes_clusters_blank_rows_and_hidden_labels() {
    fn admit(speaker: &str, body: &str, last: &str) -> Result<(), String> {
        let options = (0..5)
            .map(|i| format!(r#"(id:"o{i}",label:"{}",next:"E"),"#, "a".repeat(24)))
            .collect::<String>();
        let src = format!(
            r#"(format:1,work:"w",chapter:"c",version:"v",start:"L",vars:[],nodes:[
            ("L",Line(speaker:{speaker:?},text:{body:?},next:"C")),
            ("C",Choice(options:[{options}(id:"z",label:{last:?},when:Not(Always),next:"E")])),
            ("E",End)])"#
        );
        admission::admit(&Chapter::from_ron(src.as_bytes()).unwrap())
    }
    let speaker = "🦊".repeat(8);
    let body = "🦊".repeat(128);
    admit(&speaker, &body, "12345678").unwrap();
    for (s, b, l, reason) in [
        (&format!("{speaker}a")[..], "x", "z", "bytes"),
        ("123456789", "x", "z", "units"),
        ("", &format!("{body}a"), "z", "bytes"),
        ("", &format!("{}\n\n", "x".repeat(127)), "z", "units"),
        ("", &format!("x{}", "\n".repeat(9)), "z", "lf"),
        ("", &format!("x{}", "\u{301}".repeat(16)), "z", "cluster"),
        ("", "x", "\u{200b}", "invisible"),
        ("", "x", "123456789", "group"),
    ] {
        let err = admit(s, b, l).unwrap_err();
        assert!(err.starts_with(&format!("display {reason} ")), "{err}");
    }
}

#[test]
fn f2_preview_charges_repeated_bytes_but_counts_each_scalar_once() {
    fn admit(bodies: &[String]) -> Result<(), String> {
        let mut src = String::from(
            r#"(format:1,work:"w",chapter:"c",version:"v",start:"E",vars:[],nodes:[("E",End)"#,
        );
        for (i, body) in bodies.iter().enumerate() {
            src.push_str(&format!(r#",("L{i}",Line(text:"{body}",next:"E"))"#));
        }
        src.push_str("])");
        admission::admit(&Chapter::from_ron(src.as_bytes()).unwrap())
    }
    let mut bodies = vec!["🦊".repeat(128); 128];
    admit(&bodies).unwrap();
    bodies.push("x".into());
    assert!(admit(&bodies).unwrap_err().starts_with("display total "));
    let mut unique: Vec<String> = (0..16)
        .map(|i| {
            (0..128)
                .map(|j| char::from_u32(0x4e00 + i * 128 + j).unwrap())
                .collect()
        })
        .collect();
    admit(&unique).unwrap();
    unique.push("x".into());
    assert!(admit(&unique).unwrap_err().starts_with("display scalars "));
}

mod local;
