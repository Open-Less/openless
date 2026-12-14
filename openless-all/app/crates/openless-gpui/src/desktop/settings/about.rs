use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant};
use openless_core::shared_types::UpdateChannel;

impl Desktop {
    pub(super) fn about_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let compact_row = |label: String, first: bool, control: gpui::AnyElement| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16. * s))
                .py(px(5. * s))
                .when(!first, |row| {
                    row.border_t(px(0.5)).border_color(c.line_soft)
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(14.5 * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.ink)
                        .child(label),
                )
                .child(div().flex_shrink_0().child(control))
        };

        let hero = self.card().p(px(14. * s)).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(14. * s))
                .child(
                    gpui::img(crate::assets::app_icon())
                        .size(px(46. * s))
                        .rounded(px(12. * s))
                        .shadow(c.shadow_sm())
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2. * s))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8. * s))
                                .child(
                                    div()
                                        .text_size(px(18.5 * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.ink)
                                        .child("OpenLess"),
                                )
                                .child(self.pill(
                                    format!("v{}", env!("CARGO_PKG_VERSION")),
                                    crate::desktop::components::PillTone::Default,
                                    crate::desktop::components::PillSize::Sm,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(13. * s))
                                .text_color(c.ink_3)
                                .child(self.t("modal.about.tagline")),
                        ),
                )
                .child(self.update_controls(cx)),
        );

        let resources = self
            .card()
            .px(px(18. * s))
            .py(px(4. * s))
            .gap_0()
            .child(compact_row(
                self.t("aboutResources.website"),
                true,
                self.ol_button(
                    "about-website",
                    "openless.top ↗",
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://openless.top"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("aboutResources.docs"),
                false,
                self.ol_button(
                    "modal.about.docsBtn",
                    format!("{} ↗", self.t("modal.about.docs")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let url = if view.catalog.language().starts_with("zh") {
                            "https://openless.top/zh/docs/installation/"
                        } else {
                            "https://openless.top/en/docs/installation/"
                        };
                        cx.open_url(url);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.source"),
                false,
                self.ol_button(
                    "modal.about.source",
                    "GitHub ↗",
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.feedback"),
                false,
                self.ol_button(
                    "modal.about.feedbackBtn",
                    self.t("modal.about.feedbackBtn"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless/issues"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.qq"),
                false,
                self.ol_button(
                    "modal.about.qq",
                    format!("{} ↗", self.t("modal.about.qq")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let url = if view.catalog.language().starts_with("zh") {
                            "https://openless.top/zh/community/"
                        } else {
                            "https://openless.top/en/community/"
                        };
                        cx.open_url(url);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.sections.releaseNotes"),
                false,
                self.ol_button(
                    "modal.sections.releaseNotes",
                    format!("{} ↗", self.t("modal.sections.releaseNotes")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless/releases"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("shell.footer.helpPopover.credits"),
                false,
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(6. * s))
                    .child(self.ol_button(
                        "credit-gh-activity",
                        "Rare UI · GitHub Activity",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://rareui.com/components/githubactivity"),
                    ))
                    .child(self.ol_button(
                        "credit-pw-input",
                        "Rare UI · Password Input",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://www.rareui.com/components/passwordinput"),
                    ))
                    .child(self.ol_button(
                        "credit-toast",
                        "Rare UI · Toast",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://www.rareui.com/components/toast"),
                    ))
                    .child(self.ol_button(
                        "credit-promptbox",
                        "Rare UI · Prompt Box",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://rareui.com/components/promptbox"),
                    ))
                    .child(self.ol_button(
                        "credit-kubai",
                        "Kubai Icons",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://icons.kubai.design/"),
                    ))
                    .into_any_element(),
            ));

        let auto_on = p.auto_update_check;
        let beta_on = crate::desktop::updates::effective_beta(p);
        let updates = self
            .card()
            .px(px(18. * s))
            .py(px(4. * s))
            .gap_0()
            .child(compact_row(
                self.t("settings.recording.autoUpdateCheckLabel"),
                true,
                self.ol_switch(
                    "settings.recording.autoUpdateCheckLabel",
                    auto_on,
                    false,
                    false,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| p.auto_update_check = next);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("settings.about.betaChannelToggleLabel"),
                false,
                self.ol_switch(
                    "settings.about.betaChannelToggleLabel",
                    beta_on,
                    false,
                    false,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| {
                            p.update_channel = if next {
                                UpdateChannel::Beta
                            } else {
                                UpdateChannel::Stable
                            };
                            p.update_channel_explicit = true;
                        });
                    },
                )
                .into_any_element(),
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16. * s))
                    .py(px(6. * s))
                    .border_t(px(0.5))
                    .border_color(c.line_soft)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(13. * s))
                            .text_color(c.ink_3)
                            .child(self.t("desktopGuide.reopenHint")),
                    )
                    .child(
                        div().flex_shrink_0().child(self.ol_button(
                            "reopen",
                            self.t("desktopGuide.reopen"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| {
                                if view.preference(window, cx, |prefs| {
                                    prefs.onboarding_step = Some("welcome".into());
                                    prefs.onboarding_answers.clear();
                                }) {
                                    view.navigate(Page::Guide, window, cx);
                                }
                            },
                        )),
                    ),
            );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(hero)
            .child(resources)
            .child(updates)
    }
}
