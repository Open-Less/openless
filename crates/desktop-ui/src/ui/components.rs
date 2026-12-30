//! Standardized application-wide GPUI components built on OpenLess design tokens.

use super::{
    AnimatedIcon, Palette, StatusTone, control_height, hover_sensor, icon_size, radius, space,
    type_size,
};
use crate::{
    access::Accessible,
    motion::{DURATION_SM_MS, EASE_OUT_STRONG, Scalar},
    widgets::{TABULAR, col, dp, icon, label, paragraph, row},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Destructive,
    Subtle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Compact,
    Default,
    Large,
}

impl ButtonSize {
    pub fn height_dp(self) -> f32 {
        match self {
            Self::Compact => control_height::COMPACT,
            Self::Default => control_height::DEFAULT,
            Self::Large => control_height::LARGE,
        }
    }

    pub fn pad_x_dp(self) -> f32 {
        match self {
            Self::Compact => 10.,
            Self::Default => 14.,
            Self::Large => 18.,
        }
    }

    pub fn font_size_dp(self) -> f32 {
        match self {
            Self::Compact => type_size::SMALL,
            Self::Default => type_size::CONTROL,
            Self::Large => type_size::BODY,
        }
    }

    pub fn icon_size_dp(self) -> f32 {
        match self {
            Self::Compact => icon_size::XS,
            Self::Default => icon_size::SM,
            Self::Large => icon_size::MD,
        }
    }
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type ChangeHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct UiButton {
    id: ElementId,
    palette: Palette,
    label: SharedString,
    variant: ButtonVariant,
    size: ButtonSize,
    leading: Option<&'static str>,
    trailing: Option<&'static str>,
    disabled: bool,
    full_width: bool,
    on_press: Option<ClickHandler>,
}

impl UiButton {
    pub fn new(id: impl Into<ElementId>, palette: Palette, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            palette,
            label: label.into(),
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Default,
            leading: None,
            trailing: None,
            disabled: false,
            full_width: false,
            on_press: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn leading(mut self, glyph: &'static str) -> Self {
        self.leading = Some(glyph);
        self
    }

    pub fn trailing(mut self, glyph: &'static str) -> Self {
        self.trailing = Some(glyph);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[allow(dead_code)]
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn on_press(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UiButton {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let h = self.size.height_dp();
        let px_dp = self.size.pad_x_dp();
        let fs = self.size.font_size_dp();
        let isz = self.size.icon_size_dp();

        let (bg, fg, border) = if self.disabled {
            (p.disabled_fill(), p.disabled_text(), None)
        } else {
            match self.variant {
                ButtonVariant::Primary => (p.ink, p.bg, None),
                ButtonVariant::Secondary => {
                    (p.secondary_fill(), p.text, Some(p.secondary_border()))
                }
                ButtonVariant::Ghost => (transparent_black(), p.text, None),
                ButtonVariant::Destructive => {
                    let (dfg, dbg) = p.tone_colors(StatusTone::Danger);
                    (dbg, dfg, Some(dfg.opacity(0.24)))
                }
                ButtonVariant::Subtle => (p.subtle, p.blue, None),
            }
        };

        let icon_key = SharedString::from(format!("btn-icon-{}", self.id));
        let sensor_key = SharedString::from(format!("btn-sensor-{}", self.id));
        let has_icon = !self.disabled && (self.leading.is_some() || self.trailing.is_some());

        row()
            .id(self.id.clone())
            .named(self.label.clone())
            .relative()
            .h(dp(h))
            .px(dp(px_dp))
            .gap(dp(6.))
            .rounded(radius::md())
            .justify_center()
            .whitespace_nowrap()
            .flex_shrink_0()
            .when(self.full_width, |d| d.w_full())
            .bg(bg)
            .text_color(fg)
            .text_size(dp(fs))
            .font_weight(FontWeight::MEDIUM)
            .when_some(border, |d, c| d.border_1().border_color(c))
            .when(has_icon, |d| {
                d.child(hover_sensor(icon_key.clone(), sensor_key))
            })
            .when_some(self.leading, |d, glyph| {
                d.child(AnimatedIcon::new(glyph, isz, fg).key(icon_key.clone()))
            })
            .child(self.label)
            .when_some(self.trailing, |d, glyph| {
                d.child(AnimatedIcon::new(glyph, isz, fg).key(icon_key.clone()))
            })
            .when_else(
                self.disabled,
                |d| d.cursor_not_allowed(),
                |d| {
                    let variant = self.variant;
                    d.cursor_pointer()
                        .hover(move |s| match variant {
                            ButtonVariant::Primary => s.opacity(0.86),
                            ButtonVariant::Secondary | ButtonVariant::Ghost => {
                                s.bg(p.hover).text_color(p.ink)
                            }
                            ButtonVariant::Destructive | ButtonVariant::Subtle => s.opacity(0.84),
                        })
                        .active(move |s| match variant {
                            ButtonVariant::Primary => s.opacity(0.68),
                            _ => s.bg(p.pressed_bg()),
                        })
                        .when_some(self.on_press, |d, handler| {
                            d.on_press(move |ev, w, cx| {
                                cx.stop_propagation();
                                handler(ev, w, cx);
                            })
                        })
                },
            )
    }
}

#[derive(IntoElement)]
pub struct UiBadge {
    palette: Palette,
    text: SharedString,
    tone: StatusTone,
    glyph: Option<&'static str>,
    tabular: bool,
}

impl UiBadge {
    pub fn new(palette: Palette, text: impl Into<SharedString>) -> Self {
        Self {
            palette,
            text: text.into(),
            tone: StatusTone::Neutral,
            glyph: None,
            tabular: true,
        }
    }

    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn icon(mut self, glyph: &'static str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    #[allow(dead_code)]
    pub fn tabular(mut self, tabular: bool) -> Self {
        self.tabular = tabular;
        self
    }
}

impl RenderOnce for UiBadge {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (fg, bg) = self.palette.tone_colors(self.tone);
        let mut el = row()
            .whitespace_nowrap()
            .flex_shrink_0()
            .rounded(radius::sm())
            .px(dp(space::ITEM))
            .py(dp(3.))
            .gap(dp(4.))
            .bg(bg)
            .text_color(fg)
            .text_size(dp(type_size::CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .when_some(self.glyph, |d, g| d.child(icon(g, icon_size::XS, fg)))
            .child(self.text);
        if self.tabular {
            el.text_style()
                .get_or_insert_with(Default::default)
                .font_features = Some(TABULAR.clone());
        }
        el
    }
}

#[derive(IntoElement)]
pub struct UiCheckbox {
    id: ElementId,
    palette: Palette,
    label: SharedString,
    checked: bool,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl UiCheckbox {
    pub fn new(
        id: impl Into<ElementId>,
        palette: Palette,
        label: impl Into<SharedString>,
        checked: bool,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            label: label.into(),
            checked,
            disabled: false,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiCheckbox {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let checked = self.checked;
        row()
            .id(self.id)
            .named(self.label.clone())
            .gap(dp(space::ITEM))
            .flex_shrink_0()
            .when(self.disabled, |d| d.opacity(0.45).cursor_not_allowed())
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.opacity(0.86))
                    .when_some(self.on_change, |d, f| {
                        d.on_press(move |_, w, cx| {
                            cx.stop_propagation();
                            f(!checked, w, cx);
                        })
                    })
            })
            .child(p.check(checked))
            .when(!self.label.is_empty(), |d| {
                d.child(label(self.label, type_size::CONTROL, p.text))
            })
    }
}

#[derive(IntoElement)]
pub struct UiRadio {
    id: ElementId,
    palette: Palette,
    label: SharedString,
    selected: bool,
    disabled: bool,
    on_select: Option<SelectHandler>,
}

impl UiRadio {
    pub fn new(
        id: impl Into<ElementId>,
        palette: Palette,
        label: impl Into<SharedString>,
        selected: bool,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            label: label.into(),
            selected,
            disabled: false,
            on_select: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiRadio {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        row()
            .id(self.id)
            .tab(self.label.clone(), self.selected)
            .gap(dp(space::ITEM))
            .flex_shrink_0()
            .when(self.disabled, |d| d.opacity(0.45).cursor_not_allowed())
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.opacity(0.86))
                    .when_some(self.on_select, |d, f| {
                        d.on_press(move |_, w, cx| {
                            cx.stop_propagation();
                            f(w, cx);
                        })
                    })
            })
            .child(
                row()
                    .size(dp(16.))
                    .rounded_full()
                    .justify_center()
                    .border_1()
                    .flex_shrink_0()
                    .when_else(
                        self.selected,
                        |d| {
                            d.border_color(p.accent())
                                .bg(p.bg)
                                .child(div().size(dp(8.)).rounded_full().bg(p.accent()))
                        },
                        |d| d.border_color(p.line_strong()).bg(p.bg),
                    ),
            )
            .when(!self.label.is_empty(), |d| {
                d.child(label(self.label, type_size::CONTROL, p.text))
            })
    }
}

#[derive(IntoElement)]
pub struct UiProgress {
    id: ElementId,
    palette: Palette,
    value: f32,
    height_dp: f32,
    tone: StatusTone,
}

impl UiProgress {
    pub fn new(id: impl Into<ElementId>, palette: Palette, value: f32) -> Self {
        Self {
            id: id.into(),
            palette,
            value: value.clamp(0., 1.),
            height_dp: 6.,
            tone: StatusTone::Accent,
        }
    }

    pub fn height(mut self, height_dp: f32) -> Self {
        self.height_dp = height_dp;
        self
    }

    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }
}

impl RenderOnce for UiProgress {
    fn render(self, w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let target = self.value;
        let fill_ratio = w.with_global_id(self.id, |id, w| {
            w.with_element_state(id, |prior: Option<Scalar>, w| {
                let mut s = prior.unwrap_or_else(|| Scalar::at(target));
                let v = s.value(target, DURATION_SM_MS, EASE_OUT_STRONG, w);
                (v.clamp(0., 1.), s)
            })
        });
        let color = match self.tone {
            StatusTone::Accent => p.accent(),
            StatusTone::Success => p.green,
            StatusTone::Warning => p.amber_fg(),
            StatusTone::Danger => p.red,
            StatusTone::Neutral | StatusTone::Muted => p.secondary,
        };
        div()
            .w_full()
            .h(dp(self.height_dp))
            .rounded_full()
            .bg(p.ink.opacity(if p.dark { 0.12 } else { 0.08 }))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(fill_ratio))
                    .rounded_full()
                    .bg(color),
            )
    }
}

