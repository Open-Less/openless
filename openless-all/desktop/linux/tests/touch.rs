// Exercise the shipped backend without pulling in GPUI's upstream test suite.
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta,
    ScrollWheelEvent, TouchPhase, WindowKind, point, px,
};
#[path = "../../vendor/gpui/src/platform/linux/gesture.rs"]
mod gesture;
#[path = "../../vendor/gpui/src/platform/linux/overlay.rs"]
mod overlay;
#[path = "../../vendor/gpui/src/platform/linux/touch.rs"]
mod touch;

#[test]
fn preview_keeps_input_and_normal_windows_stay_managed() {
    use overlay::Overlay;
    assert_eq!(
        Overlay::for_window(WindowKind::Floating, false),
        Some(Overlay::Preview)
    );
    assert_eq!(
        Overlay::for_window(WindowKind::PopUp, false),
        Some(Overlay::Notification)
    );
    assert_eq!(Overlay::for_window(WindowKind::Floating, true), None);
    assert_eq!(Overlay::for_window(WindowKind::Normal, false), None);
}

#[test]
fn primary_tap_targets_original_surface_once() {
    use touch::Touch::*;
    let mut active = None;
    let mut send = |event| touch::translate(&mut active, event, Modifiers::default());
    assert!(send(Begin(10, 1, 0, (2., 3.))).is_none());
    assert!(send(Begin(20, 2, 1, (0., 0.))).is_none());
    assert!(send(End(2)).is_none());
    let (surface, events) = send(End(1)).unwrap();
    assert_eq!(surface, 10);
    assert!(
        matches!(&events[..], [PlatformInput::MouseDown(d), PlatformInput::MouseUp(u)]
        if d.position == point(px(2.), px(3.)) && d.position == u.position && d.button == MouseButton::Left)
    );
    assert!(send(End(1)).is_none());
}

#[test]
fn scroll_and_cancel_do_not_click() {
    use touch::Touch::*;
    let mut active = None;
    let mut send = |event| touch::translate(&mut active, event, Modifiers::default());
    send(Begin(1, 1, 0, (2., 3.)));
    let (_, events) = send(Update(1, 10, (2., 13.))).unwrap();
    assert!(
        matches!(&events[..], [PlatformInput::ScrollWheel(e)] if matches!(e.delta, ScrollDelta::Pixels(p) if p.y == px(10.)))
    );
    assert!(send(Cancel).unwrap().1.is_empty());
    assert!(send(End(1)).is_none());
}
