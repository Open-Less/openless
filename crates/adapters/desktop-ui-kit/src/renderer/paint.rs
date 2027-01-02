use super::{
    gpui::{
        Animation, AnimationExt, AnyElement, Div, FontWeight, Hsla, Stateful, black, canvas,
        pulsating_between, px, relative, rgb, transparent_black,
    },
    *,
};
use crate::{
    Button, Palette, Tone,
    std::{format, time::Duration},
};

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

struct Style {
    p: Palette,
    dark: bool,
    animated: bool,
    scale: crate::Scale,
}

impl Style {
    fn dp(&self, value: f32) -> gpui::Pixels {
        px(self.scale.points(value))
    }

    fn colors(&self, tone: Tone) -> (Hsla, Hsla) {
        let p = self.p;
        let subtle = color(p.subtle).opacity(if self.dark { 0.16 } else { 1. });
        let tint = |hex, day, night| {
            color(p.card).blend(color(hex).opacity(if self.dark { night } else { day }))
        };
        match tone {
            Tone::Neutral => (color(p.text), color(p.surface)),
            Tone::Accent => (color(p.blue), color(p.card).blend(subtle)),
            Tone::Warning => (color(p.warning), color(p.warning_fill)),
            Tone::Danger => (color(p.danger), tint(p.red, 0.10, 0.18)),
            Tone::Success => (color(p.green), tint(p.green, 0.12, 0.16)),
            Tone::Muted => (color(p.muted), color(p.background)),
        }
    }

    fn button(&self, variant: Button, enabled: bool) -> (Hsla, Hsla, Hsla) {
        let p = self.p;
        let none = transparent_black();
        if !enabled {
            return (color(p.disabled_text), color(p.disabled), none);
        }
        match variant {
            Button::Primary => (color(p.background), color(p.ink), none),
            Button::Secondary => (color(p.text), color(p.button), color(p.button_border)),
            Button::Ghost => (color(p.text), none, none),
            Button::Destructive => {
                let (fg, bg) = self.colors(Tone::Danger);
                (fg, bg, fg.opacity(0.24))
            }
            Button::Subtle => (
                color(p.blue),
                color(p.subtle).opacity(if self.dark { 0.16 } else { 1. }),
                none,
            ),
        }
    }

    fn animate(&self, id: Id, ms: u64, element: impl IntoElement + 'static) -> AnyElement {
        if !self.animated {
            return element.into_any_element();
        }
        element
            .into_any_element()
            .with_animation(
                ("fade", id),
                Animation::new(Duration::from_millis(ms)),
                |el, t| div().opacity(t).child(el).into_any_element(),
            )
            .into_any_element()
    }

    fn panel(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(self.dp(tokens::SPACE[1]))
            .p(self.dp(tokens::SPACE[1]))
            .bg(rgb(self.p.popup))
            .rounded(self.dp(tokens::RADIUS[3]))
            .shadow_lg()
            .border_1()
            .border_color(color(self.p.ink).opacity(if self.dark { 0.10 } else { 0.075 }))
    }
}

