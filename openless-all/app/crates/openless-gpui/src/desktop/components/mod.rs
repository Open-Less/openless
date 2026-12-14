mod inputs;
mod layout;
mod menus;

pub(super) use inputs::OlTextField;

use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Corner, Div, ElementId, Entity,
    Focusable, FontWeight, Hsla, IntoElement, RenderOnce, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use gpui_component::{
    Selectable,
    input::{Input, InputState},
    popover::Popover,
};

use super::Desktop;
use super::theme::{
    Palette, RADIUS_BUTTON, RADIUS_CONTROL, RADIUS_PANEL, RADIUS_SEGMENTED,
    RADIUS_SEGMENTED_INNER,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonVariant {
    Primary,
    Blue,
    Secondary,
    Tertiary,
    Ghost,
    Text,
    Danger,
    DangerGhost,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonSize {
    Sm,
    Md,
    Lg,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PillTone {
    Default,
    Blue,
    Ok,
    Warn,
    Outline,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PillSize {
    Sm,
    Md,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EmptyStateKind {
    Normal,
    Neutral,
    Failed,
}

#[derive(Clone)]
pub(super) struct SelectOption {
    pub value: String,
    pub label: String,
    pub disabled: bool,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }
}

pub(super) struct ActionMenuItem {
    pub id: SharedString,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub icon: Option<&'static str>,
    pub danger: bool,
    pub divider_before: bool,
    pub disabled: bool,
    pub action: Rc<dyn Fn(&mut Desktop, &mut Window, &mut gpui::Context<Desktop>)>,
}

impl ActionMenuItem {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: impl Fn(&mut Desktop, &mut Window, &mut gpui::Context<Desktop>) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            icon: None,
            danger: false,
            divider_before: false,
            disabled: false,
            action: Rc::new(action),
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn divider_before(mut self) -> Self {
        self.divider_before = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

pub(super) struct PageHeaderSpec {
    pub kicker: Option<String>,
    pub title: String,
    pub desc: Option<String>,
    pub compact: bool,
}

impl Desktop {
    /// 1:1 translation of React `Button` (`openless-all/app/src/ui/controls/button.css`).
    pub(super) fn ol_button(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        variant: ButtonVariant,
        size: ButtonSize,
        cx: &gpui::Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
        let (min_h, px_val, py_val, font_size) = match size {
            ButtonSize::Sm => (30., 12., 4., 14.),
            ButtonSize::Md => (40., 18., 6., 15.5),
            ButtonSize::Lg => (44., 22., 8., 17.),
        };
        let (bg, edge, ink, hover_bg, press_bg, hover_ink) = match variant {
            ButtonVariant::Primary => (
                c.primary_solid_bg,
                gpui::transparent_black(),
                c.primary_solid_ink,
                c.primary_solid_hover,
                c.primary_solid_press,
                c.primary_solid_ink,
            ),
            ButtonVariant::Blue => (
                c.accent_solid_bg,
                gpui::transparent_black(),
                c.accent_solid_ink,
                c.accent_solid_hover,
                c.accent_solid_press,
                c.accent_solid_ink,
            ),
            ButtonVariant::Secondary => (
                if c.is_dark { c.surface_2 } else { c.surface },
                c.line_strong,
                c.ink,
                if c.is_dark {
                    c.control_muted_strong
                } else {
                    c.surface_2
                },
                c.sidebar_active,
                c.ink,
            ),
            ButtonVariant::Tertiary => (
                if c.is_dark {
                    c.control_muted_strong
                } else {
                    c.surface_2
                },
                c.line,
                c.ink,
                c.sidebar_hover,
                c.sidebar_active,
                c.ink,
            ),
            ButtonVariant::Ghost => (
                gpui::transparent_black(),
                gpui::transparent_black(),
                c.ink_2,
                c.surface_2,
                c.sidebar_active,
                c.ink,
            ),
            ButtonVariant::Text => (
                gpui::transparent_black(),
                gpui::transparent_black(),
                c.ink_3,
                gpui::transparent_black(),
                c.surface_2,
                c.ink,
            ),
            ButtonVariant::Danger => (
                c.danger_solid_bg,
                gpui::transparent_black(),
                c.danger_solid_ink,
                c.danger_solid_hover,
                c.danger_solid_press,
                c.danger_solid_ink,
            ),
            ButtonVariant::DangerGhost => (
                gpui::transparent_black(),
                gpui::transparent_black(),
                c.err,
                c.err.opacity(0.10),
                c.err.opacity(0.18),
                c.err,
            ),
        };
        let label_text: SharedString = text.into();
        let mut el = div()
            .id(id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .gap(px(5. * s))
            .min_h(px(min_h * s))
            .px(px(px_val * s))
            .py(px(py_val * s))
            .rounded(px(RADIUS_BUTTON * s))
            .bg(bg)
            .border_1()
            .border_color(edge)
            .text_color(ink)
            .text_size(px(font_size * s))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(move |st| st.bg(hover_bg).text_color(hover_ink))
            .active(move |st| {
                st.bg(press_bg)
                    .pt(px((py_val + 1.) * s))
                    .pb(px((py_val - 1.).max(0.) * s))
            })
            .focus(move |st| st.border_color(c.blue))
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                action(view, window, cx);
            }));
        if !label_text.is_empty() {
            let label = div().min_w_0().child(label_text);
            el = el.child(if variant == ButtonVariant::Text {
                label.underline()
            } else {
                label
            });
        }
        el
    }

    /// Pill button with a leading icon (matching React `<Button icon="...">`).
    pub(super) fn ol_button_icon(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        text: impl Into<SharedString>,
        variant: ButtonVariant,
        size: ButtonSize,
        cx: &gpui::Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let s = self.scale();
        let icon_size = match size {
            ButtonSize::Sm => 14.0,
            ButtonSize::Md => 16.0,
            ButtonSize::Lg => 17.0,
        };
        let text: SharedString = text.into();
        let mut btn = self.ol_button(id, "", variant, size, cx, action);
        btn = btn.child(crate::assets::icon(icon).size(px(icon_size * s)));
        if !text.is_empty() {
            let label = div().min_w_0().child(text);
            btn = btn.child(if variant == ButtonVariant::Text {
                label.underline()
            } else {
                label
            });
        }
        btn
    }

    /// Circular icon-only button (`40x40` md / `28x28` sm, matching `[data-button-icon-only]`).
    pub(super) fn ol_icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        hint: String,
        variant: ButtonVariant,
        size: ButtonSize,
        cx: &gpui::Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let s = self.scale();
        let (dim, icon_size) = match size {
            ButtonSize::Sm => (28.0, 14.0),
            ButtonSize::Md => (36.0, 16.0),
            ButtonSize::Lg => (40.0, 17.0),
        };
        self.ol_button(id, "", variant, size, cx, action)
            .size(px(dim * s))
            .min_h(px(dim * s))
            .p_0()
            .rounded_full()
            .child(crate::assets::icon(icon).size(px(icon_size * s)))
            .when(!hint.is_empty(), |btn| {
                btn.tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                })
            })
    }

    /// 1:1 translation of React `Pill` (`openless-all/app/src/ui/controls/Pill.tsx`).
    pub(super) fn pill(&self, text: impl Into<SharedString>, tone: PillTone, size: PillSize) -> Div {
        let s = self.scale();
        let c = self.colors;
        let (bg, ink) = match tone {
            PillTone::Default => (c.pill_bg, c.ink_2),
            PillTone::Blue => (c.pill_blue_bg, c.blue),
            PillTone::Ok => (c.pill_ok_bg, c.ok),
            PillTone::Warn => (c.warn_soft, c.warn),
            PillTone::Outline => (c.surface_2, c.ink_3),
            PillTone::Dark => (c.pill_selected_bg, c.pill_selected_ink),
        };
        let (px_val, py_val, font_size) = match size {
            PillSize::Sm => (8.5, 3.0, 11.5),
            PillSize::Md => (12.0, 4.0, 12.5),
        };
        div()
            .flex()
            .items_center()
            .gap(px(4. * s))
            .flex_shrink_0()
            .rounded_full()
            .px(px(px_val * s))
            .py(px(py_val * s))
            .bg(bg)
            .text_color(ink)
            .text_size(px(font_size * s))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(text.into())
    }

    /// 1:1 translation of `.ol-segmented` track (`global.css:927-939` & `continuous-corners.css:57-64`).
    pub(super) fn segmented_track(&self) -> Div {
        let s = self.scale();
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(4. * s))
            .p(px(4. * s))
            .rounded(px(RADIUS_SEGMENTED * s))
            .bg(self.colors.surface)
            .border_1()
            .border_color(self.colors.line_strong)
    }

    /// Single option inside `segmented_track()`.
    pub(super) fn segmented_option(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: Option<&'static str>,
        active: bool,
        compact: bool,
        cx: &gpui::Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
        div()
            .id(id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4. * s))
            .px(px((if compact { 8.5 } else { 12.0 }) * s))
            .py(px(4. * s))
            .rounded(px(RADIUS_SEGMENTED_INNER * s))
            .text_size(px(13. * s))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(active, |el| {
                el.bg(c.surface_2)
                    .text_color(c.ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |el| {
                el.text_color(c.inactive)
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |st| st.bg(c.choice_hover_bg).text_color(c.choice_hover_ink))
            })
            .when_some(icon, |el, name| {
                el.child(crate::assets::icon(name).size(px(12. * s)))
            })
            .child(label.into())
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                action(view, window, cx);
            }))
    }


    pub(super) fn ol_switch(
        &self,
        id: impl Into<ElementId>,
        checked: bool,
        small: bool,
        disabled: bool,
        cx: &gpui::Context<Self>,
        on_toggle: impl Fn(&mut Self, bool, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
        let id: ElementId = id.into();
        let sw_key: SharedString = format!("{id:?}").into();
        let anim_state = self.switch_gen.get(&sw_key).copied();
        let display_checked = match anim_state {
            Some((_, target, started))
                if target == checked
                    || started.elapsed() < std::time::Duration::from_millis(800) =>
            {
                target
            }
            _ => checked,
        };
        let (w, h, knob) = if small {
            (24.0, 14.0, 10.0)
        } else {
            (36.0, 20.0, 16.0)
        };
        let travel = (w - knob - 4.0) * s;
        let knob_base = div()
            .absolute()
            .top(px(2. * s))
            .size(px(knob * s))
            .rounded_full()
            .bg(c.toggle_knob)
            .when(!small, |k| k.shadow(c.shadow_knob()));
        let knob_el: AnyElement = if let Some((gen_id, target, started)) = anim_state
            && (target == checked || started.elapsed() < std::time::Duration::from_millis(800))
        {
            let anim_id = ElementId::Name(SharedString::from(format!("sw:{sw_key}:{gen_id}")));
            knob_base
                .with_animation(
                    anim_id,
                    Animation::new(std::time::Duration::from_millis(180))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        let offset = if target {
                            2. * s + travel * t
                        } else {
                            2. * s + travel * (1.0 - t)
                        };
                        el.left(px(offset))
                    },
                )
                .into_any_element()
        } else {
            knob_base
                .left(px(if display_checked {
                    2. * s + travel
                } else {
                    2. * s
                }))
                .into_any_element()
        };
        let mut sw = div()
            .id(id)
            .tab_index(0)
            .relative()
            .flex_shrink_0()
            .w(px(w * s))
            .h(px(h * s))
            .rounded_full()
            .bg(if display_checked {
                c.blue
            } else {
                c.toggle_off_bg
            })
            .when(disabled, |d| d.opacity(0.45))
            .child(knob_el);
        if !disabled {
            sw = sw
                .cursor_pointer()
                .hover(|d| d.opacity(0.9))
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    let next_checked = !display_checked;
                    let next_gen = view
                        .switch_gen
                        .get(&sw_key)
                        .map(|(g, _, _)| *g)
                        .unwrap_or(0)
                        + 1;
                    view.switch_gen.insert(
                        sw_key.clone(),
                        (next_gen, next_checked, std::time::Instant::now()),
                    );
                    on_toggle(view, next_checked, window, cx);
                }));
        }
        sw
    }

}
