use crate::widgets::{Palette, col, dp, duotone, icon, row};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wireframe {
    HistoryList,
    HistoryDetail,
    VocabGrid,
    LocalModels,
    LockedPacks,
    NoResults,
}

fn card_shadow(dark: bool) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: black().opacity(if dark { 0.24 } else { 0.06 }),
        offset: point(px(0.), px(2.)),
        blur_radius: px(3.),
        spread_radius: px(0.),
    }]
}

fn bar(color: Hsla, w: f32, h: f32) -> Div {
    div()
        .w(dp(w))
        .h(dp(h))
        .rounded(dp(h * 0.5))
        .bg(color)
        .flex_shrink_0()
}

fn slot(p: Palette) -> Hsla {
    p.muted.opacity(if p.dark { 0.16 } else { 0.14 })
}

fn body_bar(p: Palette) -> Hsla {
    p.muted.opacity(if p.dark { 0.30 } else { 0.28 })
}

fn title_bar(p: Palette) -> Hsla {
    p.muted.opacity(if p.dark { 0.54 } else { 0.52 })
}

/// Decorative miniature wireframe matching the target screen's structure.
/// Rendered directly from `Palette` tokens so light and dark modes stay crisp
/// with zero shadow halo and zero accessibility noise.
pub fn wireframe(kind: Wireframe, p: Palette) -> Div {
    let accent = p.empty_accent();
    let s_slot = slot(p);
    let s_body = body_bar(p);
    let s_title = title_bar(p);
    let shadow = card_shadow(p.dark);

    match kind {
        Wireframe::NoResults => {
            // 80 x 60 compact search scene with 6dp clear margin
            col()
                .w(dp(80.))
                .h(dp(60.))
                .items_center()
                .justify_center()
                .gap(dp(5.))
                .flex_shrink_0()
                .child(
                    row()
                        .w(dp(66.))
                        .h(dp(18.))
                        .px(dp(6.))
                        .gap(dp(5.))
                        .rounded(dp(6.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line_strong())
                        .shadow(shadow)
                        .child(icon("search", 9., accent))
                        .child(bar(s_title, 26., 3.5)),
                )
                .child(
                    col()
                        .w(dp(58.))
                        .h(dp(20.))
                        .px(dp(7.))
                        .justify_center()
                        .gap(dp(3.5))
                        .rounded(dp(6.))
                        .bg(s_slot)
                        .border_1()
                        .border_color(p.line)
                        .child(bar(s_body, 24., 3.))
                        .child(bar(s_slot.opacity(1.8), 14., 2.5)),
                )
        }
        Wireframe::HistoryList => {
            // 120 x 90 with >= 14dp margin around a 92 x 62 card
            div()
                .w(dp(120.))
                .h(dp(90.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    col()
                        .relative()
                        .w(dp(92.))
                        .h(dp(62.))
                        .p(dp(8.))
                        .gap(dp(6.))
                        .rounded(dp(10.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line)
                        .shadow(shadow)
                        .child(
                            col()
                                .gap(dp(3.))
                                .pb(dp(5.))
                                .border_b_1()
                                .border_color(p.line.opacity(0.7))
                                .child(bar(s_title, 44., 4.5))
                                .child(bar(s_body, 28., 3.5)),
                        )
                        .child(
                            col()
                                .gap(dp(3.))
                                .pb(dp(5.))
                                .border_b_1()
                                .border_color(p.line.opacity(0.7))
                                .child(bar(s_title, 50., 4.5))
                                .child(bar(s_body, 32., 3.5)),
                        )
                        .child(bar(s_body, 34., 3.5))
                        .child(
                            row()
                                .absolute()
                                .right(dp(7.))
                                .bottom(dp(7.))
                                .size(dp(20.))
                                .rounded_full()
                                .bg(accent)
                                .justify_center()
                                .child(icon("mic", 10., white())),
                        ),
                )
        }
        Wireframe::HistoryDetail => {
            // 120 x 90 split-pane scene (no accent: passive selection state)
            div()
                .w(dp(120.))
                .h(dp(90.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    row()
                        .w(dp(92.))
                        .h(dp(62.))
                        .rounded(dp(10.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line)
                        .shadow(shadow)
                        .overflow_hidden()
                        .child(
                            col()
                                .w(dp(28.))
                                .h_full()
                                .p(dp(6.))
                                .gap(dp(5.))
                                .border_r_1()
                                .border_color(p.line)
                                .child(bar(s_title, 16., 4.))
                                .child(bar(s_body, 12., 3.))
                                .child(bar(s_body, 15., 3.5))
                                .child(bar(s_slot.opacity(1.8), 11., 3.)),
                        )
                        .child(
                            col()
                                .flex_1()
                                .h_full()
                                .p(dp(7.))
                                .gap(dp(5.))
                                .child(bar(s_title, 36., 4.5))
                                .child(bar(s_body, 44., 3.5))
                                .child(bar(s_body, 34., 3.5))
                                .child(
                                    div()
                                        .w_full()
                                        .h(dp(14.))
                                        .mt_auto()
                                        .rounded(dp(5.))
                                        .bg(s_slot)
                                        .border_1()
                                        .border_color(p.line),
                                ),
                        ),
                )
        }
        Wireframe::VocabGrid => {
            // 120 x 90 2x2 word card grid with 1 quiet-accent add tile
            let tile = |w1: f32, w2: f32| {
                col()
                    .w(dp(43.))
                    .h(dp(28.))
                    .p(dp(6.))
                    .justify_center()
                    .gap(dp(4.))
                    .rounded(dp(9.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line)
                    .shadow(card_shadow(p.dark))
                    .child(bar(s_title, w1, 4.))
                    .child(bar(s_body, w2, 3.))
            };
            div()
                .w(dp(120.))
                .h(dp(90.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    col()
                        .gap(dp(6.))
                        .child(row().gap(dp(6.)).child(tile(22., 14.)).child(tile(20., 12.)))
                        .child(
                            row()
                                .gap(dp(6.))
                                .child(tile(24., 16.))
                                .child(
                                    row()
                                        .w(dp(43.))
                                        .h(dp(28.))
                                        .rounded(dp(9.))
                                        .bg(s_slot)
                                        .border_1()
                                        .border_color(accent.opacity(0.65))
                                        .justify_center()
                                        .child(
                                            row()
                                                .size(dp(16.))
                                                .rounded_full()
                                                .bg(accent)
                                                .justify_center()
                                                .child(icon("plus", 9., white())),
                                        ),
                                ),
                        ),
                )
        }
        Wireframe::LocalModels => {
            // 120 x 90 model package card + quiet-accent download button
            div()
                .w(dp(120.))
                .h(dp(90.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    col()
                        .relative()
                        .w(dp(92.))
                        .h(dp(62.))
                        .p(dp(9.))
                        .gap(dp(6.))
                        .rounded(dp(10.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line)
                        .shadow(shadow)
                        .child(bar(s_title, 40., 4.5))
                        .child(bar(s_body, 52., 3.5))
                        .child(
                            row()
                                .w_full()
                                .h(dp(20.))
                                .mt_auto()
                                .px(dp(7.))
                                .rounded(dp(6.))
                                .bg(s_slot)
                                .border_1()
                                .border_color(p.line)
                                .child(bar(s_body, 30., 3.5)),
                        )
                        .child(
                            row()
                                .absolute()
                                .right(dp(8.))
                                .top(dp(8.))
                                .size(dp(20.))
                                .rounded_full()
                                .bg(accent)
                                .justify_center()
                                .child(icon("download", 10., white())),
                        ),
                )
        }
        Wireframe::LockedPacks => {
            // 120 x 90 gated content behind a neutral lock (NO accent color)
            div()
                .w(dp(120.))
                .h(dp(90.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    col()
                        .relative()
                        .w(dp(92.))
                        .h(dp(62.))
                        .p(dp(9.))
                        .gap(dp(6.))
                        .rounded(dp(10.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line)
                        .shadow(shadow)
                        .child(bar(s_title, 38., 4.5))
                        .child(bar(s_body, 50., 3.5))
                        .child(
                            div()
                                .w(dp(46.))
                                .h(dp(16.))
                                .mt_auto()
                                .rounded(dp(6.))
                                .bg(s_slot)
                                .border_1()
                                .border_color(p.line),
                        )
                        .child(
                            row()
                                .absolute()
                                .right(dp(8.))
                                .bottom(dp(8.))
                                .size(dp(22.))
                                .rounded_full()
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.line_strong())
                                .justify_center()
                                .child(icon("lock", 11., p.muted)),
                        ),
                )
        }
    }
}

/// Renders a two-tone Kubai SVG icon (never animating on its own and never
/// shifting layout on hover).
pub fn duotone_picture(name: &'static str, size: f32, color: Hsla) -> Div {
    let icon_el = duotone(name, size, color);
    row().justify_center().size(dp(size)).child(icon_el)
}
