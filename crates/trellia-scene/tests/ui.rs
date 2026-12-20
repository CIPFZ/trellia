//! 在同一个无窗口 egui 上下文中检查局部皮肤、导航与模态输入。

use trellia_scene::{
    EguiInput,
    egui::{self, Context, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2},
    ui::{ConfirmDialog, Theme, primary, secondary, slider, toggle},
};

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        pressed,
        modifiers,
        repeat: false,
        physical_key: None,
    }
}

fn tap(k: Key) -> Vec<Event> {
    vec![
        key(k, true, Modifiers::NONE),
        key(k, false, Modifiers::NONE),
    ]
}

fn click(pos: Pos2) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        })
        .into()
}

#[test]
fn themes_scale_locally_without_compounding_or_changing_dpi() {
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let before = ui.style().clone();
        let dpi = ctx.pixels_per_point();
        let mut colors = vec![];
        for t in [Theme::dark(), Theme::light()] {
            ui.scope(|ui| {
                t.apply(ui);
                colors.push(ui.visuals().panel_fill);
                let gap = ui.spacing().item_spacing;
                let font = ui.text_style_height(&egui::TextStyle::Body);
                let button = secondary(ui, "Cancel").rect;
                let big = t.scaled(1.5);
                big.apply(ui);
                big.apply(ui);
                assert_eq!(ui.spacing().item_spacing, gap * 1.5);
                assert!(ui.text_style_height(&egui::TextStyle::Body) > font * 1.3);
                assert!(secondary(ui, "Cancel").rect.height() >= button.height() * 1.4);
                for scale in [f32::INFINITY, f32::NAN, -1.0, 1e10] {
                    Theme::dark().scaled(scale).apply(ui);
                    assert!((24.0..=100.0).contains(&ui.spacing().interact_size.y));
                }
            });
        }
        assert_ne!(colors[0], colors[1]);
        assert_eq!(ui.style(), &before);
        assert_eq!(ctx.pixels_per_point(), dpi);
    })
    .textures_delta
    .clear();
}

struct Panel {
    ctx: Context,
    dialog: ConfirmDialog,
    value: f32,
    checked: bool,
    results: Vec<bool>,
    ids: Vec<Id>,
    rects: Vec<Rect>,
    size: egui::Vec2,
    scale: f32,
}

impl Panel {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.add_plugin(EguiInput::default());
        let mut panel = Self {
            ctx,
            dialog: ConfirmDialog::new("dialog"),
            value: 0.5,
            checked: false,
            results: vec![],
            ids: vec![],
            rects: vec![],
            size: vec2(640., 480.),
            scale: 1.0,
        };
        panel.frame(vec![]);
        panel
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Id> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..RawInput::default()
        };
        let theme = Theme::light().scaled(self.scale);
        self.ctx
            .run_ui(raw, |ui| {
                theme.apply(ui);
                let toggle = toggle(ui, &mut self.checked, "Enabled");
                let disabled = ui.add_enabled_ui(false, |ui| primary(ui, "Disabled")).inner;
                assert!(!disabled.clicked());
                let slider = slider(ui, &mut self.value, 0.0..=1.0);
                let open = primary(ui, "Reset");
                if open.clicked() {
                    self.dialog.open(&open);
                }
                self.ids = vec![toggle.id, slider.id, open.id];
                self.rects = vec![toggle.rect, slider.rect, open.rect];
                if let Some(result) = self.dialog.show(
                    &self.ctx,
                    &theme,
                    "Reset?",
                    "Reset everything to defaults?",
                    "No",
                    "Yes",
                ) {
                    self.results.push(result);
                    self.ctx.request_discard("test re-layout");
                }
            })
            .textures_delta
            .clear();
        self.ctx.memory(|m| m.focused())
    }

    fn open(&mut self) -> Id {
        let id = self.frame(click(self.rects[2].center())).unwrap();
        assert!(self.dialog.is_open());
        assert!(!self.ids.contains(&id));
        assert_eq!(self.frame(vec![]), Some(id));
        id
    }
}

#[test]
fn preferences_tab_skips_disabled_and_held_space_toggles_once() {
    let mut p = Panel::new();
    assert_eq!(p.frame(tap(Key::Tab)), Some(p.ids[0]));
    p.frame(vec![key(Key::Space, true, Modifiers::NONE)]);
    assert!(p.checked);
    p.frame(vec![key(Key::Space, true, Modifiers::NONE)]);
    assert!(p.checked);
    p.frame(vec![key(Key::Space, false, Modifiers::NONE)]);
    assert_eq!(p.frame(tap(Key::Tab)), Some(p.ids[1]));
    p.frame(tap(Key::ArrowRight));
    assert!(p.value > 0.5);
    assert_eq!(p.frame(tap(Key::Tab)), Some(p.ids[2]));
    p.frame(vec![
        key(Key::Tab, true, Modifiers::SHIFT),
        key(Key::Tab, false, Modifiers::SHIFT),
    ]);
    assert_eq!(p.frame(vec![]), Some(p.ids[1]));
}

