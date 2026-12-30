use super::*;
use crate::{
    motion::{DURATION_HOVER_MS, DURATION_SM_MS, EASE_OUT_STRONG, Scalar},
    widgets::{Palette, dp},
};
use gpui::{BoxShadow, div, point, px, rgb, rgba};
use gpui_component::{Disableable, Theme};

pub type ToggleCallback = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(gpui::IntoElement)]
pub struct Toggle {
    pub id: ElementId,
    pub name: SharedString,
    pub checked: bool,
    pub disabled: bool,
    pub change: ToggleCallback,
}

impl Disableable for Toggle {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            name,
            checked,
            disabled,
            change,
        } = self;
        let click = change.clone();
        let target = checked as u8 as f32;
        let (position, color) = window.with_global_id(id.clone(), |id, w| {
            w.with_element_state(id, |state: Option<[Scalar; 2]>, w| {
                let mut motion = state.unwrap_or_else(|| [Scalar::at(target), Scalar::at(target)]);
                let position = motion[0].value(target, DURATION_SM_MS, EASE_OUT_STRONG, w);
                let color = motion[1].value(target, DURATION_HOVER_MS, EASE_OUT_STRONG, w);
                ((position, color), motion)
            })
        });
        let p = Palette::new(Theme::global(cx).is_dark());
        let off = gpui::Hsla::from(rgba(if p.dark { 0xe2e8f02e } else { 0x00000026 }));
        let stretch = if crate::capsule::reduced_motion() || crate::capsule::transitions_disabled()
        {
            0.
        } else {
            (position * std::f32::consts::PI).sin().max(0.) * 2.
        };
        let thumb_w = 16. + stretch;
        let thumb_left = 2. + position * (16. - stretch);
        let switch = div()
            .id(id.clone())
            .relative()
            .flex_shrink_0()
            .w(dp(36.))
            .h(dp(20.))
            .rounded_full()
            .bg(off)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(p.blue.opacity(color)),
            )
            .child(
                div()
                    .absolute()
                    .w(dp(thumb_w))
                    .h(dp(16.))
                    .top(dp(2.))
                    .left(dp(thumb_left))
                    .rounded_full()
                    .bg(rgb(if p.dark { 0xfafafa } else { 0xffffff }))
                    .shadow(vec![BoxShadow {
                        color: rgba(0x00000040).into(),
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                    }]),
            )
            .when_else(
                disabled,
                |d| d.opacity(0.45).cursor_not_allowed(),
                |d| {
                    d.cursor_pointer()
                        .hover(|d| d.opacity(0.9))
                        .active(|d| d.opacity(0.72))
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            click(&!checked, w, cx);
                        })
                },
            );
        if !active() {
            return switch.into_any_element();
        }
        gpui::div()
            .flex()
            .flex_shrink_0()
            .child(switch)
            .child(marker(move |bounds, s, _, _| {
                let mut node = Node::new(Role::Switch);
                node.set_label(name.as_ref());
                node.set_toggled(if checked {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                });
                let callback = if disabled {
                    node.set_disabled();
                    None
                } else {
                    node.add_action(Action::Click);
                    let callback: Callback = Rc::new(move |_, w, cx| change(&!checked, w, cx));
                    Some(callback)
                };
                s.items.push(Item {
                    id: Some(id),
                    stable_id: false,
                    bounds,
                    node,
                    callback,
                    focused: false,
                });
            }))
            .into_any_element()
    }
}
