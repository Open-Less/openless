use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px};
use gpui_component::scroll::ScrollableElement;

use super::components::{ButtonSize, ButtonVariant};
use super::{Desktop, Page};

impl Desktop {
    pub(super) fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if matches!(self.page, Page::History | Page::QuickNote) {
            return self.history(window, cx).into_any_element();
        }
        let body = match self.page {
            Page::Guide => unreachable!(),
            Page::Sync => self.sync_page(cx),
            Page::Overview => return self.dashboard(window, cx).into_any_element(),
            Page::Usage => self.usage(window, cx),
            Page::Vocabulary | Page::Corrections => {
                return self.dictionary(window, cx).into_any_element();
            }
            Page::Translation => self.languages(window, cx),
            Page::Styles => return self.styles(window, cx).into_any_element(),
            Page::AppStyles => return self.app_styles(window, cx).into_any_element(),
            Page::Marketplace => self.marketplace(window, cx),
            Page::Ask => self.ask_page(window, cx),
            Page::Settings => self.settings_page(cx),
            Page::Services => self.services(cx),
            Page::Models => self.models(cx),
            Page::History | Page::QuickNote => unreachable!(),
        };
        let s = self.scale();
        let bottom = if matches!(
            self.page,
            Page::Settings | Page::Services | Page::Models | Page::Sync
        ) {
            24.
        } else {
            28.
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "{}-{}-{:?}-{}-{}",
                        self.page.title(),
                        self.section,
                        self.detail,
                        self.settings_ui.dsp,
                        self.settings_ui.editing()
                    )))
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(body.pb(px(bottom * s)))
                    .when(
                        self.loading
                            && matches!(self.page, Page::Sync | Page::Services | Page::Models),
                        |column| column.child(self.label(self.t("common.loading"))),
                    ),
            )
            .vertical_scrollbar(&self.page_scroll)
            .into_any_element()
    }

    pub(super) fn form(&self, label: &str, cx: &Context<Self>) -> Div {
        let s = self.scale();
        self.row()
            .gap(px(10. * s))
            .child(div().min_w_0().flex_1().child(self.text_field(&self.input)))
            .when(self.page == Page::Corrections, |row| {
                row.child(
                    div()
                        .text_size(px(13. * s))
                        .text_color(self.colors.ink_4)
                        .child("→"),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(self.text_field(&self.secondary)),
                )
            })
            .child(self.ol_button(
                "submit",
                self.t(label),
                ButtonVariant::Primary,
                ButtonSize::Sm,
                cx,
                Self::submit,
            ))
    }
}
