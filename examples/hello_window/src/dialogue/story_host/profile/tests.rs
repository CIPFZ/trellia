//! UC-86。用真实 Update、文件、线程和步骤边界检验宿主。UI 另测完整输入。
use super::*;
use ProfileCmd::*;
use std::{fs, path::PathBuf};
use trellia::egui::{Event, RawInput};

struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        let tmp = std::env::temp_dir();
        #[cfg(unix)]
        let tmp = tmp.canonicalize().unwrap();
        let path = tmp.join(format!(
            "trellia-profile-runtime-{}-{name}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0)
            && !std::thread::panicking()
        {
            panic!("{e}")
        }
    }
}

struct Demo(HeadlessRunner);
#[derive(Default)]
struct Probe {
    cmd: Option<ProfileCmd>,
    token: Option<Token>,
    rejected: bool,
    lamps: usize,
}
impl Demo {
    fn open(dir: &Directory, create: bool) -> Self {
        let mut app = test_app(dir.0.clone(), DialogueConfig::default());
        app.insert_resource(Probe::default());
        add_ui_hook(&mut app, |w, ctx| {
            if ctx.current_pass_index() != 0 {
                return;
            }
            let Some(mut m) = w.resources.remove::<StoryMailbox>() else {
                return;
            };
            let probe = w.resources.expect_mut::<Probe>();
            if let Some(token) = probe.token.as_ref()
                && let Some(reply) = m.take(Some(token))
            {
                probe.token = None;
                probe.lamps += usize::from(m.take_lamp());
                assert!(!m.take_lamp());
                probe.rejected = matches!(reply, Reply::Reject(_));
            }
            if let Some(cmd) = probe.cmd.take() {
                assert!(probe.token.is_none());
                probe.rejected = false;
                probe.token = m.profile_submit(cmd, ctx).unwrap();
            }
            w.resources.insert(m);
        });
        let mut d = Self(trellia::run_headless(app));
        d.idle();
        d.finish();
        if create {
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
            assert!(!d.world().resources.contains::<Host>());
            test_create(d.mutable());
            d.idle();
            d.finish();
        }
        d.idle();
        d
    }
    fn world(&self) -> &World {
        self.0.app().world()
    }
    fn mutable(&mut self) -> &mut World {
        self.0.app_mut().world_mut()
    }
    fn host(&self) -> &Host {
        self.world().resources.expect()
    }
    fn game(&self) -> &Game {
        self.world().resources.expect()
    }
    fn view(&self) -> &ProfileView {
        self.world()
            .resources
            .expect::<StoryMailbox>()
            .profile
            .as_ref()
            .unwrap()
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
    fn finish(&mut self) {
        wait_worker(self.mutable());
        self.idle()
    }
    fn queue(&mut self, cmd: ProfileCmd) {
        self.mutable().resources.expect_mut::<Probe>().cmd = Some(cmd);
        self.idle();
    }
    fn begin(&mut self, cmd: ProfileCmd) {
        self.queue(cmd);
        self.idle();
    }
    fn step(&mut self, cmd: ProfileCmd) {
        let old = self.view().clone();
        let choice = choosing(self.world());
        let seen = self.host().seen.clone();
        self.begin(cmd);
        assert_eq!(self.view().phase, ProfilePhase::Busy);
        assert_eq!(self.view().node, old.node);
        assert_eq!(self.view().lit, old.lit);
        assert_eq!(self.host().seen, seen);
        assert_eq!(choosing(self.world()), choice);
        self.finish();
        assert_eq!(
            self.view().phase,
            ProfilePhase::Idle,
            "{}",
            self.view().message
        );
        assert_eq!(self.view().version, old.version + 1);
        assert_eq!(
            self.game().current,
            self.game().store.as_ref().unwrap().verify().unwrap()
        );
        assert_eq!(
            self.host().session.snapshot().encode().unwrap(),
            self.game().current.current
        );
        assert!(self.world().resources.expect::<Probe>().token.is_none());
    }
    fn point(&self, v: u64, node: &str, n: u64) {
        assert_eq!(
            (
                self.view().version,
                self.view().node.as_str(),
                self.game().current.n
            ),
            (v, node, n)
        );
        assert_eq!(self.view().lit, n != 0);
        assert_eq!(self.game().current.first, u64::from(n != 0));
    }
    fn back(&mut self, node: &str) {
        let id = self
            .host()
            .session
            .view()
            .checkpoints()
            .find(|(_, p)| p.node() == node)
            .unwrap()
            .0;
        self.step(Apply(Action::Back(id)));
    }
    fn c2(&mut self) {
        for cmd in [advance(), choose("light"), advance(), advance()] {
            self.step(cmd)
        }
    }
}
fn choose(id: &str) -> ProfileCmd {
    Apply(Action::Choose(id.into()))
}
fn advance() -> ProfileCmd {
    Apply(Action::Advance)
}
fn confirm() -> ProfileCmd {
    Confirm {
        cancel: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(30., 20.)),
        layer: egui::LayerId::new(egui::Order::Foreground, egui::Id::new("trellia-profile")),
    }
}

