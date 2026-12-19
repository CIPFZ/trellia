//! 按住取消的顺序与固定步快照（UC-40～42、UC-87）。
#![forbid(unsafe_code)]

use trellia_core::{
    App, FrameInput, GameInputEvent as Edge, Input, InputEvent as E, Key::Enter, MouseButton::Left,
    Stage, Time, Vec2,
};

#[test]
fn cancellation_preserves_real_edges_hover_and_new_pairs() {
    let mut app = App::new();
    let pos = Some(Vec2::new(30., 40.));
    let button = |pressed| E::PointerButton {
        button: Left,
        pressed,
        pos_px: pos,
    };
    app.frame(FrameInput {
        events: vec![
            E::KeyPressed(Enter),
            E::KeyReleased(Enter),
            button(true),
            E::CancelHeld,
            button(false),
            button(true),
            E::KeyPressed(Enter),
        ],
        mouse_pos_px: Some((45., 64.)),
        ..Default::default()
    });
    let i = app.world().resources.expect::<Input>();
    assert_eq!(i.mouse_pos_px, Some(Vec2::new(45., 64.)));
    assert!(i.key_just_released(Enter) && i.key_just_pressed(Enter) && i.key_down(Enter));
    assert!(i.mouse_just_pressed(Left) && i.mouse_down(Left) && !i.mouse_just_released(Left));
    let press = Edge::PointerButton {
        button: Left,
        pressed: true,
        pos,
    };
    assert_eq!(
        i.events(),
        [
            Edge::KeyPressed(Enter),
            Edge::KeyReleased(Enter),
            press,
            Edge::CancelHeld,
            press,
            Edge::KeyPressed(Enter)
        ]
    );
}

#[test]
fn fixed_steps_share_one_cancel_without_forcing_a_pause() {
    let mut app = App::new();
    app.insert_resource(0_u32)
        .add_system(Stage::FixedUpdate, |world| {
            let input = world.resources.expect::<Input>();
            assert_eq!(input.events(), [Edge::KeyPressed(Enter), Edge::CancelHeld]);
            assert!(input.focused() && input.key_just_pressed(Enter));
            assert!(!input.key_down(Enter) && !input.key_just_released(Enter));
            *world.resources.expect_mut::<u32>() += 1;
        });
    app.frame(FrameInput {
        real_dt: 2. * Time::FIXED_DT,
        events: vec![E::KeyPressed(Enter), E::CancelHeld, E::KeyReleased(Enter)],
        ..Default::default()
    });
    assert_eq!(*app.world().resources.expect::<u32>(), 2);
    app.frame(FrameInput::default());
    let input = app.world().resources.expect::<Input>();
    assert!(input.events().is_empty() && !input.key_just_pressed(Enter));
}

#[test]
fn cancel_while_unfocused_preserves_focus_and_close_request() {
    let mut app = App::new();
    let out = app.frame(FrameInput {
        events: vec![
            E::Focused(false),
            E::CloseRequested,
            E::CancelHeld,
            E::KeyPressed(Enter),
        ],
        ..Default::default()
    });
    assert!(out.exit_requested);
    let input = app.world().resources.expect::<Input>();
    assert!(!input.focused() && !input.key_down(Enter));
    assert_eq!(input.events(), [Edge::Focused(false), Edge::CancelHeld]);
}
