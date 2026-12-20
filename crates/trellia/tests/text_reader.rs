//! UC-25、UC-40、UC-41、UC-83。只用门面与无窗口 egui，正文独立于章节。
#![forbid(unsafe_code)]

use trellia::egui::{self, Color32, Context, Event, FontFamily, Key, Modifiers, Vec2, vec2};
use trellia::ui::{ParagraphStyle, TextAction, TextReader, TextResponse, TextSpeed, text};

fn style(size: f32) -> ParagraphStyle {
    ParagraphStyle {
        family: FontFamily::Proportional,
        size,
        spacing: 1.4,
        color: Color32::WHITE,
    }
}

fn tap(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
            physical_key: None,
        })
        .into()
}

struct TestPanel {
    ctx: Context,
    reader: TextReader,
    size: Vec2,
    font: f32,
    speed: TextSpeed,
}

impl TestPanel {
    fn new(text: &str) -> Self {
        Self {
            ctx: Context::default(),
            reader: TextReader::new(text),
            size: vec2(180., 30.),
            font: 16.,
            speed: TextSpeed::PerSecond(4),
        }
    }

    fn frame(&mut self, time: f64, action: Option<TextAction>, events: Vec<Event>) -> TextResponse {
        let mut output = None;
        let mut finished = 0;
        self.ctx
            .run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let result =
                        self.reader
                            .show(ui, self.size, &style(self.font), self.speed, action);
                    finished += usize::from(result.finished);
                    output = Some(result);
                    ui.ctx().request_discard("exercise repeated layout");
                },
            )
            .textures_delta
            .clear();
        assert!(finished <= 1);
        let mut output = output.unwrap();
        output.finished = finished == 1;
        output
    }
}

#[test]
fn advance_precedes_clock_and_confirms_last_page_only_once() {
    let mut p = TestPanel::new("ab\ncd");
    let first = p.frame(0., None, vec![]);
    assert_eq!((first.page, first.pages, first.shown_end), (1, 2, 0));
    let full = p.frame(0.5, Some(TextAction::Advance), vec![]);
    assert_eq!((full.page, full.complete, full.finished), (1, true, false));
    let next = p.frame(0.6, Some(TextAction::Advance), vec![]);
    assert_eq!((next.page, next.shown_end, next.complete), (2, 3, false));
    assert!(p.frame(1.1, None, vec![]).complete);
    assert!(p.frame(1.2, Some(TextAction::Advance), vec![]).finished);
    assert!(!p.frame(1.3, None, vec![]).finished);
    assert_eq!(p.frame(1.4, Some(TextAction::Previous), vec![]).page, 1);
    assert_eq!(p.frame(1.5, Some(TextAction::Restart), vec![]).shown_end, 0);
}

#[test]
fn whole_clusters_speed_changes_and_reflow_keep_source_anchor() {
    let body = "e\u{301}👩‍🌾🇨🇳好\n\n“再见！” 3.14%";
    let mut p = TestPanel::new(body);
    let _ = p.frame(0., None, vec![]);
    assert_eq!(p.frame(0.25, None, vec![]).shown_end, 3);
    p.speed = TextSpeed::PerSecond(2);
    let _ = p.frame(0.3, None, vec![]);
    assert_eq!(p.frame(0.7, None, vec![]).shown_end, 3);
    assert_eq!(p.frame(0.8, None, vec![]).shown_end, "e\u{301}👩‍🌾".len());
    p.font = 26.;
    p.size = vec2(1., 1.);
    let narrow = p.frame(0.8, None, vec![]);
    assert_eq!((narrow.page, narrow.shown_end), (2, "e\u{301}👩‍🌾".len()));
    p.speed = TextSpeed::Instant;
    let mut end = narrow.shown_end;
    for page in 3..=narrow.pages {
        let r = p.frame(1., Some(TextAction::Advance), vec![]);
        assert!(r.complete && !r.finished);
        assert_eq!(r.page, page);
        assert!(r.shown_end >= end);
        assert!(text::grapheme_ends(body).contains(&r.shown_end));
        end = r.shown_end;
    }
    assert_eq!(end, body.len());
}

#[test]
fn reflow_distinguishes_completed_edge_from_unstarted_next_page() {
    let mut p = TestPanel::new("一二三四五六七八");
    p.size = vec2(1., 1.);
    let _ = p.frame(0., None, vec![]);
    let _ = p.frame(0., Some(TextAction::Advance), vec![]);
    let _ = p.frame(0., Some(TextAction::Advance), vec![]);
    p.size = vec2(2., 1.);
    let r = p.frame(0., None, vec![]);
    assert_eq!((r.page, r.shown_end, r.complete), (2, 3, false));
    p.size = vec2(500., 100.);
    let wide = p.frame(0., None, vec![]);
    assert_eq!((wide.page, wide.shown_end), (1, 3));
    p.size = vec2(1., 1.);
    assert_eq!(p.frame(0., None, vec![]).page, 2);
}

