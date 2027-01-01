use super::*;
use crate::ui::ToastTone;
impl Workspace {
    pub(super) fn marketplace_account(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut card = self.group_card("settings.marketplace.title");
        let Some(active) = self.settings.cloud.marketplace else {
            if self.settings.cloud.market_loading || self.settings.cloud.busy {
                return card.child(crate::skeleton::settings_rows_sized(
                    "cloud-market-skel",
                    p,
                    1,
                    33.,
                    0.,
                    0.,
                ));
            }
            return card.child(self.empty_failed(
                "cloud-market-failed",
                EmptySize::Card,
                ErrorScope::Marketplace,
                "",
                self.settings.cloud.market_loading || self.settings.cloud.busy,
                self.click(cx, |s, _, cx| s.refresh_cloud(cx)),
            ));
        };
        if active {
            let login = self.prefs.marketplace_dev_login.trim();
            let title: SharedString = if login.is_empty() {
                self.t("settings.marketplace.github.signedIn")
            } else {
                format!("@{login}").into()
            };
            let sign_out = p
                .button("logout", self.t("settings.marketplace.github.signOut"))
                .on_press(self.click(cx, |s, w, cx| {
                    let title = s.t("settings.marketplace.github.signOut");
                    s.destructive(
                        title.clone(),
                        s.t("settings.marketplace.title"),
                        title,
                        w,
                        cx,
                        |s, _, cx| {
                            let core = s.desktop.core.clone();
                            s.save_dialog(
                                cx,
                                async move { Ok(core.sign_out_account().await?) },
                                |s, _, cx| {
                                    s.refresh_preferences();
                                    s.refresh_cloud(cx);
                                    s.toast_status(s.t("desktop.signedOut"), ToastTone::Done, cx);
                                },
                            );
                        },
                    );
                }));
            card = card.child(
                row()
                    .justify_between()
                    .gap(dp(12.))
                    .child(
                        row()
                            .gap(dp(10.))
                            .min_w_0()
                            .flex_1()
                            .child(
                                row()
                                    .size(dp(28.))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .when_else(
                                        !login.is_empty(),
                                        |d| d.child(self.github_avatar(login, 28.)),
                                        |d| d.child(icon("user", 16., p.muted)),
                                    ),
                            )
                            .child(
                                label(title, 14., p.ink)
                                    .font_weight(FontWeight::MEDIUM)
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .child(sign_out),
            )
        } else {
            card = card.child(
                self.setting(
                    "settings.marketplace.github.signedOut",
                    "",
                    p.button("github", self.t("settings.marketplace.github.signIn"))
                        .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx))),
                ),
            )
        }
        card
    }
}
