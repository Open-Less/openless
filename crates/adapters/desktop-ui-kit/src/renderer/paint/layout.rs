extern crate openless_facade;
use super::*;
use crate::{Align, Justify, TextStyle, Weight};
use openless_facade::assist::Change;

impl Style {
    pub(super) fn frame(&self, id: Id, axis: Axis, l: Layout) -> Stateful<Div> {
        let [top, right, bottom, left] = l.padding;
        let frame = div()
            .id(("layout", id))
            .relative()
            .when(l.visibility_input, |el| el.child(self.visible.watch(id)))
            .flex()
            .pt(self.dp(top))
            .pr(self.dp(right))
            .pb(self.dp(bottom))
            .pl(self.dp(left))
            .gap(self.dp(l.gap))
            .rounded(self.dp(l.radius))
            .opacity(l.opacity.clamp(0., 1.))
            .when(axis != Axis::Row, |el| el.flex_col())
            .when(l.grow, |el| el.flex_1().min_w_0().min_h_0())
            .when(!l.grow && !l.scroll, |el| el.flex_shrink_0())
            .when(l.clip, |el| el.overflow_hidden())
            .when_some(l.width_fraction, |el, w| el.w(relative(w)))
            .when_some(l.height_fraction, |el, h| el.h(relative(h)))
            .when_some(l.position, |el, [top, right, bottom, left]| {
                el.absolute()
                    .when_some(top, |el, x| el.top(self.dp(x)))
                    .when_some(right, |el, x| el.right(self.dp(x)))
                    .when_some(bottom, |el, x| el.bottom(self.dp(x)))
                    .when_some(left, |el, x| el.left(self.dp(x)))
            })
            .when_some(l.hover_group, |el, g| el.group(format!("show-{g}")))
            .when_some(l.show_on_hover, |el, g| {
                el.opacity(0.)
                    .group_hover(format!("show-{g}"), |s| s.opacity(1.))
            })
            .when(l.wrap, |el| el.flex_wrap())
            .when(l.scroll, |el| el.overflow_y_scroll())
            .when(l.scroll_x, |el| el.overflow_x_scroll())
            .when(l.occlude, |el| el.occlude())
            .when_some(l.width, |el, w| el.w(self.dp(w)))
            .when_some(l.height, |el, h| el.h(self.dp(h)))
            .when_some(l.min_width, |el, w| el.min_w(self.dp(w)))
            .when_some(l.max_width, |el, w| el.max_w(self.dp(w)))
            .when_some(l.min_height, |el, h| el.min_h(self.dp(h)))
            .when_some(l.max_height, |el, h| el.max_h(self.dp(h)))
            .when_some(l.background, |el, bg| {
                el.bg(color(bg).opacity(l.fill_opacity))
            })
            .when(l.border || l.border_color.is_some(), |el| {
                el.border_1()
                    .border_color(l.border_color.map(color).unwrap_or_else(|| self.hairline()))
            })
            .when(l.shadow, |el| el.shadow_md());
        let frame = match l.align {
            Align::Stretch => frame,
            Align::Start => frame.items_start(),
            Align::Center => frame.items_center(),
            Align::End => frame.items_end(),
        };
        match l.justify {
            Justify::Start => frame.justify_start(),
            Justify::Center => frame.justify_center(),
            Justify::End => frame.justify_end(),
            Justify::Between => frame.justify_between(),
        }
    }

    pub(super) fn text(
        &self,
        id: Id,
        label: String,
        style: TextStyle,
        window: &mut Window,
        cx: &mut Context<Surface>,
    ) -> AnyElement {
        let weight = match style.weight {
            Weight::Regular => FontWeight::NORMAL,
            Weight::Medium => FontWeight::MEDIUM,
            Weight::Semibold => FontWeight::SEMIBOLD,
            Weight::Bold => FontWeight::BOLD,
        };
        let numeric = style.tabular || style.odometer;
        let family = if style.mono {
            self.fonts.code
        } else if numeric {
            self.fonts.numbers
        } else if style.size >= 18. {
            self.fonts.title
        } else {
            self.fonts.body
        };
        let multi_line = style.clamp_lines.is_some_and(|lines| lines > 1);
        let truncate = style.truncate && !multi_line;
        let intrinsic = style.nowrap && !multi_line && !truncate;
        let node = div()
            .when_else(
                intrinsic,
                |el| el.flex().whitespace_nowrap().flex_shrink_0(),
                |el| el.block().min_w_0(),
            )
            .font_family(family)
            .line_height(
                self.dp(style
                    .line_height
                    .unwrap_or(style.size * if style.selectable { 1.55 } else { 1.45 })),
            )
            .when(numeric, typefaces::tabular)
            .when(style.align == crate::TextAlign::Center, |el| {
                el.text_center()
            })
            .when(style.align == crate::TextAlign::Right, |el| el.text_right())
            .when_some(style.clamp_lines, |el, n| el.line_clamp(n).text_ellipsis())
            .when(!truncate && !intrinsic, |el| {
                el.whitespace_normal().text_wrap_pretty()
            })
            .text_size(self.dp(style.size))
            .text_color(rgb(style.color.unwrap_or(self.p.text)))
            .font_weight(weight)
            .when(truncate, |el| el.truncate());
        if style.odometer && self.animated && !style.selectable {
            return self.numbers.render(id, label, node, style, window);
        }
        if style.selectable {
            // The rich-text selection engine must receive literal transcript content.
            let mut escaped = String::with_capacity(label.len());
            for line in label.split('\n') {
                escaped.push_str("<p>");
                if line.is_empty() {
                    escaped.push('\u{a0}');
                } else {
                    escaped.push_str(
                        &line
                            .replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;"),
                    );
                }
                escaped.push_str("</p>");
            }
            node.child(
                gpui_component::text::TextView::html(("literal", id), escaped, window, cx)
                    .style(
                        gpui_component::text::TextViewStyle::default()
                            .paragraph_gap(gpui::rems(0.)),
                    )
                    .selectable(true),
            )
            .into_any_element()
        } else {
            node.child(label).into_any_element()
        }
    }

