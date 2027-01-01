//! Confirmation at the point of action for a single irreversible local change.
//! Bulk operations still belong in a modal dialog. The default choice is Cancel.
use super::{OverlayScroll, Palette, PopupPlacement, radius, space, type_size};
use crate::{
    motion::{Effect, MenuOrigin, Surface},
    widgets::{Accessible, col, dp, paragraph, row},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Choice {
    #[default]
    Cancel,
    Action,
}

#[derive(Default)]
struct Decision {
    selected: Option<Choice>,
    keyboard: bool,
}

impl Decision {
    fn key(&mut self, key: &str, held: bool) -> Option<Choice> {
        let selected = self.selected.as_mut()?;
        if held {
            return None;
        }
        if matches!(key, "tab" | "left" | "right") {
            self.keyboard = true;
        }
        match key {
            "escape" => return Some(Choice::Cancel),
            "enter" | "space" | " " => return Some(*selected),
            "left" => *selected = Choice::Cancel,
            "right" => *selected = Choice::Action,
            "tab" => {
                *selected = match selected {
                    Choice::Cancel => Choice::Action,
                    Choice::Action => Choice::Cancel,
                }
            }
            _ => {}
        }
        None
    }

    fn finish(&mut self, choice: Choice) -> bool {
        self.selected.take().is_some() && choice == Choice::Action
    }
}

fn focus_ring(p: Palette) -> BoxShadow {
    BoxShadow {
        color: p.blue,
        offset: Point::default(),
        blur_radius: px(0.),
        spread_radius: px(2.),
    }
}

struct State {
    decision: Decision,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    surface: Surface,
}

impl State {
    fn close(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let apply = self.decision.finish(choice);
        if let Some(previous) = self.previous.take()
            && self.focus.is_focused(w)
        {
            w.focus(&previous);
        }
        cx.notify();
        apply
    }
}

actions!(openless, [SwitchConfirmationChoice]);
const KEY_CONTEXT: &str = "OpenLessPopconfirm";

struct Presented(WeakEntity<State>);
impl Global for Presented {}

/// Let the focused bubble process Escape, Tab and Enter before workspace
/// shortcuts. No invisible scrim or window-sized mouse target is needed.
pub(crate) fn popconfirm_focused(w: &Window, cx: &App) -> bool {
    cx.try_global::<Presented>()
        .and_then(|p| p.0.upgrade())
        .is_some_and(|state| {
            let s = state.read(cx);
            s.decision.selected.is_some() && s.focus.is_focused(w)
        })
}

type Confirm = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Popconfirm {
    id: ElementId,
    p: Palette,
    trigger: Stateful<Div>,
    question: SharedString,
    description: Option<SharedString>,
    verb: SharedString,
    cancel: SharedString,
    confirm: Confirm,
}

impl Popconfirm {
    /// Supply a named trigger with no click handler and a localized action
    /// verb, e.g. “Delete”. A Workspace::click callback can be passed directly.
    pub fn new(
        id: impl Into<ElementId>,
        p: Palette,
        trigger: Stateful<Div>,
        question: impl Into<SharedString>,
        verb: impl Into<SharedString>,
        cancel: impl Into<SharedString>,
        confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            p,
            trigger,
            question: question.into(),
            description: None,
            verb: verb.into(),
            cancel: cancel.into(),
            confirm: Rc::new(confirm),
        }
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    fn placement(&self, trigger: Bounds<Pixels>, w: &Window) -> PopupPlacement {
        let rem = w.rem_size();
        let button_width: f32 = [&self.cancel, &self.verb]
            .into_iter()
            .map(|label| {
                self.p
                    .text_width(w, label.clone(), type_size::CONTROL, FontWeight::MEDIUM)
                    + 24.
            })
            .sum();
        let width = dp((button_width + 40.).clamp(256., 360.)).to_pixels(rem);
        let viewport = w.viewport_size();
        let text_width = width.min(viewport.width - dp(16.).to_pixels(rem))
            - dp(2. * space::CONTROL).to_pixels(rem)
            - px(2.);
        let mut style = w.text_style();
        style.font_family = self.p.fonts.ui.into();
        let mut measure = |text: &SharedString, size: f32, height: f32, weight: FontWeight| {
            style.font_weight = weight;
            let line_height = dp(height).to_pixels(rem);
            w.text_system()
                .shape_text_with_wrap(
                    text.clone(),
                    dp(size).to_pixels(rem),
                    &[style.to_run(text.len())],
                    Some(text_width.max(px(1.))),
                    None,
                    TextWrap::Pretty,
                )
                .map(|lines| {
                    lines
                        .iter()
                        .fold(px(0.), |h, line| h + line.size(line_height).height)
                })
                .unwrap_or(line_height * 2.)
        };
        let mut message_h = measure(
            &self.question,
            type_size::CONTROL,
            20.,
            FontWeight::SEMIBOLD,
        );
        if let Some(description) = &self.description {
            message_h += dp(space::INSET).to_pixels(rem)
                + measure(description, type_size::SMALL, 18., FontWeight::NORMAL);
        }
        let button_h = if dp(button_width + space::ITEM).to_pixels(rem) > text_width {
            72.
        } else {
            32.
        };
        let chrome = dp(space::CONTROL * 3. + button_h).to_pixels(rem) + px(2.);
        PopupPlacement::fit(
            trigger,
            viewport,
            size(width, message_h + chrome),
            width,
            Corner::TopRight,
            rem,
        )
    }
}

impl RenderOnce for Popconfirm {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let key =
            |name: &'static str| ElementId::NamedChild(Box::new(self.id.clone()), name.into());
        let state = w.use_keyed_state(key("decision"), cx, |_, cx| State {
            decision: Decision::default(),
            anchor: Rc::default(),
            focus: cx.focus_handle(),
            previous: None,
            surface: Surface::default(),
        });
        let anchor = state.read(cx).anchor.clone();
        let surface = state.read(cx).surface.clone();
        let selected = state.read(cx).decision.selected;
        let focus_visible = state.read(cx).decision.keyboard;
        let p = self.p;
        let bubble = if let Some(choice) = selected {
            let placement = self.placement(anchor.get(), w);
            let focus = state.read(cx).focus.clone();
            let cancel = state.clone();
            let apply = state.clone();
            let click = self.confirm.clone();
            let keyboard = state.clone();
            let tab = state.clone();
            let keyboard_click = self.confirm.clone();
            let outside = state.clone();
            let trigger = anchor.clone();
            let actions = row()
                .justify_end()
                .w_full()
                .flex_wrap()
                .flex_shrink_0()
                .gap(dp(space::ITEM))
                .child(
                    p.button(key("cancel"), self.cancel)
                        .h(dp(32.))
                        .rounded(radius::inner(radius::CARD_SM, space::CONTROL))
                        .when(focus_visible && choice == Choice::Cancel, |d| {
                            d.border_color(p.blue).shadow(vec![focus_ring(p)])
                        })
                        .on_press(move |_, w, cx| {
                            cx.stop_propagation();
                            cancel.update(cx, |s, cx| s.close(Choice::Cancel, w, cx));
                        }),
                )
                .child(
                    p.solid(key("action"), p.red)
                        .named(self.verb.clone())
                        .h(dp(32.))
                        .px(dp(space::CONTROL))
                        .rounded(radius::inner(radius::CARD_SM, space::CONTROL))
                        .text_color(p.bg)
                        .when(focus_visible && choice == Choice::Action, |d| {
                            d.shadow(vec![focus_ring(p)])
                        })
                        .child(self.verb)
                        .on_press(move |event, w, cx| {
                            cx.stop_propagation();
                            if apply.update(cx, |s, cx| s.close(Choice::Action, w, cx)) {
                                click(event, w, cx);
                            }
                        }),
                );
            let content = col().child(
                col()
                    .flex_shrink_0()
                    .w_full()
                    .p(dp(space::CONTROL))
                    .gap(dp(space::CONTROL))
                    .child(
                        col()
                            .w_full()
                            .flex_none()
                            .gap(dp(space::INSET))
                            .child(
                                paragraph(self.question, type_size::CONTROL, p.ink)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(dp(20.)),
                            )
                            .when_some(self.description, |d, text| {
                                d.child(
                                    paragraph(text, type_size::SMALL, p.secondary)
                                        .line_height(dp(18.)),
                                )
                            }),
                    )
                    .child(actions),
            );
            let panel = p
                .popup()
                .id(key("popup"))
                .occlude()
                .track_focus(&focus)
                .key_context(KEY_CONTEXT)
                .on_action(move |_: &SwitchConfirmationChoice, _, cx| {
                    cx.stop_propagation();
                    tab.update(cx, |s, cx| {
                        s.decision.key("tab", false);
                        cx.notify();
                    });
                })
                .w(placement.size.width)
                .h(placement.size.height)
                .rounded(radius::card_sm())
                .overflow_hidden()
                .on_key_down(move |event: &KeyDownEvent, w, cx| {
                    cx.stop_propagation();
                    let apply = keyboard.update(cx, |s, cx| {
                        let Some(choice) = s.decision.key(&event.keystroke.key, event.is_held)
                        else {
                            cx.notify();
                            return false;
                        };
                        s.close(choice, w, cx)
                    });
                    if apply {
                        let click = ClickEvent::Keyboard(KeyboardClickEvent {
                            button: KeyboardButton::Enter,
                            bounds: trigger.get(),
                        });
                        keyboard_click(&click, w, cx);
                    }
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(move |event, w, cx| {
                    if !outside.read(cx).anchor.get().contains(&event.position) {
                        outside.update(cx, |s, cx| s.close(Choice::Cancel, w, cx));
                    }
                })
                .child(
                    OverlayScroll::new(key("contents"), p, content).surface(p.popup_background()),
                );
            Some(
                deferred(
                    anchored()
                        .anchor(placement.corner)
                        .position(placement.position)
                        .snap_to_window_with_margin(placement.margin)
                        .child(surface.show(
                            (),
                            Effect::Menu(MenuOrigin::from_corner(placement.corner)),
                            panel,
                            w,
                        )),
                )
                .with_priority(4),
            )
        } else {
            surface.hide(w).map(|el| deferred(el).with_priority(4))
        };
        let trigger = self
            .trigger
            .relative()
            .child(
                canvas(
                    move |bounds, w, _| {
                        let current = w.visual_bounds(bounds);
                        if anchor.replace(current) != current && selected.is_some() {
                            w.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_press(move |event, w, cx| {
                cx.stop_propagation();
                crate::hover::dismiss(w, cx);
                state.update(cx, |s, cx| {
                    if s.decision.selected.is_some() {
                        s.close(Choice::Cancel, w, cx);
                    } else {
                        s.previous = w.focused(cx);
                        s.decision.selected = Some(Choice::Cancel);
                        s.decision.keyboard = matches!(event, ClickEvent::Keyboard(_));
                        w.focus(&s.focus);
                        // Root binds Tab as an action before raw key events
                        // reach focused children. Override it only in this panel.
                        if !cx.has_global::<Presented>() {
                            cx.bind_keys(["tab", "shift-tab"].map(|key| {
                                KeyBinding::new(key, SwitchConfirmationChoice, Some(KEY_CONTEXT))
                            }));
                        }
                        let weak = cx.weak_entity();
                        cx.set_global(Presented(weak));
                        cx.notify();
                    }
                });
            });
        div().flex().flex_shrink_0().child(trigger).children(bubble)
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Decision};

    #[test]
    fn escape_cancel_and_outside_dismiss_without_mutation() {
        let mut state = Decision {
            selected: Some(Choice::Action),
            keyboard: true,
        };
        assert_eq!(state.key("escape", false), Some(Choice::Cancel));
        assert!(!state.finish(Choice::Cancel));
        assert!(!state.finish(Choice::Action));
        assert_eq!(state.key("enter", false), None);
    }

    #[test]
    fn keyboard_defaults_to_cancel_and_requires_a_fresh_explicit_action() {
        let mut state = Decision {
            selected: Some(Choice::Cancel),
            keyboard: false,
        };
        assert!(!state.keyboard);
        assert_eq!(state.key("enter", false), Some(Choice::Cancel));
        assert_eq!(state.key("tab", false), None);
        assert!(state.keyboard);
        assert_eq!(state.key("enter", true), None);
        assert_eq!(state.key("enter", false), Some(Choice::Action));
        assert!(state.finish(Choice::Action));
        assert!(!state.finish(Choice::Action));
    }
}