#[test]
fn keyboard_mouse_and_repeat_share_one_action_per_frame() {
    let mut p = TestPanel::new("ab\ncd\nef");
    let first = p.frame(0., None, vec![]);
    first.response.request_focus();
    let enter = tap(Key::Enter);
    let r = p.frame(0.01, None, vec![enter[0].clone()]);
    assert_eq!((r.page, r.complete), (1, true));
    // egui 从按下状态自行推导 repeat，模拟持续按住再释放。
    assert_eq!(p.frame(0.02, None, enter).page, 1);
    let pos = r.response.rect.center();
    let click = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let _ = p.frame(0.03, None, vec![Event::PointerMoved(pos), click(true)]);
    let r = p.frame(0.04, Some(TextAction::Advance), vec![click(false)]);
    assert_eq!((r.page, r.complete), (2, false));
    let _ = p.frame(0.05, None, vec![click(true)]);
    let r = p.frame(0.06, None, vec![click(false)]);
    assert_eq!((r.page, r.complete), (2, true));
}

#[test]
fn narrow_pages_do_not_shape_the_rest_of_a_long_paragraph_on_every_line() {
    struct Meter(usize);
    impl text::Measure for Meter {
        fn line(&mut self, s: &str) -> text::Metrics {
            self.0 = self.0.max(s.len());
            text::Metrics {
                width: s.chars().count() as f32,
                pitch: 1.,
            }
        }
        fn safe_ends(&mut self, _: &str, ends: &[usize]) -> Vec<text::SafeEnd> {
            ends.iter()
                .enumerate()
                .map(|(i, &byte)| text::SafeEnd {
                    byte,
                    glyphs: i + 1,
                    graphemes: (i + 1) as u32,
                })
                .collect()
        }
    }
    let mut meter = Meter(0);
    for s in ["读".repeat(1024), "X".repeat(1024)] {
        let layout = text::layout(&s, 4., 2., &mut meter);
        assert_eq!(layout.pages.len(), 128);
        assert!(
            meter.0 <= 32,
            "shaped a {} byte prefix for a four-cell line",
            meter.0
        );
    }
    let s = "甲\r\n\r\nHello 3.14%\n";
    let layout = text::layout(s, 6., 1., &mut meter);
    let rows: Vec<_> = layout.lines.iter().map(|l| &s[l.range.clone()]).collect();
    assert_eq!(rows, ["甲", "", "Hello", "3.14%", ""]);
}

#[test]
fn time_spent_on_completed_or_interrupted_pages_is_not_an_animation_budget() {
    let mut p = TestPanel::new("甲\n乙\n丙");
    let _ = p.frame(0., None, vec![]);
    assert!(p.frame(1., None, vec![]).complete);
    p.size.y = 200.;
    let joined = p.frame(100., None, vec![]);
    assert_eq!(
        (joined.page, joined.shown_end, joined.complete),
        (1, 3, false)
    );
    let interrupted = p.frame(
        101.,
        Some(TextAction::Advance),
        vec![Event::WindowFocused(false)],
    );
    assert_eq!(interrupted.shown_end, 3);
    let again = p.frame(200., None, vec![Event::WindowFocused(true)]);
    assert_eq!(again.shown_end, 3);
    assert_eq!(p.frame(200.25, None, vec![]).shown_end, 7);
}

#[test]
fn instant_reflow_round_trip_and_empty_pages() {
    let mut p = TestPanel::new("甲\n\n乙\n");
    p.speed = TextSpeed::Instant;
    let first = p.frame(0., None, vec![]);
    assert_eq!((first.page, first.pages, first.shown_end), (1, 4, 3));
    p.size.y = 200.;
    let large = p.frame(1., None, vec![]);
    assert_eq!((large.page, large.pages, large.shown_end), (1, 1, 8));
    p.size.y = 30.;
    assert_eq!(p.frame(2., None, vec![]).page, 1);
    let empty = p.frame(3., Some(TextAction::Advance), vec![]);
    assert_eq!((empty.page, empty.shown_end, empty.complete), (2, 4, true));
    assert_eq!(p.frame(4., Some(TextAction::Advance), vec![]).page, 3);
    let last = p.frame(5., Some(TextAction::Advance), vec![]);
    assert_eq!((last.page, last.shown_end, last.complete), (4, 9, true));
    let mut p = TestPanel::new("");
    let blank = p.frame(0., None, vec![]);
    assert_eq!((blank.page, blank.pages, blank.complete), (1, 1, true));
}