#[test]
fn uc86_confirm_and_resume() {
    let dir = Directory::new("l3");
    let mut d = Demo::open(&dir, true);
    d.point(1, "S1", 0);
    d.c2();
    d.step(Save);
    d.point(6, "C2", 0);
    assert_eq!(d.game().current.bookmark_v, 5);
    d.step(choose("signal"));
    d.point(7, "S5", 0);
    d.step(confirm());
    d.point(8, "E1", 1);
    assert_eq!(d.world().resources.expect::<Probe>().lamps, 1);
    assert!(d.host().seen.contains(&s5()));
    d.back("C2");
    d.step(choose("bottle"));
    d.step(advance());
    d.point(11, "E2", 1);
    drop(d);
    let mut d = Demo::open(&dir, false);
    d.point(11, "E2", 1);
    assert!(d.host().seen.is_empty());
    assert_eq!(d.host().session.view().checkpoints().count(), 1);
    assert!(d.0.take_audio_log().is_empty());
    d.begin(Preview);
    assert!(matches!(&d.view().phase,ProfilePhase::Preview{node,source:5,..} if node=="C2"));
    d.begin(Cancel);
    d.point(11, "E2", 1);
    d.begin(Preview);
    d.step(Load);
    d.point(12, "C2", 1);
    d.step(choose("signal"));
    d.step(confirm());
    d.point(14, "E1", 2);
    assert_eq!(d.world().resources.expect::<Probe>().lamps, 0);
    d.step(Restart);
    d.point(15, "S1", 2);
    assert_eq!(d.host().session.view().checkpoints().count(), 1);
    assert_eq!(d.game().current.bookmark_v, 5);
}

#[test]
fn l2_replayed_s5_needs_fresh_consent() {
    let dir = Directory::new("l2");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.step(confirm());
    d.back("S5");
    for cmd in [advance(), Apply(Action::SkipRead), choose("signal")] {
        d.begin(cmd);
        assert!(d.world().resources.expect::<Probe>().rejected);
        d.point(8, "S5", 1);
    }
    d.queue(confirm());
    d.frame(vec![
        Event::WindowFocused(false),
        Event::WindowFocused(true),
    ]);
    d.idle();
    d.point(8, "S5", 1);
    d.step(confirm());
    d.point(9, "E1", 2);
}

#[test]
fn l4_both_bottle_routes_and_read_skip() {
    let dir = Directory::new("l4");
    let mut d = Demo::open(&dir, true);
    d.begin(Apply(Action::SkipRead));
    assert!(d.world().resources.expect::<Probe>().rejected);
    d.c2();
    d.step(choose("bottle"));
    d.step(advance());
    d.point(7, "E2", 0);
    d.back("C1");
    d.step(choose("leave"));
    d.step(advance());
    d.step(advance());
    d.step(choose("bottle"));
    d.step(advance());
    d.point(13, "E2", 0);
    d.step(Restart);
    d.step(Apply(Action::SkipRead));
    d.step(choose("light"));
    d.step(Apply(Action::SkipRead));
    d.point(17, "C2", 0);
}

