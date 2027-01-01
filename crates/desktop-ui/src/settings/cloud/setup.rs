use super::*;
use forms::Form;

impl Workspace {
    pub(super) fn setup_step(&self, step: u8, title: &'static str) -> Div {
        self.group_card("").gap(dp(12.)).child(
            row()
                .gap(dp(12.))
                .child(self.p.numeric(format!("{step} / 3"), 13., self.p.muted))
                .child(
                    row()
                        .gap(dp(4.))
                        .flex_shrink_0()
                        .children((1..=3).map(|index| {
                            div()
                                .w(dp(16.))
                                .h(dp(4.))
                                .rounded_full()
                                .bg(if index <= step {
                                    self.p.blue
                                } else {
                                    self.p.secondary_border()
                                })
                        })),
                )
                .child(
                    paragraph(self.t(title), 16., self.p.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_1(),
                ),
        )
    }

    fn cancel_resume(&self, cx: &Context<Self>) -> Stateful<Div> {
        self.vault_button("common.cancel", cx, |s, _, cx| {
            s.settings.cloud.pending_recovery = None;
            s.settings.cloud.tested = None;
            cx.notify();
        })
    }

    pub(super) fn sync_method(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let cloud = &self.settings.cloud;
        let resume = cloud.pending_recovery.as_ref().map(|request| request.mode);
        let intro = if resume.is_some() {
            "vaultSync.reconnect"
        } else if cloud.reset {
            "vaultSync.resetDone"
        } else {
            "vaultSync.intro"
        };
        let step = self
            .setup_step(1, "vaultSync.chooseMethod")
            .child(paragraph(self.t(intro), 13., p.secondary));
        if let Some(tested) = &cloud.tested {
            return step
                .child(paragraph(self.t("vaultSync.passed"), 13., p.green))
                .child(crate::ui::SemanticText::path(tested.url.clone()).label(
                    p,
                    13.,
                    FontWeight::NORMAL,
                    p.text,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap(dp(8.))
                        .child(self.vault_primary("vaultSync.connect", cx, |s, _, cx| {
                            if let Some(command) = s.settings.cloud.connect() {
                                s.run_sync_command(command, cx);
                            }
                        }))
                        .child(self.vault_button("vaultSync.back", cx, |s, _, cx| {
                            s.settings.cloud.tested = None;
                            cx.notify();
                        })),
                );
        }
        step.when(resume != Some(SyncMode::CustomWebDav), |d| {
            let title = self.t("vaultSync.official");
            let checking = cloud.market_loading && cloud.marketplace.is_none();
            let action = p
                .solid("vaultSync.official", p.ink)
                .named(title.clone())
                .when_else(
                    !cloud.busy && !checking,
                    |d| {
                        d.on_press(self.click(cx, |s, w, cx| {
                            if let Some(command) = s.settings.cloud.official() {
                                s.run_sync_command(command, cx);
                            } else {
                                s.sign_in_for_sync(w, cx);
                            }
                        }))
                    },
                    |d| d.cursor_default().opacity(0.55),
                );
            d.child(
                row().child(
                    p.morph("vault-method-login", action, title, p.bg)
                        .height(36.)
                        .pad_x(16.)
                        .busy(checking || cloud.busy),
                ),
            )
        })
        .when(resume != Some(SyncMode::OfficialWebDav), |d| {
            d.child(row().child(self.vault_form_button("vaultSync.customServer", Form::Custom, cx)))
        })
        .when(resume.is_some(), |d| {
            d.child(row().child(self.cancel_resume(cx)))
        })
    }

    pub(super) fn setup_vault(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let cloud = &self.settings.cloud;
        let binding = status.clone();
        let back = self
            .p
            .control("vault-change-method")
            .named(self.t("vaultSync.changeMethod"))
            .h(dp(30.))
            .px(dp(6.))
            .text_color(self.p.secondary)
            .child(icon("chevLeft", 13., self.p.secondary))
            .child(self.t("vaultSync.changeMethod"))
            .when_else(
                cloud.busy,
                |d| d.cursor_default(),
                |d| {
                    d.on_press(self.click(cx, move |s, w, cx| {
                        let expected = binding.clone();
                        s.destructive(
                            s.t("vaultSync.changeMethod"),
                            s.t("vaultSync.disconnectHint"),
                            s.t("vaultSync.reset"),
                            w,
                            cx,
                            move |s, _, cx| {
                                s.run_sync_command(
                                    Command::Restart(Box::new(expected.clone()), None),
                                    cx,
                                );
                            },
                        );
                    }))
                },
            );
        let mut step = self.setup_step(2, "vaultSync.chooseVault");
        if cloud.pending_recovery.is_some() {
            return step
                .child(paragraph(
                    self.t("vaultSync.recoverHint"),
                    13.,
                    self.p.secondary,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap(dp(8.))
                        .child(self.vault_primary("vaultSync.recover", cx, |s, _, cx| {
                            if let Ok(status) = s.desktop.core.sync_status()
                                && let Some(command) = s.settings.cloud.resume_recovery(&status)
                            {
                                s.run_sync_command(command, cx);
                            } else {
                                s.problem(s.t("vaultSync.changed"), cx);
                            }
                        }))
                        .child(self.cancel_resume(cx))
                        .child(back),
                );
        }
        if status.device_id.is_none() {
            step = step
                .child(paragraph(
                    self.t("vaultSync.createPrompt"),
                    13.,
                    self.p.secondary,
                ))
                .child(
                    row()
                        .gap(dp(10.))
                        .flex_wrap()
                        .child(self.vault_primary("vaultSync.create", cx, |s, w, cx| {
                            s.sync_form(Form::Create, w, cx);
                        }))
                        .child(back),
                )
                .child(self.p.divider())
                .child(
                    self.vault_disclosure(Panel::Join, "vaultSync.alreadySetUp", cx, || {
                        row()
                            .flex_wrap()
                            .gap(dp(8.))
                            .child(self.vault_form_button("vaultSync.pair", Form::Pair, cx))
                            .child(self.vault_form_button("vaultSync.recover", Form::Recover, cx))
                    }),
                );
        } else {
            if let Some(request) = &cloud.pairing {
                step = step
                    .child(paragraph(
                        self.t("vaultSync.sendRequest"),
                        13.,
                        self.p.secondary,
                    ))
                    .child(self.transfer_value("vaultSync.request", &request.request_json, cx))
                    .child(self.transfer_value(
                        "vaultSync.fingerprint",
                        &request.device_fingerprint,
                        cx,
                    ));
            }
            step = step
                .child(
                    row()
                        .flex_wrap()
                        .gap(dp(8.))
                        .when(status.state == SyncState::Error, |d| {
                            d.child(self.vault_button("common.retry", cx, |s, _, cx| {
                                s.run_sync_command(Command::Sync, cx)
                            }))
                        })
                        .child(self.vault_form_button("vaultSync.enroll", Form::Enroll, cx))
                        .child(self.vault_form_button("vaultSync.pair", Form::Pair, cx))
                        .child(back),
                )
                .child(self.key_help(status, cx));
        }
        step
    }
}
