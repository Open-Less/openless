use super::gesture::{Action, Contact};
use crate::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    ScrollDelta, ScrollWheelEvent, TouchPhase, point, px,
};

pub(super) enum Touch<W, I> {
    Begin(W, I, u32, (f32, f32)),
    Update(I, u32, (f32, f32)),
    End(I),
    Cancel,
}

pub(super) fn translate<W: Clone, I: PartialEq + Copy>(
    active: &mut Option<Contact<W, I>>,
    event: Touch<W, I>,
    modifiers: Modifiers,
) -> Option<(W, Vec<PlatformInput>)> {
    if let Touch::Begin(window, id, time, at) = event {
        active.get_or_insert_with(|| Contact::new(window, id, time, at));
        return None;
    }
    let contact = active.as_mut()?;
    let window = contact.window.clone();
    let actions = match event {
        Touch::Update(id, time, at) if contact.matches(id) => contact.motion(time, at),
        Touch::End(id) if contact.matches(id) => active.take()?.finish(false),
        Touch::Cancel => active.take()?.finish(true),
        _ => return None,
    };
    let button = MouseButton::Left;
    let events = actions
        .into_iter()
        .map(|(action, (x, y))| {
            let position = point(px(x), px(y));
            match action {
                Action::Down => PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    modifiers,
                    button,
                    click_count: 1,
                    first_mouse: false,
                }),
                Action::Move => PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    modifiers,
                    pressed_button: Some(button),
                }),
                Action::Up => PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    modifiers,
                    button,
                    click_count: 1,
                }),
                Action::Scroll(dx, dy) => PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position,
                    modifiers,
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    touch_phase: TouchPhase::Moved,
                }),
            }
        })
        .collect();
    Some((window, events))
}
