//! 有序取消与直达帧回放（UC-40～42、UC-74、UC-87）。
#![forbid(unsafe_code)]

use trellia_core::{
    App, FrameInput, GameInputEvent as Edge, Input, InputEvent as E, Key::Enter, MouseButton::Left,
    Time, Vec2,
};
use trellia_headless::HeadlessRunner;

fn button(pressed: bool) -> E {
    E::PointerButton {
        button: Left,
        pressed,
        pos_px: Some(Vec2::new(30., 40.)),
    }
}

fn frame(events: Vec<E>) -> FrameInput {
    FrameInput {
        real_dt: Time::FIXED_DT,
        window_size_px: (800, 600),
        mouse_pos_px: (!events.contains(&E::PointerGone)).then_some((50., 60.)),
        events,
    }
}

#[test]
fn held_cancel_replays_from_recorded_frames_alone() {
    let mut live = App::new();
    let mut replay = HeadlessRunner::new(App::new());
    let frames = [
        frame(vec![E::KeyPressed(Enter), button(true)]),
        frame(vec![E::CancelHeld, E::PointerGone]),
        frame(vec![
            E::KeyReleased(Enter),
            button(false),
            E::KeyPressed(Enter),
            E::KeyReleased(Enter),
        ]),
        frame(vec![E::KeyPressed(Enter), button(true)]),
        frame(vec![E::Focused(false), E::Focused(true), E::PointerGone]),
        frame(vec![E::CancelHeld, E::CloseRequested]),
    ];
    for (n, input) in frames.into_iter().enumerate() {
        let close = input.events.contains(&E::CloseRequested);
        let live_exit = live.frame(input.clone()).exit_requested;
        assert_eq!(replay.frame_with(input).exit_requested, live_exit);
        assert_eq!(live_exit, close);
        let a = live.world().resources.expect::<Input>();
        let b = replay.app().world().resources.expect::<Input>();
        assert_eq!(a.events(), b.events());
        assert_eq!(a.focused(), b.focused());
        assert_eq!(a.mouse_pos_px, b.mouse_pos_px);
        assert_eq!(a.mouse_pos, b.mouse_pos);
        assert_eq!(a.window_size_px, b.window_size_px);
        assert_eq!(a.mouse_down(Left), b.mouse_down(Left));
        assert_eq!(a.mouse_just_pressed(Left), b.mouse_just_pressed(Left));
        assert_eq!(a.mouse_just_released(Left), b.mouse_just_released(Left));
        assert_eq!(a.key_down(Enter), b.key_down(Enter));
        assert_eq!(a.key_just_pressed(Enter), b.key_just_pressed(Enter));
        assert_eq!(a.key_just_released(Enter), b.key_just_released(Enter));
        match n {
            1 => {
                assert!(a.focused() && !a.mouse_down(Left) && !a.key_down(Enter));
                assert!(!a.mouse_just_released(Left) && !a.key_just_released(Enter));
                assert_eq!(a.events(), [Edge::CancelHeld, Edge::PointerGone]);
            }
            2 => assert_eq!(
                a.events(),
                [Edge::KeyPressed(Enter), Edge::KeyReleased(Enter)]
            ),
            4 => {
                assert!(a.mouse_just_released(Left) && a.key_just_released(Enter));
                assert_eq!(
                    a.events(),
                    [Edge::Focused(false), Edge::Focused(true), Edge::PointerGone]
                );
            }
            5 => assert_eq!(a.events(), [Edge::CancelHeld]),
            _ => {}
        }
    }
}
