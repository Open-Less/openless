use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::shared_types::UpdateChannel;
use serde_json::json;

const REPOSITORY: &str = "https://github.com/Open-Less/openless";

impl Workspace {
    pub(crate) fn update_channel(&self) -> UpdateChannel {
        if self.prefs.update_channel_explicit {
            self.prefs.update_channel
        } else if env!("CARGO_PKG_VERSION_PRE").is_empty() {
            UpdateChannel::Stable
        } else {
            UpdateChannel::Beta
        }
    }
    pub(super) fn about_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let language = if self.lang.code == "zh-CN" {
            "zh"
        } else {
            "en"
        };
        let home = format!("https://openless.top/{language}/");
        let link = |label: SharedString, url: String| {
            p.button(SharedString::from(url.clone()), label)
                .on_press(move |_, _, cx| cx.open_url(&url))
        };
        let compact = self.size.width < 855.;
        let header = row()
            .gap(dp(if compact { 8. } else { 16. }))
            .child(
                img("app/logo.png")
                    .size(dp(if compact { 36. } else { 56. }))
                    .flex_shrink_0()
                    .rounded(radius::md()),
            )
            .child(
                col()
                    .gap(dp(2.))
                    .flex_1()
                    .overflow_hidden()
                    .child(label("OpenLess", 17., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(p.tabular(paragraph(
                        format!(
                            "{} · v{}",
                            self.t("modal.about.tagline"),
                            env!("CARGO_PKG_VERSION")
                        ),
                        12.,
                        p.muted,
                    ))),
            );
        #[cfg(not(target_os = "linux"))]
        let header = header.child(self.update_button(UpdateChannel::Stable, compact, cx));
        let resources = self
            .group_card("")
            .child(self.setting(
                "aboutResources.website",
                "",
                link("openless.top ↗".into(), home.clone()),
            ))
            .child(self.setting(
                "aboutResources.docs",
                "",
                link(
                    format!("{} ↗", self.t("modal.about.docs")).into(),
                    format!("{home}docs/"),
                ),
            ));
        let credits = [
            (
                "Rare UI · GitHub Activity",
                "https://rareui.com/components/githubactivity",
            ),
            (
                "Rare UI · Password Input",
                "https://www.rareui.com/components/passwordinput",
            ),
            ("Rare UI · Toast", "https://www.rareui.com/components/toast"),
            (
                "Rare UI · Prompt Box",
                "https://rareui.com/components/promptbox",
            ),
            ("Kubai Icons", "https://icons.kubai.design/"),
        ];
        let resources = resources
            .child(self.setting(
                "modal.about.source",
                "",
                link("GitHub".into(), REPOSITORY.into()),
            ))
            .child(self.setting(
                "modal.about.feedback",
                "",
                link(
                    self.t("modal.about.feedbackBtn"),
                    format!("{REPOSITORY}/issues"),
                ),
            ))
            .child(self.setting(
                "modal.about.qq",
                "",
                link(
                    format!("{} ↗", self.t("modal.about.qq")).into(),
                    format!("{home}#qq-support"),
                ),
            ))
            .child(
                row()
                    .gap(dp(12.))
                    .flex_wrap()
                    .py(dp(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(label(
                        self.t("shell.footer.helpPopover.credits"),
                        14.,
                        p.text,
                    ))
                    .child(
                        row()
                            .gap(dp(6.))
                            .flex_wrap()
                            .justify_end()
                            .min_w(dp(180.))
                            .flex_1()
                            .children(
                                credits
                                    .into_iter()
                                    .map(|(name, url)| link(name.into(), url.into())),
                            ),
                    ),
            );
        let switch = self.switch_control(
            "beta",
            self.t("settings.about.betaChannelToggleLabel"),
            self.update_channel() == UpdateChannel::Beta,
            cx,
            |s, on, _, cx| {
                let channel = if on {
                    UpdateChannel::Beta
                } else {
                    UpdateChannel::Stable
                };
                s.edit_many(
                    [
                        ("/updateChannel", json!(channel)),
                        ("/updateChannelExplicit", json!(true)),
                    ],
                    cx,
                );
                #[cfg(not(target_os = "linux"))]
                if s.update_channel() == channel {
                    s.check_update(channel, false, cx)
                }
            },
        );
        let beta = self
            .group_card("settings.about.betaChannelLabel")
            .child(paragraph(
                self.t("settings.about.betaChannelDesc"),
                12.5,
                p.muted,
            ))
            .child(self.setting("settings.about.betaChannelToggleLabel", "", switch));
        #[cfg(not(target_os = "linux"))]
        let beta = beta.child(row().justify_end().child(self.update_button(
            UpdateChannel::Beta,
            false,
            cx,
        )));
        #[cfg(not(target_os = "linux"))]
        let update_error = self.updates.check_error.clone().map(|(msg, channel)| {
            row()
                .w_full()
                .p(dp(12.))
                .gap(dp(10.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(p.red.opacity(0.08))
                .child(paragraph(msg, 13., p.red).flex_1())
                .child(
                    p.button("retry-update-check", self.t("emptyStates.tryAgain"))
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.check_update(channel, false, cx)
                        })),
                )
        });
        #[cfg(target_os = "linux")]
        let beta = beta.child(row().justify_end().child(link(
            self.t("settings.about.openReleases"),
            format!("{REPOSITORY}/releases"),
        )));
        let page = col()
            .gap(dp(16.))
            .child(self.group_card("").child(header));
        #[cfg(not(target_os = "linux"))]
        let page = page.child(crate::motion::Disclosure {
            id: "about-update-error".into(),
            body: update_error,
        });
        page.child(resources).child(beta)
    }
}
