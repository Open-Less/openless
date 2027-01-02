use super::*;
use crate::{Illustration, std::vec};
use gpui::{BoxShadow, point};

impl Style {
    /// Page miniatures share a quiet slate accent and follow the active surface.
    /// They are a single decorative image, with no nested tab stops.
    pub(super) fn illustration(&self, art: Illustration) -> AnyElement {
        use Illustration::*;
        let accent = if self.dark { 0x9aa4b8 } else { 0x7a869d };
        let p = self.p;
        let slot = color(p.muted).opacity(if self.dark { 0.16 } else { 0.14 });
        let body = color(p.muted).opacity(if self.dark { 0.30 } else { 0.28 });
        let head = color(p.muted).opacity(if self.dark { 0.54 } else { 0.52 });
        let strong = if self.dark { 0x3f3f46 } else { 0xd4d4d8 };
        let d = |n| self.dp(n);
        let rect = |w, h, r| div().flex().flex_none().w(d(w)).h(d(h)).rounded(d(r));
        let rule = |w, h, ink: Hsla| rect(w, h, h / 2.).bg(ink);
        let icon = |name: &str, n, ink| {
            gpui::svg()
                .path(format!("icons/{name}.svg"))
                .size(d(n))
                .text_color(rgb(ink))
        };
        let dot = |glyph: &str, side| {
            rect(side, side, side / 2.)
                .items_center()
                .justify_center()
                .bg(rgb(accent))
                .child(icon(glyph, side / 2., 0xffffff))
        };
        let panel = |w, h, r| {
            rect(w, h, r)
                .relative()
                .bg(rgb(p.background))
                .border_1()
                .border_color(rgb(p.line))
                .shadow(vec![BoxShadow {
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                    color: black().opacity(if self.dark { 0.24 } else { 0.06 }),
                }])
        };
        let card = || panel(92., 62., 10.).flex_col().gap(d(6.));
        let scene = match art {
            NoResults => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(d(5.))
                .child(
                    panel(66., 18., 6.)
                        .items_center()
                        .px(d(6.))
                        .gap(d(5.))
                        .border_color(rgb(strong))
                        .child(icon("search", 9., accent))
                        .child(rule(26., 3.5, head)),
                )
                .child(
                    rect(58., 20., 6.)
                        .flex_col()
                        .justify_center()
                        .px(d(7.))
                        .gap(d(3.5))
                        .bg(slot)
                        .border_1()
                        .border_color(rgb(p.line))
                        .child(rule(24., 3., body))
                        .child(rule(14., 2.5, slot)),
                ),
            HistoryList => {
                let entry = |title, width| {
                    div()
                        .flex()
                        .flex_none()
                        .flex_col()
                        .gap(d(3.))
                        .pb(d(5.))
                        .border_b_1()
                        .border_color(color(p.line).opacity(0.7))
                        .child(rule(title, 4.5, head))
                        .child(rule(width, 3.5, body))
                };
                card()
                    .p(d(8.))
                    .child(entry(44., 28.))
                    .child(entry(50., 32.))
                    .child(rule(34., 3.5, body))
                    .child(dot("mic", 20.).absolute().bottom(d(7.)).right(d(7.)))
            }
            HistoryDetail => panel(92., 62., 10.)
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .p(d(6.))
                        .w(d(28.))
                        .gap(d(5.))
                        .border_r_1()
                        .border_color(rgb(p.line))
                        .child(rule(16., 4., head))
                        .child(rule(12., 3., body))
                        .child(rule(15., 3.5, body))
                        .child(rule(11., 3., slot)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(d(5.))
                        .p(d(7.))
                        .child(rule(36., 4.5, head))
                        .child(rule(44., 3.5, body))
                        .child(rule(34., 3.5, body))
                        .child(
                            div()
                                .mt_auto()
                                .h(d(14.))
                                .rounded(d(5.))
                                .bg(slot)
                                .border_1()
                                .border_color(rgb(p.line)),
                        ),
                ),
            VocabGrid => {
                let tile = |a, b| {
                    panel(43., 28., 9.)
                        .flex_col()
                        .p(d(6.))
                        .gap(d(4.))
                        .child(rule(a, 4., head))
                        .child(rule(b, 3., body))
                };
                let add = rect(43., 28., 9.)
                    .items_center()
                    .justify_center()
                    .bg(slot)
                    .border_1()
                    .border_color(color(accent).opacity(0.65))
                    .child(dot("plus", 16.));
                div()
                    .flex()
                    .flex_col()
                    .gap(d(6.))
                    .child(
                        div()
                            .flex()
                            .gap(d(6.))
                            .child(tile(22., 14.))
                            .child(tile(20., 12.)),
                    )
                    .child(div().flex().gap(d(6.)).child(tile(24., 16.)).child(add))
            }
            LocalModels => card()
                .p(d(9.))
                .child(rule(40., 4.5, head))
                .child(rule(52., 3.5, body))
                .child(
                    div()
                        .mt_auto()
                        .flex()
                        .h(d(20.))
                        .items_center()
                        .px(d(7.))
                        .rounded(d(6.))
                        .bg(slot)
                        .border_1()
                        .border_color(rgb(p.line))
                        .child(rule(30., 3.5, body)),
                )
                .child(dot("download", 20.).absolute().right(d(8.)).top(d(8.))),
            LockedPacks => card()
                .p(d(9.))
                .child(rule(38., 4.5, head))
                .child(rule(50., 3.5, body))
                .child(
                    rect(46., 16., 6.)
                        .mt_auto()
                        .bg(slot)
                        .border_1()
                        .border_color(rgb(p.line)),
                )
                .child(
                    rect(22., 22., 11.)
                        .absolute()
                        .bottom(d(8.))
                        .right(d(8.))
                        .items_center()
                        .justify_center()
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(strong))
                        .child(icon("lock", 11., p.muted)),
                ),
        };
        let (width, height) = if art == NoResults {
            (80., 60.)
        } else {
            (120., 90.)
        };
        rect(width, height, 0.)
            .items_center()
            .justify_center()
            .child(scene)
            .into_any_element()
    }
}
