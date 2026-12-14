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

#[derive(IntoElement)]
pub(super) struct OlTextField {
    state: Entity<InputState>,
    colors: Palette,
    scale: f32,
    height: Option<f32>,
    radius: f32,
    prefix_icon: Option<&'static str>,
    cleanable: bool,
    mask_toggle: bool,
    invalid: bool,
    multiline: bool,
    mono: bool,
    text_size_override: Option<f32>,
    bg_override: Option<Hsla>,
}

impl OlTextField {
    pub fn new(state: &Entity<InputState>, colors: Palette, scale: f32) -> Self {
        Self {
            state: state.clone(),
            colors,
            scale,
            height: None,
            radius: RADIUS_CONTROL,
            prefix_icon: None,
            cleanable: false,
            mask_toggle: false,
            invalid: false,
            multiline: false,
            mono: false,
            text_size_override: None,
            bg_override: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub fn prefix_icon(mut self, icon: &'static str) -> Self {
        self.prefix_icon = Some(icon);
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub fn mask_toggle(mut self) -> Self {
        self.mask_toggle = true;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn multiline(mut self, height: f32) -> Self {
        self.multiline = true;
        self.height = Some(height);
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn text_size(mut self, size: f32) -> Self {
        self.text_size_override = Some(size);
        self
    }

    pub fn bg_color(mut self, color: Hsla) -> Self {
        self.bg_override = Some(color);
        self
    }
}

impl RenderOnce for OlTextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
        let s = self.scale;
        let bg = self.bg_override.unwrap_or(self.colors.field_bg);
        let border_color = if self.invalid {
            self.colors.err
        } else if focused {
            self.colors.blue
        } else {
            gpui::transparent_black()
        };

        let mut input = Input::new(&self.state)
            .appearance(false)
            .cleanable(self.cleanable)
            .w_full()
            .p_0()
            .text_size(px(self.text_size_override.unwrap_or(15.) * s))
            .text_color(self.colors.ink)
            .when(self.mono, |i| i.font_family("monospace"));
        if self.mask_toggle {
            input = input.mask_toggle();
        }
        if self.multiline {
            let h = self.height.unwrap_or(112.0);
            input = input.h(px((h - 16.0).max(48.0) * s));
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .px(px(12. * s))
                .py(px(8. * s))
                .min_h(px(h * s))
                .rounded(px(self.radius * s))
                .bg(bg)
                .border_1()
                .border_color(border_color)
                .child(div().flex_1().min_w_0().w_full().child(input));
        }

        let h = self.height.unwrap_or(38.0);
        div()
            .w_full()
            .min_w_0()
            .h(px(h * s))
            .flex()
            .items_center()
            .gap(px(8. * s))
            .px(px(12. * s))
            .rounded(px(self.radius * s))
            .bg(bg)
            .border_1()
            .border_color(border_color)
            .when_some(self.prefix_icon, |row, icon| {
                row.child(
                    crate::assets::icon(icon)
                        .size(px(14. * s))
                        .text_color(self.colors.ink_3)
                        .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(input),
            )
    }
}

#[derive(IntoElement)]
struct SelectTrigger {
    id: ElementId,
    label: SharedString,
    scale: f32,
    colors: Palette,
    bg: Option<Hsla>,
    min_w: f32,
    disabled: bool,
    selected: bool,
}

impl Selectable for SelectTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for SelectTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let s = self.scale;
        let bg = self.bg.unwrap_or(self.colors.field_bg);
        let colors = self.colors;
        div()
            .id(self.id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8. * s))
            .h(px(34. * s))
            .min_w(px(self.min_w * s))
            .w_full()
            .px(px(12. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .bg(bg)
            .border_1()
            .border_color(if self.selected {
                colors.blue
            } else {
                gpui::transparent_black()
            })
            .text_size(px(14. * s))
            .text_color(colors.ink)
            .when(self.disabled, |d| d.opacity(0.5))
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |st| st.bg(colors.choice_active_bg))
                    .focus(move |st| st.border_color(colors.blue))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(self.label),
            )
            .child(
                crate::assets::icon("chevDown")
                    .size(px(11. * s))
                    .text_color(colors.ink_3)
                    .flex_shrink_0(),
            )
    }
}

#[derive(IntoElement)]
struct ActionMenuTrigger {
    id: ElementId,
    icon: &'static str,
    scale: f32,
    colors: Palette,
    size: f32,
    selected: bool,
}

impl Selectable for ActionMenuTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ActionMenuTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let s = self.scale;
        let colors = self.colors;
        div()
            .id(self.id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(px(self.size * s))
            .rounded_full()
            .cursor_pointer()
            .bg(if self.selected {
                colors.sidebar_active
            } else {
                colors.surface_2
            })
            .text_color(colors.ink_2)
            .hover(move |st| st.bg(colors.choice_active_bg).text_color(colors.ink))
            .active(move |st| st.bg(colors.sidebar_active))
            .child(crate::assets::icon(self.icon).size(px(16. * s)))
    }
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

    /// 1:1 translation of `.ol-field` single-line text input (`text-field.css`).
    pub(super) fn text_field(&self, state: &Entity<InputState>) -> OlTextField {
        OlTextField::new(state, self.colors, self.scale())
    }

    /// 1:1 translation of `.ol-field` search input with leading magnifying glass & clear button.
    pub(super) fn search_field(&self, state: &Entity<InputState>) -> OlTextField {
        OlTextField::new(state, self.colors, self.scale())
            .prefix_icon("search")
            .cleanable(true)
    }

    /// 1:1 translation of `ExpandingSearch` (`36x36` circular button expanding to `220px` soft pill).
    pub(super) fn expanding_search(
        &self,
        id: &'static str,
        state: &Entity<InputState>,
        open: bool,
        cx: &gpui::Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let has_value = !state.read(cx).value().trim().is_empty();
        if open || has_value {
            let input_entity = state.clone();
            div()
                .w(px(220. * s))
                .flex_shrink_0()
                .child(
                    OlTextField::new(&input_entity, c, s)
                        .height(36.0)
                        .radius(18.0)
                        .prefix_icon("search")
                        .cleanable(true),
                )
        } else {
            let input_entity = state.clone();
            div().flex_shrink_0().child(
                div()
                    .id(id)
                    .tab_index(0)
                    .size(px(36. * s))
                    .rounded_full()
                    .bg(c.field_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(c.ink_2)
                    .hover(move |st| st.bg(c.choice_active_bg).text_color(c.ink))
                    .child(crate::assets::icon("search").size(px(15. * s)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.search_open = true;
                        input_entity.update(cx, |field, cx| field.focus(window, cx));
                        cx.notify();
                    })),
            )
        }
    }

    /// 1:1 translation of React `Select` (`select.css` + `Select.tsx`).
    pub(super) fn ol_select(
        &self,
        id: impl Into<ElementId>,
        current_label: impl Into<SharedString>,
        selected_value: String,
        options: Vec<SelectOption>,
        anchor: Corner,
        bg: Option<Hsla>,
        min_w: f32,
        cx: &gpui::Context<Self>,
        on_select: impl Fn(&mut Self, String, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> AnyElement {
        let id: ElementId = id.into();
        let trigger_id = ElementId::Name(SharedString::from(format!("sel-trg:{id:?}")));
        let popover_id = ElementId::Name(SharedString::from(format!("sel-pop:{id:?}")));
        let list_id = ElementId::Name(SharedString::from(format!("sel-list:{id:?}")));
        let s = self.scale();
        let c = self.colors;
        let desktop = cx.weak_entity();
        let on_select = Rc::new(on_select);
        let empty_text = self.t("emptyStates.noOptionsAvailable");
        let disabled = options.is_empty();

        let trigger = SelectTrigger {
            id: trigger_id,
            label: current_label.into(),
            scale: s,
            colors: c,
            bg,
            min_w,
            disabled,
            selected: false,
        };
        if disabled {
            return trigger.into_any_element();
        }

        Popover::new(popover_id)
            .appearance(false)
            .overlay_closable(true)
            .anchor(anchor)
            .trigger(trigger)
            .content(move |_, _window, pop_cx| {
                let pop = pop_cx.entity();
                let mut list = div()
                    .id(list_id.clone())
                    .max_h(px(280. * s))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2. * s));
                if options.is_empty() {
                    list = list.child(
                        div()
                            .px(px(10. * s))
                            .py(px(16. * s))
                            .text_size(px(13. * s))
                            .text_color(c.ink_4)
                            .text_center()
                            .child(empty_text.clone()),
                    );
                } else {
                    for (idx, opt) in options.iter().enumerate() {
                        let is_selected = opt.value == selected_value;
                        let val = opt.value.clone();
                        let desktop = desktop.clone();
                        let pop = pop.clone();
                        let on_select = on_select.clone();
                        let mut item = div()
                            .id(("sel-item", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8. * s))
                            .px(px(12. * s))
                            .py(px(8. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .text_size(px(14. * s))
                            .text_color(if is_selected {
                                c.choice_active_ink
                            } else {
                                c.ink
                            })
                            .font_weight(if is_selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .when(opt.disabled, |el| el.opacity(0.45))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(opt.label.clone()),
                            );
                        if is_selected {
                            item = item.child(
                                crate::assets::icon("check")
                                    .size(px(12. * s))
                                    .text_color(c.blue)
                                    .flex_shrink_0(),
                            );
                        }
                        if !opt.disabled {
                            item = item
                                .cursor_pointer()
                                .hover(move |st| st.bg(c.choice_hover_bg))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    pop.update(cx, |state, cx| state.dismiss(window, cx));
                                    let _ = desktop.update(cx, |view, cx| {
                                        on_select(view, val.clone(), window, cx);
                                    });
                                    window.refresh();
                                });
                        }
                        list = list.child(item);
                    }
                }
                div()
                    .w(px(min_w.max(180.) * s))
                    .max_w(px(360. * s))
                    .p(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.select_popover_bg)
                    .border_1()
                    .border_color(c.select_popover_border)
                    .shadow(c.shadow_popover())
                    .child(list)
                    .with_animation(
                        "select-pop-in",
                        Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(gpui::ease_out_quint()),
                        move |el, t| {
                            el.opacity(0.25 + 0.75 * t)
                                .relative()
                                .top(px((1.0 - t) * -4.0 * s))
                        },
                    )
            })
            .into_any_element()
    }

    /// 1:1 translation of React `ActionMenu` (`36x36` circular `...` trigger + popover menu).
    pub(super) fn ol_action_menu(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        size: f32,
        anchor: Corner,
        items: Vec<ActionMenuItem>,
        cx: &gpui::Context<Self>,
    ) -> AnyElement {
        let id: ElementId = id.into();
        let trigger_id = ElementId::Name(SharedString::from(format!("menu-trg:{id:?}")));
        let popover_id = ElementId::Name(SharedString::from(format!("menu-pop:{id:?}")));
        let s = self.scale();
        let c = self.colors;
        let desktop = cx.weak_entity();
        let items = Rc::new(items);

        let trigger = ActionMenuTrigger {
            id: trigger_id,
            icon,
            scale: s,
            colors: c,
            size,
            selected: false,
        };

        Popover::new(popover_id)
            .appearance(false)
            .overlay_closable(true)
            .anchor(anchor)
            .trigger(trigger)
            .content(move |_, _window, pop_cx| {
                let pop = pop_cx.entity();
                let mut col = div()
                    .min_w(px(168. * s))
                    .max_w(px(280. * s))
                    .p(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.select_popover_bg)
                    .border_1()
                    .border_color(c.select_popover_border)
                    .shadow(c.shadow_popover())
                    .flex()
                    .flex_col()
                    .gap(px(2. * s));
                for (idx, item) in items.iter().enumerate() {
                    if item.divider_before {
                        col = col.child(
                            div()
                                .h(px(1.))
                                .mx(px(6. * s))
                                .my(px(4. * s))
                                .bg(c.line_soft),
                        );
                    }
                    let ink = if item.danger { c.err } else { c.ink };
                    let desktop = desktop.clone();
                    let pop = pop.clone();
                    let action = item.action.clone();
                    let mut row = div()
                        .id(("menu-item", idx))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(9. * s))
                        .px(px(10. * s))
                        .py(px(7. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .text_size(px(14. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .when(item.disabled, |el| el.opacity(0.45))
                        .when_some(item.icon, |el, ic| {
                            el.child(
                                crate::assets::icon(ic)
                                    .size(px(14. * s))
                                    .text_color(if item.danger { c.err } else { c.ink_2 })
                                    .flex_shrink_0(),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(item.label.clone()),
                                )
                                .when_some(item.detail.clone(), |el, detail| {
                                    el.child(
                                        div()
                                            .mt(px(2. * s))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(11.5 * s))
                                            .text_color(c.ink_4)
                                            .child(detail),
                                    )
                                }),
                        );
                    if !item.disabled {
                        row = row
                            .cursor_pointer()
                            .hover(move |st| st.bg(c.choice_hover_bg))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                pop.update(cx, |state, cx| state.dismiss(window, cx));
                                let _ = desktop.update(cx, |view, cx| action(view, window, cx));
                                window.refresh();
                            });
                    }
                    col = col.child(row);
                }
                col.with_animation(
                    "menu-pop-in",
                    Animation::new(std::time::Duration::from_millis(180))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        el.opacity(0.25 + 0.75 * t)
                            .relative()
                            .top(px((1.0 - t) * -4.0 * s))
                    },
                )
            })
            .into_any_element()
    }

    /// 1:1 translation of `.ol-switch` (`36x20px`, `16px` knob; or `sm`: `24x14px`, `10px` knob).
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

    /// 1:1 translation of `EmptyState(size="card")` (`empty-state.css:118-189`).
    pub(super) fn empty_state_card(
        &self,
        icon: &'static str,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        desc: Option<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let (card_bg, card_bd, tile_bg, tile_bd, icon_color) = match kind {
            EmptyStateKind::Normal => (
                c.surface_2,
                c.line,
                c.blue_soft,
                c.pill_blue_border,
                c.blue,
            ),
            EmptyStateKind::Neutral => (c.surface_2, c.line, c.surface, c.line, c.ink_3),
            EmptyStateKind::Failed => (
                c.err.opacity(0.06),
                c.err.opacity(0.28),
                c.err.opacity(0.12),
                c.err.opacity(0.28),
                c.err,
            ),
        };
        div()
            .w_full()
            .min_w_0()
            .min_h(px(58. * s))
            .px(px(14. * s))
            .py(px(12. * s))
            .rounded(px(RADIUS_PANEL * s))
            .bg(card_bg)
            .border_1()
            .border_color(card_bd)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12. * s))
            .child(
                div()
                    .size(px(38. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(tile_bg)
                    .border_1()
                    .border_color(tile_bd)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(
                        crate::assets::icon(icon)
                            .size(px(20. * s))
                            .text_color(icon_color),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(140. * s))
                    .flex()
                    .flex_col()
                    .gap(px(2. * s))
                    .child(
                        div()
                            .text_size(px(15. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(title.into()),
                    )
                    .when_some(desc, |col, d| {
                        col.child(
                            div()
                                .text_size(px(13.5 * s))
                                .text_color(c.ink_3)
                                .child(d),
                        )
                    }),
            )
            .when_some(action, |row, act| {
                row.child(div().flex().items_center().gap(px(6. * s)).child(act))
            })
    }

    /// 1:1 translation of `EmptyState(size="page")` (`empty-state.css:73-116`).
    pub(super) fn empty_state_page(
        &self,
        icon: &'static str,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        desc: Option<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let (tile_bg, tile_bd, icon_color) = match kind {
            EmptyStateKind::Normal => (c.blue_soft, c.pill_blue_border, c.blue),
            EmptyStateKind::Neutral => (c.surface_2, c.line, c.ink_3),
            EmptyStateKind::Failed => (c.err.opacity(0.10), c.err.opacity(0.28), c.err),
        };
        div()
            .w_full()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24. * s))
            .py(px(40. * s))
            .gap(px(10. * s))
            .child(
                div()
                    .size(px(52. * s))
                    .mb(px(4. * s))
                    .rounded(px(16. * s))
                    .bg(tile_bg)
                    .border_1()
                    .border_color(tile_bd)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::assets::icon(icon)
                            .size(px(24. * s))
                            .text_color(icon_color),
                    ),
            )
            .child(
                div()
                    .max_w(px(360. * s))
                    .text_center()
                    .text_size(px(16. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(title.into()),
            )
            .when_some(desc, |col, d| {
                col.child(
                    div()
                        .max_w(px(360. * s))
                        .text_center()
                        .text_size(px(14. * s))
                        .text_color(c.ink_3)
                        .child(d),
                )
            })
            .when_some(action, |col, act| {
                col.child(
                    div()
                        .mt(px(6. * s))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8. * s))
                        .child(act),
                )
            })
    }

    /// 1:1 translation of `EmptyState(size="row")` (`empty-state.css:190-235`).
    pub(super) fn empty_state_row(
        &self,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let failed = kind == EmptyStateKind::Failed;
        div()
            .w_full()
            .min_h(px(36. * s))
            .px(px(12. * s))
            .py(px(8. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .border_1()
            .when(!failed, |d| d.border_dashed().border_color(c.line))
            .when(failed, |d| {
                d.border_color(c.err.opacity(0.30)).bg(c.err.opacity(0.05))
            })
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10. * s))
            .child(
                div()
                    .flex_1()
                    .min_w(px(140. * s))
                    .text_size(px(14. * s))
                    .text_color(if failed { c.ink_2 } else { c.ink_3 })
                    .child(title.into()),
            )
            .when_some(action, |row, act| row.child(act))
    }

    /// 1:1 translation of `.ol-section-title` (`refinements.css:113-128`).
    pub(super) fn section_title(&self, title: impl Into<SharedString>) -> Div {
        let s = self.scale();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6. * s))
            .pb(px(10. * s))
            .mb(px(4. * s))
            .border_b_1()
            .border_color(self.colors.line)
            .text_size(px(14.5 * s))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.colors.ink_2)
            .child(title.into())
    }

    /// 1:1 translation of 2-column `.ol-setting-row` (`setting-row.css`).
    pub(super) fn setting_row_2col(
        &self,
        label: impl Into<SharedString>,
        desc: Option<SharedString>,
        first: bool,
        control: impl IntoElement,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(16. * s))
            .py(px(16. * s))
            .when(!first, |row| {
                row.border_t_1().border_color(c.line_soft)
            })
            .child(
                div()
                    .w(px(236. * s))
                    .flex_shrink_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.5 * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(label.into()),
                    )
                    .when_some(desc, |col, d| {
                        col.child(
                            div()
                                .mt(px(4. * s))
                                .text_size(px(13. * s))
                                .text_color(c.ink_4)
                                .child(d),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_start()
                    .child(control),
            )
    }

    /// Inset white/surface frame inside `28px` raised cards (History, Style Packs, Usage).
    pub(super) fn inset_frame(&self) -> Div {
        let s = self.scale();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .rounded(px(RADIUS_PANEL * s))
            .bg(self.colors.surface)
    }

    /// Monospace keycap badge (`Kbd.tsx`).
    pub(super) fn kbd_badge(&self, text: impl Into<SharedString>) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .px(px(8. * s))
            .py(px(3. * s))
            .min_h(px(24. * s))
            .rounded(px(7. * s))
            .bg(c.surface_2)
            .border_1()
            .border_color(c.line_strong)
            .text_size(px(13. * s))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c.ink)
            .child(text.into())
    }

    /// 1:1 translation of `PageHeader.tsx`.
    pub(super) fn page_header_view(
        &self,
        spec: PageHeaderSpec,
        right: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(24. * s))
            .flex_shrink_0()
            .mb(px(if spec.compact { 2. } else { 8. } * s))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when_some(spec.kicker, |col, kicker| {
                        col.child(
                            div()
                                .text_size(px(12. * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.ink_4)
                                .mb(px(6. * s))
                                .child(kicker.to_uppercase()),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(28. * s))
                            .line_height(px(35. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .when_some(self.font_family("title"), |t, f| t.font_family(f))
                            .child(spec.title),
                    )
                    .when_some(spec.desc, |col, desc| {
                        col.child(
                            div()
                                .mt(px(6. * s))
                                .max_w(px(640. * s))
                                .text_size(px(14.5 * s))
                                .text_color(c.ink_3)
                                .child(desc),
                        )
                    }),
            )
            .when_some(right, |row, actions| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .flex_shrink_0()
                        .child(actions),
                )
            })
    }

    /// 1:1 translation of `ToastPanel` (`toast.css`).
    pub(super) fn render_toast(
        &self,
        text: String,
        is_error: bool,
        cx: &gpui::Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let is_success = !is_error
            && (text == self.t("common.copied")
                || text == self.t("common.saved")
                || text == self.t("common.apiKeySaved")
                || text == self.t("style.pack.saveSuccess")
                || text.contains("Saved")
                || text.contains("已保存")
                || text.contains("已复制"));
        let badge_bg: Hsla = if is_error {
            if c.is_dark {
                gpui::rgb(0xff453a).into()
            } else {
                gpui::rgb(0xff3b30).into()
            }
        } else if is_success {
            if c.is_dark {
                gpui::rgb(0x30d158).into()
            } else {
                gpui::rgb(0x34c759).into()
            }
        } else if c.is_dark {
            gpui::rgb(0x0a84ff).into()
        } else {
            gpui::rgb(0x007aff).into()
        };
        let badge_icon = if is_error {
            "close"
        } else if is_success {
            "check"
        } else {
            "info"
        };

        let formatted = if is_error {
            crate::app_service::format_error_notice(&text, &self.catalog)
        } else {
            crate::app_service::FormattedNotice {
                title: text.clone(),
                description: None,
            }
        };

        let toast_anim_id = ElementId::Name(SharedString::from(format!("toast:{}", self.toast_seq)));
        let top_base = if cfg!(target_os = "macos") { 36. } else { 14. };
        div()
            .absolute()
            .top(px(top_base * s))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(356. * s))
                    .max_w(gpui::relative(0.88))
                    .p(px(12. * s))
                    .rounded(px(24. * s))
                    .bg(c.toast_bg)
                    .border_1()
                    .border_color(c.toast_line)
                    .shadow(c.shadow_toast())
                    .flex()
                    .items_center()
                    .gap(px(12. * s))
                    .child(
                        div()
                            .size(px(36. * s))
                            .rounded(px(12. * s))
                            .bg(badge_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                crate::assets::icon(badge_icon)
                                    .size(px(17. * s))
                                    .text_color(gpui::white()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3. * s))
                            .child(
                                div()
                                    .text_size(px(14. * s))
                                    .line_height(px(20. * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .line_clamp(2)
                                    .child(formatted.title),
                            )
                            .when_some(formatted.description, |col, desc| {
                                col.child(
                                    div()
                                        .text_size(px(13. * s))
                                        .line_height(px(18. * s))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(c.ink_3)
                                        .line_clamp(3)
                                        .child(desc),
                                )
                            }),
                    )
                    .child(self.ol_icon_button(
                        "dismiss-notice",
                        "close",
                        String::new(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.notice = None;
                            view.notice_error = false;
                            view.notice_timer = None;
                            cx.notify();
                        },
                    ))
                    .with_animation(
                        toast_anim_id,
                        Animation::new(std::time::Duration::from_millis(240))
                            .with_easing(gpui::ease_out_quint()),
                        move |el, t| {
                            el.opacity(t)
                                .relative()
                                .top(px((1.0 - t) * -12.0 * s))
                        },
                    ),
            )
    }
}