#[test]
fn l5_lock_includes_idle_and_awaiting_ack() {
    let dir = Directory::new("l5");
    let mut d = Demo::open(&dir, true);
    let locked = || {
        assert!(matches!(
            Store::open(&dir.0, Arc::new(Chapter::from_ron(FOG).unwrap())),
            Err(Error::Busy)
        ))
    };
    locked();
    d.begin(advance());
    locked();
    wait_worker(d.mutable());
    locked();
    d.idle();
    d.mutable()
        .resources
        .expect_mut::<StoryMailbox>()
        .profile_exit();
    d.idle();
    let fresh = Demo::open(&dir, false);
    fresh.point(2, "C1", 0);
}

#[test]
fn l11_overwrite_and_restore_e1_is_quiet() {
    let dir = Directory::new("l11");
    let mut d = Demo::open(&dir, true);
    d.step(Save);
    d.c2();
    d.step(choose("signal"));
    d.step(confirm());
    d.begin(Save);
    assert_eq!(d.view().phase, ProfilePhase::Overwrite);
    d.begin(Cancel);
    assert_eq!(d.game().current.bookmark_v, 1);
    d.begin(Save);
    d.step(Overwrite);
    d.step(Restart);
    d.begin(Preview);
    d.step(Load);
    d.point(11, "E1", 1);
    assert_eq!(d.host().session.view().checkpoints().count(), 1);
}

#[test]
fn l6_lost_ack_requires_check_and_does_not_reissue() {
    let dir = Directory::new("l6");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.probe(|stage| {
        if stage == "reopened" {
            Err(Error::Failed)
        } else {
            Ok(())
        }
    });
    d.begin(confirm());
    d.finish();
    d.point(6, "S5", 0);
    assert_eq!(d.view().phase, ProfilePhase::Unknown);
    d.begin(Check);
    d.finish();
    d.point(7, "E1", 1);
    assert!(
        !d.mutable()
            .resources
            .expect_mut::<StoryMailbox>()
            .take_lamp()
    );
}

#[test]
fn l7_cover_retains_ack_and_discards_confirmation() {
    let dir = Directory::new("l7");
    let mut d = Demo::open(&dir, true);
    d.begin(advance());
    super::super::cover(d.mutable(), true);
    d.finish();
    d.point(1, "S1", 0);
    super::super::cover(d.mutable(), false);
    d.idle();
    d.point(2, "C1", 0);
    d.step(choose("light"));
    d.step(advance());
    d.step(advance());
    d.step(choose("signal"));
    d.queue(confirm());
    super::super::cover(d.mutable(), true);
    super::super::cover(d.mutable(), false);
    d.idle();
    d.point(6, "S5", 0);
    assert!(d.world().resources.expect::<Probe>().rejected);
}

#[test]
fn l10_unpublished_save_keeps_ticket_step_requires_reset() {
    let dir = Directory::new("l10");
    let mut d = Demo::open(&dir, true);
    d.step(advance());
    let ticket = d.host().session.view().ticket();
    d.probe(|stage| {
        if stage == "create" {
            Err(Error::Failed)
        } else {
            Ok(())
        }
    });
    for cmd in [Save, choose("light")] {
        d.begin(cmd);
        d.finish();
        d.point(2, "C1", 0);
        if d.view().phase == ProfilePhase::Idle {
            assert_eq!(ticket, d.host().session.view().ticket());
            assert_eq!(d.host().session.view().checkpoints().count(), 2);
        } else {
            assert_eq!(d.view().phase, ProfilePhase::Reset);
            d.begin(Reset);
            assert_ne!(ticket, d.host().session.view().ticket());
            assert_eq!(d.host().session.view().checkpoints().count(), 1);
        }
    }
    assert_eq!(d.host().seen.len(), 1);
}
mod faults;

#[test]
fn l1_close_cancels_queued_creation() {
    let dir = Directory::new("cancel");
    let mut run = trellia::run_headless(test_app(dir.0.clone(), DialogueConfig::default()));
    run.frame_ui(RawInput::default(), 0.);
    wait_worker(run.app_mut().world_mut());
    run.frame_ui(RawInput::default(), 0.);
    test_create(run.app_mut().world_mut());
    let mut raw = RawInput::default();
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    run.frame_ui(raw, 0.);
    assert!(!run.app().world().resources.contains::<Host>());
    assert!(!run.app().world().resources.contains::<Worker>());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn l2_clock_reset_and_viewport_change_veto_queued_consent() {
    let dir = Directory::new("clock");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.queue(confirm());
    d.mutable()
        .resources
        .expect_mut::<SimulationControl>()
        .request_clock_reset();
    d.idle();
    assert!(d.world().resources.expect::<Probe>().rejected);
    d.queue(confirm());
    d.0.frame_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(823., 581.),
            )),
            ..Default::default()
        },
        0.,
    );
    assert!(d.world().resources.expect::<Probe>().rejected);
    d.point(6, "S5", 0);
    assert_eq!(d.host().session.view().point().node(), "S5");
}

