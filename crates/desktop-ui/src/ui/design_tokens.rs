use super::{Palette, radius};
use crate::widgets::{col, dp};
use gpui::{BoxShadow, Div, Hsla, Styled, black, div, point, px, rgb};

/// Layout distances in design points. Hairlines and scroll thumbs stay in
/// logical pixels independently of the user's text scale.
pub mod space {
    pub const INSET: f32 = 4.;
    pub const ITEM: f32 = 8.;
    pub const CONTROL: f32 = 12.;
    pub const GROUP: f32 = 16.;
    pub const SECTION: f32 = 24.;
}

pub mod type_size {
    pub const CAPTION: f32 = 11.;
    pub const SMALL: f32 = 12.;
    pub const CONTROL: f32 = 13.;
    pub const BODY: f32 = 14.;
    pub const NAVIGATION: f32 = 15.;
    pub const HEADING: f32 = 18.;
    pub const TITLE: f32 = 26.;
}

impl Palette {
    pub fn amber_fg(self) -> Hsla {
        rgb(if self.dark { 0xfbbf24 } else { 0x9a4d00 }).into()
    }

    pub fn amber_bg(self) -> Hsla {
        rgb(if self.dark { 0x483e27 } else { 0xf4e9dc }).into()
    }

    pub(crate) fn secondary_fill(self) -> Hsla {
        rgb(if self.dark { 0x2c2c30 } else { 0xffffff }).into()
    }

    pub(crate) fn secondary_border(self) -> Hsla {
        rgb(if self.dark { 0x3a3a3f } else { 0xe4e4e7 }).into()
    }

    pub(crate) fn disabled_fill(self) -> Hsla {
        rgb(if self.dark { 0x2c2c30 } else { 0xe4e4e7 }).into()
    }

    pub(crate) fn disabled_text(self) -> Hsla {
        rgb(if self.dark { 0x9a9aa4 } else { 0x62626b }).into()
    }

    pub(crate) fn apply_input_theme(self, theme: &mut gpui_component::Theme) {
        if self.dark {
            theme.background = rgb(0x18181b).into();
            theme.input = rgb(0x323236).into();
            theme.muted_foreground = rgb(0x94949e).into();
        }
    }

    /// Prefer a gap. Use this between closely related rows that need a rule.
    pub fn divider(self) -> Div {
        div().w_full().h(px(1.)).flex_shrink_0().bg(self.hairline())
    }

    pub fn hairline(self) -> Hsla {
        self.ink.opacity(if self.dark { 0.10 } else { 0.075 })
    }

    /// One fill for the entire group. Individual rows need no additional box.
    pub fn tinted_group(self) -> Div {
        col()
            .rounded(radius::card())
            .bg(self.card)
            .p(dp(space::GROUP))
    }

    pub fn popup_background(self) -> Hsla {
        rgb(if self.dark { 0x252529 } else { 0xfcfcfd }).into()
    }

    /// Single low shadow for hints and background items in a stack.
    pub fn hint_shadow(self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: black().opacity(if self.dark { 0.24 } else { 0.08 }),
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
        }]
    }

    /// Shared elevation for menus, confirmations, dialogs and foreground feedback.
    pub fn popup_shadow(self) -> Vec<BoxShadow> {
        let shade = |day, night| black().opacity(if self.dark { night } else { day });
        vec![
            BoxShadow {
                color: shade(0.16, 0.42),
                offset: point(px(0.), px(12.)),
                blur_radius: px(28.),
                spread_radius: px(-8.),
            },
            BoxShadow {
                color: shade(0.06, 0.20),
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            },
        ]
    }

    pub fn popup(self) -> Div {
        col()
            .rounded(radius::lg())
            .bg(self.popup_background())
            .border_1()
            .border_color(self.hairline())
            .shadow(self.popup_shadow())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::contrast_ratio;
    use gpui::{DefiniteLength, Length};

    #[test]
    fn small_status_and_control_text_meets_contrast_targets() {
        for dark in [false, true] {
            let p = Palette::new(dark);
            for (name, fg, bg, min) in [
                ("success / card", p.green, p.card, 6.15),
                (
                    "success / tint",
                    p.green,
                    p.card.blend(p.green.opacity(0.12)),
                    4.5,
                ),
                ("warning", p.amber_fg(), p.amber_bg(), 5.1),
                ("disabled", p.disabled_text(), p.disabled_fill(), 4.5),
                ("secondary", p.text, p.secondary_fill(), 4.5),
                ("sidebar", p.idle, p.side, 4.5),
                ("caption", p.muted, p.card, 4.5),
            ] {
                let ratio = contrast_ratio(fg, bg);
                println!("dark={dark} {name} {ratio:.3}");
                assert!(ratio >= min, "{name} dark={dark} contrast={ratio}");
            }
            assert_ne!(p.secondary_fill(), p.card);
            assert_ne!(p.secondary_border(), p.secondary_fill());
        }
        let p = Palette::new(false);
        assert!(contrast_ratio(p.green, rgb(0xe3ece4).into()) >= 5.4);
        let mut theme = gpui_component::Theme::default();
        Palette::new(true).apply_input_theme(&mut theme);
        assert!(contrast_ratio(theme.muted_foreground, theme.background) >= 4.8);
    }

    #[test]
    fn groups_use_double_spacing_and_only_one_level_of_separation() {
        for distance in [
            space::INSET,
            space::ITEM,
            space::CONTROL,
            space::GROUP,
            space::SECTION,
        ] {
            assert_eq!(distance % 4., 0.);
        }
        const { assert!(space::GROUP == space::ITEM * 2.) };
        for dark in [false, true] {
            let p = Palette::new(dark);
            assert!(p.hairline().a <= 0.10);
            assert!(p.card().style().border_widths.top.is_none());
            assert!(matches!(p.divider().style().size.height,
                Some(Length::Definite(DefiniteLength::Absolute(l))) if l.to_pixels(px(22.)) == px(1.)));
            assert_eq!(radius::inset(radius::CARD, space::GROUP), radius::MD);
            assert_eq!(radius::inset(radius::LG, space::INSET), radius::MD);
            assert_eq!(radius::inset(radius::MD, space::INSET), radius::SM);
        }
    }
}