#[derive(IntoElement)]
pub struct UiKeycap {
    palette: Palette,
    text: SharedString,
}

impl UiKeycap {
    pub fn new(palette: Palette, text: impl Into<SharedString>) -> Self {
        Self {
            palette,
            text: text.into(),
        }
    }
}

impl RenderOnce for UiKeycap {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        row()
            .flex_shrink_0()
            .whitespace_nowrap()
            .h(dp(22.))
            .min_w(dp(22.))
            .px(dp(6.))
            .justify_center()
            .rounded(radius::sm())
            .bg(p.bg)
            .border_1()
            .border_color(p.line_strong())
            .text_size(dp(type_size::CAPTION))
            .font_family(p.fonts.code)
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.secondary)
            .child(self.text)
    }
}

#[derive(IntoElement)]
pub struct UiSectionHeader {
    palette: Palette,
    title: SharedString,
    description: Option<SharedString>,
    trailing: Option<AnyElement>,
}

impl UiSectionHeader {
    pub fn new(palette: Palette, title: impl Into<SharedString>) -> Self {
        Self {
            palette,
            title: title.into(),
            description: None,
            trailing: None,
        }
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
}

impl RenderOnce for UiSectionHeader {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        row()
            .w_full()
            .justify_between()
            .when(self.description.is_some(), |d| d.items_start())
            .gap(dp(space::CONTROL))
            .flex_shrink_0()
            .child(
                col()
                    .flex_1()
                    .gap(dp(2.))
                    .child(
                        paragraph(self.title, type_size::BODY, p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when_some(self.description, |d, desc| {
                        d.child(paragraph(desc, type_size::SMALL, p.muted))
                    }),
            )
            .when_some(self.trailing, |d, el| d.child(row().flex_none().child(el)))
    }
}