#[test]
fn l5_old_request_and_lamp_cannot_complete_new_recipient() {
    let dir = Directory::new("old");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.queue(confirm());
    let old = d
        .mutable()
        .resources
        .expect_mut::<StoryMailbox>()
        .bridge
        .request
        .take()
        .unwrap();
    drop(d);
    let mut d = Demo::open(&dir, false);
    d.queue(confirm());
    let m = d.mutable().resources.expect_mut::<StoryMailbox>();
    let fresh = m.bridge.request.as_ref().unwrap().tag.token.clone();
    m.bridge.lamp = Some(old.tag.clone());
    assert!(!m.take_lamp());
    assert_ne!(fresh, old.tag.token);
    let mut m = d.mutable().resources.remove::<StoryMailbox>().unwrap();
    let mut game = d.mutable().resources.remove::<Game>().unwrap();
    let mut worker = d.mutable().resources.remove::<Worker>().unwrap();
    let host = d.mutable().resources.expect_mut::<Host>();
    game.accept(host, &mut m, &mut worker, old).unwrap();
    assert!(matches!(m.slot, Slot::Idle));
    d.mutable().resources.insert(m);
    d.mutable().resources.insert(game);
    d.mutable().resources.insert(worker);
    d.idle();
    d.finish();
    d.point(7, "E1", 1);
}

#[test]
fn l7_close_before_or_after_permit_retains_lock_until_worker_finishes() {
    use std::sync::Barrier;
    for (stage, expected) in [("before_link", 1), ("permit", 2)] {
        let dir = Directory::new(stage);
        let mut d = Demo::open(&dir, true);
        let signal = Arc::new(Barrier::new(2));
        let latch = signal.clone();
        d.probe(move |at| {
            if at == stage {
                latch.wait();
                latch.wait();
            }
            Ok(())
        });
        d.begin(advance());
        signal.wait();
        let done = d
            .mutable()
            .resources
            .expect_mut::<Worker>()
            .thread
            .take()
            .unwrap();
        d.mutable()
            .resources
            .expect_mut::<StoryMailbox>()
            .profile_exit();
        d.idle();
        let result = Store::open(&dir.0, Arc::new(Chapter::from_ron(FOG).unwrap()));
        signal.wait();
        done.join().unwrap();
        assert!(matches!(result, Err(Error::Busy)));
        let fresh = Demo::open(&dir, false);
        fresh.point(expected, if expected == 1 { "S1" } else { "C1" }, 0);
    }
}

