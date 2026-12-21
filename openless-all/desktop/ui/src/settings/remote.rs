use crate::{
    actions::Field,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{RemoteInputConfig, credentials::SecretValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PairingCodeAction {
    Load,
    Sync,
    Rotate,
    Revoke,
}

#[derive(Default)]
pub(super) struct Remote {
    config: Option<(bool, u16, &'static str)>,
    applying: bool,
    pin: Option<SecretValue>,
    pending: Option<PairingCodeAction>,
    sync_requested: bool,
    generation: u64,
    pub(super) error: Option<String>,
    pin_error: Option<SharedString>,
}
impl Remote {
    pub(super) fn leave(&mut self) {
        self.pin = None;
        self.pin_error = None;
        self.pending = None;
        self.sync_requested = false;
        self.generation += 1;
    }

    fn begin_pairing_code_action(&mut self, action: PairingCodeAction) -> Option<u64> {
        use PairingCodeAction::*;
        // Only reads may wait for the current operation. Dispatch a user command
        // before the page can disappear, and fence off older PIN replies.
        match (self.pending, action) {
            (Some(_), Sync) => {
                self.sync_requested = true;
                return None;
            }
            (Some(_), Load) | (Some(Revoke), _) | (Some(Rotate), Rotate) => return None,
            (None, Load) if self.pin.is_some() => return None,
            _ => {}
        }
        self.generation += 1;
        self.pending = Some(action);
        self.sync_requested = false;
        Some(self.generation)
    }

    fn finish_pairing_code_action(
        &mut self,
        generation: u64,
        result: Result<SecretValue, SharedString>,
    ) -> Option<PairingCodeAction> {
        if self.generation != generation {
            return None;
        }
        self.pending = None;
        match result {
            Ok(pin) => {
                self.pin = Some(pin);
                self.pin_error = None;
            }
            Err(error) => {
                self.pin_error = Some(error);
            }
        }
        std::mem::take(&mut self.sync_requested).then_some(PairingCodeAction::Sync)
    }
}

impl Workspace {
    pub fn update_remote(&mut self, cx: &mut Context<Self>) {
        if !self.ready || self.settings.remote.applying {
            return;
        }
        let core = self.desktop.core.clone();
        let prefs = core.get_preferences();
        let desired = (
            prefs.remote_input_enabled,
            prefs.remote_input_port,
            self.lang.code,
        );
        let state = &mut self.settings.remote;
        if state.config == Some(desired) {
            return;
        }
        let previous = state.config.replace(desired);
        let (enabled, port, locale) = desired;
        let reconfigure = previous.map_or(enabled, |(active, old, _)| {
            active != enabled || enabled && old != port
        });
        if !enabled {
            state.leave();
        }
        state.error = None;
        state.applying = true;
        self.work(
            cx,
            async move {
                let api = &core.services().remote_input;
                if enabled {
                    api.set_locale(locale.into()).await?;
                }
                if reconfigure && !cfg!(target_os = "linux") {
                    api.configure(RemoteInputConfig { enabled, port }).await?;
                }
                Ok(())
            },
            |s, result, cx| {
                s.settings.remote.applying = false;
                if let Err(e) = result {
                    s.settings.remote.error = Some(e.to_string())
                }
                s.update_remote(cx);
                s.pairing_code(PairingCodeAction::Load, cx);
            },
        );
    }
    pub(super) fn pairing_code(&mut self, action: PairingCodeAction, cx: &mut Context<Self>) {
        if self.page != Page::Settings
            || self.settings.sub != "phone"
            || !self.prefs.remote_input_enabled
        {
            return;
        }
        let core = self.desktop.core.clone();
        if !core
            .services()
            .remote_input
            .status()
            .is_ok_and(|s| s.running)
        {
            return;
        }
        let Some(generation) = self.settings.remote.begin_pairing_code_action(action) else {
            return;
        };
        self.work(
            cx,
            async move {
                let api = &core.services().remote_input;
                match action {
                    PairingCodeAction::Load | PairingCodeAction::Sync => {}
                    PairingCodeAction::Rotate => api.rotate_pairing_pin().await?,
                    PairingCodeAction::Revoke => api.regenerate_pairing_pin().await?,
                }
                Ok(api.read_pairing_pin().await?)
            },
            move |s, result, cx| {
                if let Some(next) = s
                    .settings
                    .remote
                    .finish_pairing_code_action(generation, result.map_err(|e| e.to_string().into()))
                {
                    s.pairing_code(next, cx);
                }
            },
        );
    }
    pub(super) fn remote_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let state = &self.settings.remote;
        let port = p
            .tabular(p.button("phone-port", v.remote_input_port.to_string()))
            .on_press(self.click(cx, |s, w, cx| {
                let name = s.t("settings.remoteInput.portLabel");
                s.dialog(
                    name.clone(),
                    "1024\u{00A0}–\u{00A0}65535",
                    s.t("channelEditor.save"),
                    vec![Field::new(name, s.prefs.remote_input_port.to_string())],
                    w,
                    cx,
                    |s, fields, _, cx| {
                        let range_err = s.lang.fmt(
                            "desktop.numberRangeError",
                            &[("min", "1024".into()), ("max", "65535".into())],
                        );
                        let Ok(port) = fields[0].trim().parse::<u16>() else {
                            return s.problem(range_err, cx);
                        };
                        if port < 1024 {
                            return s.problem(range_err, cx);
                        }
                        s.confirmed(cx);
                        s.edit("/remoteInputPort", port, cx)
                    },
                )
            }));
        let card = self
            .group_card("settings.remoteInput.title")
            .child(self.switch_row(
                "/remoteInputEnabled",
                "settings.remoteInput.enableLabel",
                "settings.remoteInput.enableDesc",
                v.remote_input_enabled,
                cx,
            ))
            .child(self.setting("settings.remoteInput.portLabel", "", port))
            .child(self.option_row(
                "/remoteInputDefaultMode",
                "settings.remoteInput.defaultModeLabel",
                "",
                &v.remote_input_default_mode,
                &[
                    ("toggle", "settings.remoteInput.modeToggle"),
                    ("hold", "settings.remoteInput.modeHold"),
                ],
                cx,
            ));
        let body = if !v.remote_input_enabled {
            col().child(paragraph(
                self.t("settings.remoteInput.securityHint"),
                13.,
                p.muted,
            ))
        } else if let Some(reason) = &state.error {
            col().child(self.empty_failed(
                "remote-input-failed",
                EmptySize::Card,
                ErrorScope::RemoteInput,
                reason,
                state.applying,
                self.click(cx, |s, _, cx| {
                    s.settings.remote.error = None;
                    s.update_remote(cx);
                }),
            ))
        } else {
            let status = self.desktop.core.services().remote_input.status();
            match status {
                Err(_) => col().child(paragraph(
                    self.t("settings.remoteInput.waitingStart"),
                    13.,
                    p.muted,
                )),
                Ok(status) if !status.running => col().child(paragraph(
                    self.t(if status.starting || state.applying {
                        "settings.remoteInput.starting"
                    } else {
                        "settings.remoteInput.waitingStart"
                    }),
                    13.,
                    p.muted,
                )),
                Ok(status) => {
                    let mut inner = col();
                    let fingerprint = status
                        .ca_fingerprint_sha256
                        .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()));
                    if let Some(hash) = fingerprint {
                        let formatted = hash
                            .as_bytes()
                            .chunks_exact(2)
                            .map(|b| String::from_utf8_lossy(b).to_uppercase())
                            .collect::<Vec<_>>()
                            .join(" ");
                        inner = inner
                            .child(
                                self.setting(
                                    "settings.remoteInput.certFingerprintLabel",
                                    "settings.remoteInput.certHint",
                                    p.tool(
                                        "copy-sha",
                                        "copy",
                                        self.t("settings.remoteInput.certFingerprintCopy"),
                                    )
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        s.copy(hash.to_uppercase(), cx)
                                    })),
                                ),
                            )
                            .child(
                                paragraph(formatted, 13., p.text)
                                    .p(dp(12.))
                                    .rounded(radius::inner(radius::CARD, 16.))
                                    .bg(p.bg),
                            )
                            .child(
                                paragraph(
                                    self.t("settings.remoteInput.certVerifyHint"),
                                    12.,
                                    p.muted,
                                )
                                .pt(dp(7.)),
                            )
                            .child(paragraph(
                                self.t("settings.remoteInput.certProfileHint"),
                                12.,
                                p.muted,
                            ));
                    } else {
                        inner = inner.child(paragraph(
                            self.t("settings.remoteInput.certFingerprintUnavailable"),
                            13.,
                            p.red,
                        ));
                    }
                    inner = inner.child(crate::motion::Disclosure {
                        id: "remote-urls-stale".into(),
                        body: status.urls_stale.then(|| {
                            row()
                                .w_full()
                                .gap(dp(10.))
                                .child(
                                    paragraph(
                                        self.t("settings.remoteInput.urlsStale"),
                                        13.,
                                        p.red,
                                    )
                                    .flex_1(),
                                )
                                .child(
                                    p.button("remote-restart", self.t("desktop.restartService"))
                                        .on_press(self.click(cx, |s, _, cx| {
                                            s.settings.remote.config = None;
                                            s.update_remote(cx);
                                        })),
                                )
                        }),
                    });
                    for (i, url) in status.urls.into_iter().enumerate() {
                        let link = format!("{}/cert.mobileconfig", url.trim_end_matches('/'));
                        inner = inner.child(
                            self.setting(
                                "settings.remoteInput.urlLabel",
                                "",
                                row()
                                    .gap(dp(7.))
                                    .child(p.button(("url", i), url.clone()).on_press(self.click(
                                        cx,
                                        move |s, _, cx| {
                                            if let Some(pin) = &s.settings.remote.pin {
                                                s.copy(
                                                    format!(
                                                        "{url}\n{}: {}",
                                                        s.t("settings.remoteInput.pinLabel"),
                                                        pin.expose_secret()
                                                    ),
                                                    cx,
                                                );
                                            } else {
                                                s.copy(url.clone(), cx)
                                            }
                                        },
                                    )))
                                    .child(
                                        p.tool(
                                            ("cert", i),
                                            "link",
                                            self.t("settings.remoteInput.certSetupLink"),
                                        )
                                        .on_press(self.click(cx, move |s, _, cx| {
                                            s.copy(link.clone(), cx)
                                        })),
                                    ),
                            ),
                        );
                    }
                    let pin = state
                        .pin
                        .as_ref()
                        .map(|pin| pin.expose_secret().to_owned())
                        .unwrap_or_else(|| "…".into());
                    inner
                        .child(
                            self.setting(
                                "settings.remoteInput.pinLabel",
                                "",
                                row()
                                    .gap(dp(8.))
                                    .flex_wrap()
                                    .child(
                                        p.numeric(pin, 18., p.ink)
                                            .min_w(dp(72.))
                                            .justify_end()
                                            .flex_shrink_0()
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        p.button(
                                            "refresh-pin",
                                            self.t("settings.remoteInput.refreshPin"),
                                        )
                                        .on_press(self.click(cx, |s, _, cx| {
                                            s.pairing_code(PairingCodeAction::Rotate, cx)
                                        })),
                                    )
                                    .child(
                                        p.button(
                                            "revoke-pairings",
                                            self.t("settings.remoteInput.revokePairings"),
                                        )
                                        .text_color(p.red)
                                        .hover_label(self.t("settings.remoteInput.revokeHint"))
                                        .on_press(self.click(cx, |s, _, cx| {
                                            s.pairing_code(PairingCodeAction::Revoke, cx)
                                        })),
                                    ),
                            ),
                        )
                        .child(crate::motion::Disclosure {
                            id: "remote-pin-error".into(),
                            body: state.pin_error.clone().map(|err| {
                                row()
                                    .w_full()
                                    .pt(dp(4.))
                                    .gap(dp(10.))
                                    .child(paragraph(err, 12.5, p.red).flex_1())
                                    .child(
                                        p.button("retry-pin", self.t("emptyStates.tryAgain"))
                                            .on_press(self.click(cx, |s, _, cx| {
                                                s.pairing_code(PairingCodeAction::Sync, cx)
                                            })),
                                    )
                            }),
                        })
                        .child(paragraph(
                            self.t("settings.remoteInput.pinRotationHint"),
                            12.5,
                            p.muted,
                        ))
                        .child(paragraph(
                            self.t("settings.remoteInput.securityHint"),
                            13.,
                            p.muted,
                        ))
                        .child(paragraph(
                            self.t("settings.remoteInput.certTrustWarning"),
                            13.,
                            p.muted,
                        ))
                }
            }
        };
        card.child(crate::motion::Disclosure {
            id: "remote-status-body".into(),
            body: Some(body),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn revoke_dispatches_immediately_even_when_leaving_during_another_operation() {
        use PairingCodeAction::*;
        for action in [Load, Sync, Rotate] {
            let mut remote = Remote::default();
            let prior = remote.begin_pairing_code_action(action).unwrap();
            let revoke = remote.begin_pairing_code_action(Revoke).expect("dispatch now");
            assert!(remote.begin_pairing_code_action(Rotate).is_none());
            assert!(remote.begin_pairing_code_action(Revoke).is_none());
            remote.finish_pairing_code_action(prior, Ok(SecretValue::new("111111")));
            assert_eq!(remote.pending, Some(Revoke));
            assert!(remote.pin.is_none());
            remote.leave();
            remote.finish_pairing_code_action(revoke, Ok(SecretValue::new("222222")));
            assert!(remote.pin.is_none());
        }
    }

    #[::core::prelude::v1::test]
    fn rotate_supersedes_old_read_and_coalesces_later_syncs() {
        use PairingCodeAction::*;
        let mut remote = Remote::default();
        let read = remote.begin_pairing_code_action(Sync).unwrap();
        let rotate = remote.begin_pairing_code_action(Rotate).unwrap();
        assert!(remote.begin_pairing_code_action(Sync).is_none());
        assert!(remote.begin_pairing_code_action(Sync).is_none());
        assert_eq!(
            remote.finish_pairing_code_action(rotate, Ok(SecretValue::new("222222"))),
            Some(Sync)
        );
        remote.finish_pairing_code_action(read, Ok(SecretValue::new("111111")));
        assert_eq!(remote.pin.unwrap().expose_secret(), "222222");
    }

    #[::core::prelude::v1::test]
    fn load_is_skipped_when_pin_present_or_pending_and_leave_cancels_in_flight() {
        let mut remote = Remote::default();
        let gen1 = remote
            .begin_pairing_code_action(PairingCodeAction::Load)
            .expect("first Load starts");
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Load).is_none());
        assert_eq!(
            remote.finish_pairing_code_action(gen1, Ok(SecretValue::new("333333"))),
            None
        );
        // Already loaded: Load is a no-op, while explicit Sync still runs.
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Load).is_none());

        let gen2 = remote
            .begin_pairing_code_action(PairingCodeAction::Sync)
            .expect("Sync starts");
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Sync).is_none());
        remote.leave();
        assert!(remote.pending.is_none());
        assert!(!remote.sync_requested);
        assert!(remote.pin.is_none());
        // Stale completion from before leave() is ignored and does not dispatch queued action.
        assert_eq!(
            remote.finish_pairing_code_action(gen2, Ok(SecretValue::new("444444"))),
            None
        );
        assert!(remote.pin.is_none());
    }
}