    pub(super) fn image(
        &self,
        key: &str,
        tint: Option<u32>,
        transform: gpui::Transformation,
    ) -> AnyElement {
        if key == "app/logo.png" {
            return gpui::img(assets::logo()).size_full().into_any_element();
        }
        if key.ends_with(".svg") || !key.contains('.') {
            gpui::svg()
                .path(key.to_owned())
                .with_transformation(transform)
                .size_full()
                .text_color(rgb(tint.unwrap_or(self.p.text)))
                .into_any_element()
        } else {
            let asset = gpui::Resource::Embedded(key.to_owned().into());
            gpui::img(gpui::ImageSource::Resource(asset))
                .size_full()
                .into_any_element()
        }
    }

    pub(super) fn diff(&self, parts: &[Change]) -> AnyElement {
        let mut text = String::new();
        let mut highlights = Vec::new();
        for part in parts {
            let start = text.len();
            let (value, tone) = match part {
                Change::Unchanged(value) => (value, None),
                Change::Inserted(value) => (value, Some(Tone::Success)),
                Change::Removed(value) => (value, Some(Tone::Danger)),
            };
            text.push_str(value);
            if let Some(tone) = tone
                && start != text.len()
            {
                let (color, background) = self.colors(tone);
                highlights.push((
                    start..text.len(),
                    gpui::HighlightStyle {
                        color: Some(color),
                        background_color: Some(background),
                        strikethrough: matches!(tone, Tone::Danger).then_some(
                            gpui::StrikethroughStyle {
                                thickness: self.dp(1.),
                                color: Some(color),
                            },
                        ),
                        ..Default::default()
                    },
                ));
            }
        }
        gpui::StyledText::new(text)
            .with_highlights(highlights)
            .into_any_element()
    }

    pub(super) fn bars(&self, items: &[u16], meter: bool) -> AnyElement {
        let mut frame = div()
            .flex()
            .size_full()
            .min_h(self.dp(16.))
            .gap(self.dp(if meter { 2. } else { 4. }));
        frame = if meter {
            frame.items_center()
        } else {
            frame.items_end()
        };
        for value in items {
            let intensity = f32::from((*value).min(1000)) / 1000.;
            frame = frame.child(
                div()
                    .flex_1()
                    .h(relative(intensity))
                    .min_h(self.dp(if meter { 3. } else { 1. }))
                    .rounded(self.dp(if meter { 2. } else { 4. }))
                    .bg(rgb(if meter { self.p.ink } else { self.p.accent })),
            );
        }
        frame.into_any_element()
    }

    pub(super) fn checkbox(&self, on: bool) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(self.dp(15.))
            .rounded(self.dp(4.))
            .border_1()
            .border_color(rgb(if on { self.p.accent } else { self.p.muted }))
            .when(on, |el| {
                el.bg(rgb(self.p.accent)).child(
                    gpui::svg()
                        .path("icons/check.svg")
                        .size(self.dp(12.))
                        .text_color(rgb(0xffffff)),
                )
            })
    }
    pub(super) fn toggle(&self, on: bool) -> Div {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .w(self.dp(34.))
            .h(self.dp(20.))
            .p(self.dp(2.))
            .bg(rgb(if on { self.p.accent } else { self.p.active }))
            .rounded(self.dp(10.))
            .when(on, |el| el.justify_end())
            .child(
                div()
                    .size(self.dp(16.))
                    .rounded(self.dp(8.))
                    .bg(rgb(0xffffff))
                    .shadow_sm(),
            )
    }
}