#[test]
fn l2_skip_read_cannot_pass_s5_even_on_eighth_edge() {
    // 仅给 Session 构造对照图，不交给资料宿主。第七或第八步抵达 S5。
    for distance in [7, 8] {
        let mut text = String::from(
            r#"(format:1,work:"fog",chapter:"river",version:"r1",start:"X1",vars:[],nodes:["#,
        );
        for i in 1..=distance {
            let next = if i == distance {
                "S5".to_owned()
            } else {
                format!("X{}", i + 1)
            };
            text.push_str(&format!(r#"("X{i}",Line(text:"x",next:"{next}")),"#));
        }
        text.push_str(r#"("S5",Line(text:"y",next:"E1")),("E1",End)])"#);
        let chapter = Arc::new(Chapter::from_ron(text.as_bytes()).unwrap());
        let mut seen = BTreeSet::from([s5()]);
        seen.extend((1..=distance).map(|i| ReadKey {
            line: format!("X{i}"),
            ..s5()
        }));
        let skip = |keys: &BTreeSet<ReadKey>| {
            let mut session = Session::start(chapter.clone()).unwrap().0;
            let ticket = session.view().ticket();
            let c = session
                .apply(
                    &ticket,
                    Action::SkipRead,
                    &Reading {
                        language: "zh",
                        variant: "",
                        seen: keys,
                    },
                )
                .unwrap();
            (session.view().point().node().to_owned(), c.stop)
        };
        let unmasked = skip(&seen);
        if distance == 7 {
            assert_eq!(unmasked, ("E1".into(), Stop::End))
        } else {
            assert_eq!(unmasked, ("S5".into(), Stop::Budget))
        }
        assert_eq!(
            skip(&transaction::skip_seen(&seen)),
            ("S5".into(), Stop::Unread)
        );
        assert!(seen.contains(&s5()));
    }
}

#[test]
fn l1_startup_buttons_do_not_create_until_confirmed() {
    fn frame(app: &mut App, ctx: &Context, events: Vec<Event>) -> egui::FullOutput {
        let raw = RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(880., 560.),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let c = ui.ctx();
            if c.current_pass_index() == 0 {
                app.frame(trellia::scene::EguiInput::collect(c, 0.100));
            }
            trellia::scene::run_ui_hooks(app.world_mut(), c);
        });
        out.textures_delta.clear();
        out
    }
    for (label, create) in [("取消", false), ("新建本地资料", true)] {
        let dir = Directory::new(if create { "accept" } else { "reject" });
        let mut app = test_app(
            dir.0.clone(),
            DialogueConfig {
                freeze: false,
                ..Default::default()
            },
        );
        let ctx = Context::default();
        ctx.add_plugin(trellia::scene::EguiInput::default());
        frame(&mut app, &ctx, vec![]);
        wait_worker(app.world_mut());
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let shapes = frame(&mut app, &ctx, vec![]).shapes;
        let pos = shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        for pressed in [true, false] {
            frame(
                &mut app,
                &ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
            assert_eq!(app.world().resources.expect::<Field>().ticks, 0);
        }
        if create {
            frame(&mut app, &ctx, vec![]);
            wait_worker(app.world_mut());
            frame(&mut app, &ctx, vec![]);
            assert_eq!(
                app.world()
                    .resources
                    .expect::<Host>()
                    .session
                    .view()
                    .point()
                    .node(),
                "S1"
            );
            frame(&mut app, &ctx, vec![]);
            assert!(app.world().resources.expect::<Field>().ticks > 0);
        } else {
            assert!(app.world().resources.expect::<AppExit>().requested);
            assert!(!app.world().resources.contains::<Host>());
        }
    }
}

#[test]
fn l7_missing_root_pass_revokes_pending_request() {
    let dir = Directory::new("pass");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.queue(confirm());
    d.0.app_mut().frame(FrameInput {
        window_size_px: (1280, 720),
        ..Default::default()
    });
    assert_eq!(d.view().phase, ProfilePhase::Idle);
    assert_eq!(d.host().session.view().point().node(), "S5");
    d.idle();
    assert!(d.world().resources.expect::<Probe>().rejected);
}

#[test]
fn l3_prompt_requires_matching_receipt_in_same_frame() {
    let dir = Directory::new("lamp");
    let mut d = Demo::open(&dir, true);
    d.c2();
    d.step(choose("signal"));
    d.begin(confirm());
    let token = d
        .mutable()
        .resources
        .expect_mut::<Probe>()
        .token
        .take()
        .unwrap();
    d.finish();
    d.point(7, "E1", 1);
    d.idle();
    let m = d.mutable().resources.expect_mut::<StoryMailbox>();
    assert!(matches!(m.take(Some(&token)), Some(Reply::Commit { .. })));
    assert!(!m.take_lamp());
}

#[test]
fn l1_regular_saves_reject_profile_even_at_entry() {
    let dir = Directory::new("ordinary");
    let extra = Directory::new("extra");
    let mut d = Demo::open(&dir, true);
    assert!(attach_local(d.0.app_mut(), &extra.0).is_err());
    let m = d.mutable().resources.expect_mut::<StoryMailbox>();
    assert!(m.submit(Op::Apply(Action::Advance)).is_err());
    m.save();
    assert!(!m.save_requested);
    assert_eq!(fs::read_dir(&extra.0).unwrap().count(), 0);
}
