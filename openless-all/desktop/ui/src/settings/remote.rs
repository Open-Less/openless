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

impl PairingCodeAction {
    fn priority(self) -> u8 {
        match self {
            Self::Load => 0,
            Self::Sync => 1,
            Self::Rotate => 2,
            Self::Revoke => 3,
        }
    }
}

#[derive(Default)]
pub(super) struct Remote {
    config: Option<(bool, u16, &'static str)>,
    applying: bool,
    pin: Option<SecretValue>,
    pending: bool,
    queued_action: Option<PairingCodeAction>,
    generation: u64,
    pub(super) error: Option<String>,
    pin_error: Option<SharedString>,
}
impl Remote {
    pub(super) fn leave(&mut self) {
        self.pin = None;
        self.pin_error = None;
        self.pending = false;
        self.queued_action = None;
        self.generation += 1;
    }

    fn begin_pairing_code_action(&mut self, action: PairingCodeAction) -> Option<u64> {
        if self.pending {
            if action != PairingCodeAction::Load
                && self
                    .queued_action
                    .is_none_or(|queued| action.priority() > queued.priority())
            {
                self.queued_action = Some(action);
            }
            return None;
        }
        if action == PairingCodeAction::Load && self.pin.is_some() {
            return None;
        }
        self.pending = true;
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
        self.pending = false;
        match result {
            Ok(pin) => {
                self.pin = Some(pin);
                self.pin_error = None;
            }
            Err(error) => {
                self.pin_error = Some(error);
            }
        }
        self.queued_action.take()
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
    fn queued_pairing_actions_preserve_user_clicks_with_revoke_rotate_sync_priority() {
        let mut remote = Remote::default();

        // In-flight Sync + manual Rotate -> Rotate is queued, subsequent Sync does not downgrade it.
        let gen1 = remote
            .begin_pairing_code_action(PairingCodeAction::Sync)
            .expect("initial Sync starts");
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Rotate).is_none());
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Sync).is_none());
        assert_eq!(
            remote.finish_pairing_code_action(gen1, Ok(SecretValue::new("111111"))),
            Some(PairingCodeAction::Rotate)
        );
        assert_eq!(
            remote.pin.as_ref().map(|p| p.expose_secret()),
            Some("111111")
        );

        // In-flight Rotate + Sync + Revoke + Rotate -> Revoke wins as highest priority.
        let gen2 = remote
            .begin_pairing_code_action(PairingCodeAction::Rotate)
            .expect("queued Rotate starts");
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Sync).is_none());
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Revoke).is_none());
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Rotate).is_none());
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Load).is_none());
        assert_eq!(
            remote.finish_pairing_code_action(gen2, Ok(SecretValue::new("222222"))),
            Some(PairingCodeAction::Revoke)
        );

        // Queued Revoke still dispatches even if the in-flight action errored.
        let gen3 = remote
            .begin_pairing_code_action(PairingCodeAction::Sync)
            .expect("Sync starts");
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Revoke).is_none());
        assert_eq!(
            remote.finish_pairing_code_action(gen3, Err("temporary error".into())),
            Some(PairingCodeAction::Revoke)
        );
        assert_eq!(
            remote.pin_error.as_ref().map(AsRef::as_ref),
            Some("temporary error")
        );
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
        assert!(remote.begin_pairing_code_action(PairingCodeAction::Revoke).is_none());
        remote.leave();
        assert!(!remote.pending);
        assert!(remote.queued_action.is_none());
        assert!(remote.pin.is_none());
        // Stale completion from before leave() is ignored and does not dispatch queued action.
        assert_eq!(
            remote.finish_pairing_code_action(gen2, Ok(SecretValue::new("444444"))),
            None
        );
        assert!(remote.pin.is_none());
    }
}