#[test]
fn toolbar_keyboard_open_cancel_restore_and_no_reopen_on_repeat() {
    let mut p = Panel::new();
    p.ctx.memory_mut(|m| m.request_focus(p.ids[2]));
    let enter = key(Key::Enter, true, Modifiers::NONE);
    p.frame(vec![enter.clone()]);
    assert!(p.dialog.is_open());
    p.frame(vec![enter.clone()]);
    assert!(p.results.is_empty());
    p.frame(vec![key(Key::Enter, false, Modifiers::NONE)]);
    p.frame(vec![enter.clone()]);
    assert_eq!(p.results, [false]);
    assert_eq!(p.frame(vec![enter]), Some(p.ids[2]));
    assert!(!p.dialog.is_open());
}

#[test]
fn modal_cycles_both_ways_and_returns_one_confirmation_despite_relayout() {
    let mut p = Panel::new();
    let cancel = p.open();
    let confirm = p.frame(tap(Key::Tab)).unwrap();
    assert_ne!(cancel, confirm);
    assert!(!p.ids.contains(&confirm));
    assert_eq!(p.frame(tap(Key::Tab)), Some(cancel));
    assert_eq!(
        p.frame(vec![key(Key::Tab, true, Modifiers::SHIFT)]),
        Some(confirm)
    );
    p.frame(tap(Key::Space));
    assert_eq!(p.results, [true]);
    assert_eq!(p.frame(vec![]), Some(p.ids[2]));
}

#[test]
fn backdrop_owns_pointer_and_escape_beats_confirmation() {
    let mut p = Panel::new();
    p.open();
    p.frame(click(p.rects[0].center()));
    assert!(!p.checked);
    assert_eq!(p.results, [false]);
    p.frame(vec![]);
    p.open();
    p.frame(tap(Key::Tab));
    p.frame([tap(Key::Enter), tap(Key::Escape)].concat());
    assert_eq!(p.results, [false, false]);
}

#[test]
fn narrow_scaled_controls_and_modal_remain_usable() {
    let mut p = Panel::new();
    p.size = vec2(240., 320.);
    p.scale = 1.5;
    p.frame(vec![]);
    assert!(p.rects.iter().all(|r| r.right() <= p.size.x));
    p.open();
    let layer = p.ctx.memory(|m| m.top_modal_layer().unwrap());
    let r = p.ctx.memory(|m| m.area_rect(layer.id).unwrap());
    assert!(r.width() <= p.size.x && r.height() <= p.size.y, "{r:?}");
    p.frame(tap(Key::Escape));
    assert_eq!(p.results, [false]);
}

#[test]
fn pointer_can_confirm_once_and_held_keyboard_cannot() {
    let mut p = Panel::new();
    p.open();
    let confirm = p.frame(tap(Key::Tab)).unwrap();
    let yes = p.ctx.read_response(confirm).unwrap();
    p.frame(click(yes.rect.center()));
    assert_eq!(p.results, [true]);
    p.frame(vec![]);
    p.open();
    p.frame(tap(Key::Tab));
    p.frame(vec![
        Event::WindowFocused(false),
        Event::WindowFocused(true),
        key(Key::Enter, true, Modifiers::NONE),
    ]);
    assert_eq!(p.results, [true]);
    assert!(p.dialog.is_open());
}

#[test]
fn coalesced_tab_and_enter_do_not_submit() {
    let mut p = Panel::new();
    p.open();
    p.frame(tap(Key::Tab));
    p.frame([tap(Key::Tab), tap(Key::Enter)].concat());
    assert!(p.results.is_empty());
    assert!(p.dialog.is_open());
}

#[test]
fn narrow_modal_reflows_both_actions() {
    let mut p = Panel::new();
    p.size = vec2(240., 340.);
    p.scale = 1.75;
    p.frame(vec![]);
    let no = p.open();

    let yes = p.frame(tap(Key::Tab)).unwrap();
    for _ in 0..30 {
        p.frame(vec![]);
    }
    let yes = p.ctx.read_response(yes).unwrap();
    let no = p.ctx.read_response(no).unwrap().rect;
    assert!(!no.intersects(yes.rect));
    assert!(yes.rect.right() <= p.size.x);
    assert!(
        yes.interact_rect.height() >= yes.rect.height() * 0.9,
        "no={no:?} yes={:?} interact={:?}",
        yes.rect,
        yes.interact_rect
    );
    p.frame(click(yes.rect.center()));
    assert_eq!(p.results, [true]);
}
