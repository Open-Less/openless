use crate::{
    actions::Field,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{RemoteInputConfig, credentials::SecretValue};

#[derive(Default)]
pub(super) struct Remote {
    config: Option<(bool, u16, &'static str)>,
    applying: bool,
    pin: Option<SecretValue>,
    pending: bool,
    reload_queued: bool,
    generation: u64,
    pub(super) error: Option<String>,
    pin_error: Option<SharedString>,
}
impl Remote {
    pub(super) fn leave(&mut self) {
        self.pin = None;
        self.pin_error = None;
        self.pending = false;
        self.reload_queued = false;
        self.generation += 1;
    }

    fn begin_pin_load(&mut self) -> Option<u64> {
        if self.pending {
            self.reload_queued = true;
            return None;
        }
        self.pending = true;
        self.reload_queued = false;
        Some(self.generation)
    }

    fn finish_pin_load(&mut self, generation: u64, result: Result<SecretValue, String>) -> bool {
        if self.generation != generation {
            return false;
        }
        self.pending = false;
        match result {
            Ok(pin) => {
                self.pin = Some(pin);
                self.pin_error = None;
            }
            Err(error) => {
                self.pin = None;
                self.pin_error = Some(error.into());
            }
        }
        std::mem::take(&mut self.reload_queued)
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
                s.load_pairing_code(cx);
            },
        );
    }
    pub(super) fn load_pairing_code(&mut self, cx: &mut Context<Self>) {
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
        let Some(generation) = self.settings.remote.begin_pin_load() else {
            return;
        };
        self.work(
            cx,
            async move { Ok(core.services().remote_input.read_pairing_pin().await?) },
            move |s, result, cx| {
                let reload = s
                    .settings
                    .remote
                    .finish_pin_load(generation, result.map_err(|error| error.to_string()));
                cx.notify();
                if reload {
                    s.load_pairing_code(cx);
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
                    crate::actions::DialogSpec::new(
                        name.clone(),
                        "1024\u{00A0}–\u{00A0}65535",
                        s.t("channelEditor.save"),
                    )
                    .fields(vec![Field::new(
                        name,
                        s.prefs.remote_input_port.to_string(),
                    )]),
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
        let segments = p.segments();
        let modes = segments.track().children(
            [
                ("toggle", "settings.remoteInput.modeToggle"),
                ("hold", "settings.remoteInput.modeHold"),
            ]
            .into_iter()
            .map(|(value, key)| {
                segments
                    .item(key, self.t(key), v.remote_input_default_mode == value)
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.edit("/remoteInputDefaultMode", value, cx)
                    }))
            }),
        );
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
            .child(self.setting("settings.remoteInput.defaultModeLabel", "", modes));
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
                    s.settings.remote.config = None;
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
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|b| String::from_utf8_lossy(b).to_uppercase())
                            .collect::<Vec<_>>()
                            .join(" ");
                        let sha_copied = self.is_copied("remote-sha");
                        inner = inner
                            .child(
                                self.setting(
                                    "settings.remoteInput.certFingerprintLabel",
                                    "settings.remoteInput.certHint",
                                    p.copy_icon(
                                        "copy-sha",
                                        "copy",
                                        sha_copied,
                                        self.t(if sha_copied {
                                            "common.copied"
                                        } else {
                                            "settings.remoteInput.certFingerprintCopy"
                                        }),
                                    )
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        s.copy_for("remote-sha", hash.to_uppercase(), cx)
                                    })),
                                ),
                            )
                            .child(
                                p.tabular(paragraph(formatted, 13., p.text))
                                    .font_family(p.fonts.code)
                                    .py(dp(6.)),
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
                                    paragraph(self.t("settings.remoteInput.urlsStale"), 13., p.red)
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
                        let url_key = format!("remote-url:{i}");
                        let cert_key = format!("remote-cert:{i}");
                        let url_copied = self.is_copied(&url_key);
                        let cert_copied = self.is_copied(&cert_key);
                        inner = inner.child(
                            self.setting(
                                "settings.remoteInput.urlLabel",
                                "",
                                row()
                                    .gap(dp(7.))
                                    .child(
                                        p.copy_button(("url", i), url.clone(), url_copied)
                                            .on_press(self.click(cx, move |s, _, cx| {
                                                s.copy_for(url_key.clone(), url.clone(), cx);
                                            })),
                                    )
                                    .child(
                                        p.copy_icon(
                                            ("cert", i),
                                            "link",
                                            cert_copied,
                                            self.t(if cert_copied {
                                                "common.copied"
                                            } else {
                                                "settings.remoteInput.certSetupLink"
                                            }),
                                        )
                                        .on_press(self.click(cx, move |s, _, cx| {
                                            s.copy_for(cert_key.clone(), link.clone(), cx)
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
                                p.numeric(pin, 18., p.ink)
                                    .min_w(dp(72.))
                                    .justify_end()
                                    .flex_shrink_0()
                                    .font_weight(FontWeight::SEMIBOLD),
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
                                            .on_press(
                                                self.click(cx, |s, _, cx| s.load_pairing_code(cx)),
                                            ),
                                    )
                            }),
                        })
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
        card.child(
            p.button(
                "forget-remote-devices",
                self.t("settings.remoteInput.forgetDevices"),
            )
            .on_press(self.click(cx, |s, w, cx| {
                let title = s.t("settings.remoteInput.forgetDevices");
                s.destructive(
                    title.clone(),
                    s.t("settings.remoteInput.forgetDevicesConfirm"),
                    title,
                    w,
                    cx,
                    |s, _, cx| {
                        let core = s.desktop.core.clone();
                        s.work(
                            cx,
                            async move {
                                core.services()
                                    .remote_input
                                    .revoke_paired_browsers()
                                    .await?;
                                Ok(())
                            },
                            |s, result, cx| match result {
                                Ok(()) => {
                                    s.toast(s.t("settings.remoteInput.devicesForgotten"), false, cx)
                                }
                                Err(error) => s.problem(error.to_string(), cx),
                            },
                        );
                    },
                );
            })),
        )
        .child(crate::motion::Disclosure {
            id: "remote-status-body".into(),
            body: Some(body),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Remote;
    use openless_core::credentials::SecretValue;

    #[test]
    fn remote_pairing_state_reloads_on_events_coalesces_inflight_and_clears_stale_on_error() {
        let mut state = Remote::default();

        let first_gen = state.begin_pin_load().expect("initial load starts");
        assert!(!state.finish_pin_load(first_gen, Ok(SecretValue::new("111111"))));
        assert_eq!(state.pin.as_ref().unwrap().expose_secret(), "111111");

        // A subsequent RemoteInputStatusChanged event must reload even when a PIN is already cached.
        let second_gen = state
            .begin_pin_load()
            .expect("service status event must refresh cached pairing code");
        // Another event arriving while in-flight is queued rather than dropped.
        assert!(state.begin_pin_load().is_none());
        assert!(
            state.finish_pin_load(second_gen, Ok(SecretValue::new("222222"))),
            "queued reload must trigger after in-flight load completes"
        );
        assert_eq!(state.pin.as_ref().unwrap().expose_secret(), "222222");

        let third_gen = state
            .begin_pin_load()
            .expect("queued follow-up load starts");
        assert!(!state.finish_pin_load(third_gen, Err("storage unavailable".into())));
        assert!(
            state.pin.is_none(),
            "stale pairing code must be cleared when loading the rotated code fails"
        );
        assert!(state.pin_error.is_some());

        let fourth_gen = state.begin_pin_load().expect("retry load starts");
        state.leave();
        assert!(!state.finish_pin_load(fourth_gen, Ok(SecretValue::new("333333"))));
        assert!(state.pin.is_none());
        assert!(state.pin_error.is_none());
    }
}