impl Surface {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scene = &self.ui.scene;
        let style = Style {
            p: scene.theme.palette(),
            dark: scene.theme == Theme::Dark,
            scale: scene.scale,
            animated: !scene.reduce_motion,
        };
        let panel = scene.dialog.is_some();
        let base = if self.overlay {
            transparent_black()
        } else {
            color(style.p.background).opacity(if cfg!(target_os = "macos") { 0.9 } else { 1. })
        };
        window.set_rem_size(style.dp(16.));
        let body = div()
            .id("body")
            .size_full()
            .overflow_y_scroll()
            .when(!self.overlay, |el| el.p(style.dp(tokens::SPACE[5])))
            .child(self.stack(&scene.body, !panel, &style, cx));
        let mut root = div()
            .relative()
            .size_full()
            .font_family(tokens::SYSTEM_FONT)
            .text_size(style.dp(tokens::TYPE[3]))
            .text_color(rgb(style.p.text))
            .bg(base)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key_down))
            .child(body);
        if let Some(dialog) = &scene.dialog {
            let id = dialog.id;
            let dialog_body = style
                .panel()
                .id(("dialog", id))
                .max_w(style.dp(480.))
                .w_full()
                .max_h(relative(0.9))
                .overflow_y_scroll()
                .occlude()
                .rounded(style.dp(tokens::RADIUS[7]))
                .p(style.dp(tokens::SPACE[4]))
                .gap(style.dp(tokens::SPACE[3]))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(style.dp(tokens::TYPE[5]))
                                .child(dialog.title.clone()),
                        )
                        .child(
                            div()
                                .id(("close", id))
                                .cursor_pointer()
                                .rounded(style.dp(8.))
                                .px(style.dp(8.))
                                .child("×")
                                .hover(|el| el.bg(rgb(style.p.hover)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send(Input::Key(Key::Escape), window, cx)
                                })),
                        ),
                )
                .child(self.stack(&dialog.body, true, &style, cx));
            let backdrop = div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(black().opacity(if style.dark { 0.42 } else { 0.16 }))
                .child(
                    canvas(
                        |_, _, _| (),
                        |bounds, _, window, _| window.blur_backdrop(bounds, px(4.)),
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(style.animate(id, tokens::PANEL_MS, dialog_body));
            root = root.child(backdrop);
        }
        root.into_any_element()
    }

    fn stack(&self, items: &[Control], active: bool, s: &Style, cx: &mut Context<Self>) -> Div {
        let mut out = div()
            .flex()
            .flex_col()
            .items_start()
            .w_full()
            .gap(s.dp(tokens::SPACE[1]));
        for c in items {
            let id = c.id;
            let enabled = active && c.enabled;
            let p = s.p;
            let label = c.label.clone();
            let focused = self.ui.focused() == Some(id);
            let ring = color(p.accent).opacity(if s.dark { 0.55 } else { 0.45 });
            let control = match &c.kind {
                Kind::TextInput { .. } | Kind::Dropdown { .. } => {
                    let mut field = div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(s.dp(4.))
                        .text_size(s.dp(tokens::TYPE[2]))
                        .child(label)
                        .child(self.field(id, enabled, cx));
                    if let Some((_, highlight)) = self.ui.search(id) {
                        let mut list = s
                            .panel()
                            .id(("choices", id))
                            .track_scroll(&self.menu_scroll)
                            .max_h(s.dp(240.))
                            .w_full()
                            .overflow_y_scroll();
                        for (row, (index, text)) in self.ui.options().into_iter().enumerate() {
                            list = list.child(
                                div()
                                    .id(("option", index))
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .px(s.dp(12.))
                                    .py(s.dp(8.))
                                    .rounded(s.dp(8.))
                                    .when(row == highlight, |el| el.bg(rgb(p.active)))
                                    .hover(move |el| el.bg(rgb(p.hover)))
                                    .child(text.to_owned())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.send(Input::Choose(id, index), window, cx)
                                    })),
                            );
                        }
                        field = field.child(s.animate(id, tokens::MENU_MS, list));
                    }
                    field.into_any_element()
                }
                Kind::Tag(tone) => {
                    let (ink, fill) = s.colors(*tone);
                    div()
                        .rounded(s.dp(8.))
                        .bg(fill)
                        .text_color(ink)
                        .text_size(s.dp(12.))
                        .px(s.dp(8.))
                        .py(s.dp(4.))
                        .child(label)
                        .into_any_element()
                }
                Kind::Skeleton => {
                    let block = div()
                        .h(s.dp(16.))
                        .w_full()
                        .rounded(s.dp(8.))
                        .bg(rgb(p.line));
                    if s.animated {
                        block
                            .with_animation(
                                ("skeleton", id),
                                Animation::new(Duration::from_millis(1200))
                                    .repeat()
                                    .with_easing(pulsating_between(0.45, 1.)),
                                |el, t| el.opacity(t),
                            )
                            .into_any_element()
                    } else {
                        block.into_any_element()
                    }
                }
                Kind::Empty(detail) => div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .items_center()
                    .p(s.dp(32.))
                    .gap(s.dp(8.))
                    .child(
                        div()
                            .text_size(s.dp(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.ink))
                            .child(label),
                    )
                    .child(div().text_color(rgb(p.muted)).child(detail.clone()))
                    .into_any_element(),
                _ => {
                    let variant = if let Kind::Button(variant) = c.kind {
                        variant
                    } else {
                        Button::Ghost
                    };
                    let (ink, fill, border) = s.button(variant, c.enabled);
                    let mut row = div()
                        .id(("action", id))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(s.dp(6.))
                        .h(s.dp(tokens::CONTROL_HEIGHT))
                        .px(s.dp(14.))
                        .flex_shrink_0()
                        .border_1()
                        .border_color(if focused { ring } else { border })
                        .rounded(s.dp(tokens::RADIUS_MD))
                        .text_size(s.dp(tokens::TYPE[2]))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(fill)
                        .text_color(ink);
                    if enabled {
                        row = row
                            .cursor_pointer()
                            .hover(move |el| match variant {
                                Button::Primary => el.opacity(0.86),
                                Button::Secondary | Button::Ghost => {
                                    el.bg(rgb(p.hover)).text_color(rgb(p.ink))
                                }
                                _ => el.opacity(0.84),
                            })
                            .active(move |el| {
                                if matches!(variant, Button::Primary) {
                                    el.opacity(0.68)
                                } else {
                                    el.bg(rgb(p.active))
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.send(Input::Press(id), window, cx)
                            }));
                    } else if !c.enabled {
                        row = row.cursor_not_allowed();
                    }
                    match &c.kind {
                        Kind::Row(detail) => row
                            .h(s.dp(tokens::HEIGHT[3]))
                            .w_full()
                            .justify_between()
                            .child(label)
                            .child(
                                div()
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(detail.clone()),
                            )
                            .into_any_element(),
                        Kind::Section { expanded, .. } => row
                            .w_full()
                            .justify_between()
                            .child(label)
                            .child(if *expanded { "⌄" } else { "›" })
                            .into_any_element(),
                        Kind::Toast(tone) => {
                            let (fg, bg) = s.colors(*tone);
                            s.animate(
                                id,
                                tokens::PANEL_MS,
                                row.bg(bg)
                                    .text_color(fg)
                                    .shadow_md()
                                    .child(label)
                                    .child("×"),
                            )
                        }
                        Kind::Playback {
                            playing,
                            position_ms,
                            duration_ms,
                        } => playback(row, s, label, *playing, *position_ms, *duration_ms),
                        _ => row.child(label).into_any_element(),
                    }
                }
            };
            out = out.child(control);
            if let Kind::Section {
                expanded: true,
                children,
            } = &c.kind
            {
                out = out.child(
                    div()
                        .pl(s.dp(tokens::SPACE[3]))
                        .w_full()
                        .child(self.stack(children, enabled, s, cx)),
                );
            }
        }
        out
    }
}

fn playback(
    row: Stateful<Div>,
    s: &Style,
    label: String,
    playing: bool,
    position: u64,
    duration: u64,
) -> AnyElement {
    let time = |ms: u64| format!("{}:{:02}", ms / 60000, (ms / 1000) % 60);
    let progress = position.min(duration) as f32 / duration.max(1) as f32;
    row.w_full()
        .h(s.dp(tokens::HEIGHT[3]))
        .child(if playing { "Ⅱ" } else { "▶" })
        .child(label)
        .child(
            div()
                .flex_1()
                .h(s.dp(4.))
                .rounded(s.dp(4.))
                .bg(rgb(s.p.line))
                .child(
                    div()
                        .h_full()
                        .w(relative(progress))
                        .rounded(s.dp(4.))
                        .bg(rgb(s.p.accent)),
                ),
        )
        .child(format!("{} / {}", time(position), time(duration)))
        .into_any_element()
}
