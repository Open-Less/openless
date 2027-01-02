use super::*;
use openless_facade::{credentials::ProtectedValue, remote::*};

#[derive(Default)]
pub(super) struct Remote {
    state: Option<RemoteState>,
    pin: Option<(Generation, ProtectedValue)>,
    pending: Option<u64>,
    checking_state: bool,
    checking_service: bool,
    action: Option<u64>,
    failed: bool,
    port: Option<String>,
    service: RemoteService,
}
impl Desktop {
    fn remote_visible(&self) -> bool {
        !self.main_hidden
            && matches!(self.lifecycle, LifecycleState::Running { .. })
            && self.nav.page == Page::Settings
            && self.settings.section == Phone
            && self.settings.search.is_empty()
    }
    pub(crate) fn refresh_pairing(&mut self) {
        if !self.remote_visible() {
            return;
        }
        let enabled = self
            .preferences()
            .is_some_and(|p| p.settings.desktop.remote.enabled);
        let r = &mut self.settings.remote;
        if !enabled
            || !r.service.running
            || r.action.is_some()
            || !matches!(
                r.state,
                Some(RemoteState::Offline | RemoteState::Pairing { .. })
            )
        {
            r.pin = None;
            r.pending = None;
            return;
        }
        if r.checking_state || r.checking_service {
            return;
        }
        if let Some((issued, _)) = &r.pin {
            if matches!(r.state, Some(RemoteState::Pairing{generation,expires_at}) if generation==*issued && expires_at>self.env.uptime)
            {
                return;
            }
            r.pin = None;
        }
        if r.pending.is_none() && !r.failed {
            self.request_pin()
        }
    }
    fn request_pin(&mut self) {
        let generation = self.new_id();
        let r = &mut self.settings.remote;
        r.pending = Some(generation);
        r.failed = false;
        r.pin = None;
        self.start_tracked(
            Command::GenerateRemotePin,
            move |d| {
                let r = &mut d.settings.remote;
                if r.pending == Some(generation) {
                    r.pending = None;
                    r.failed = true
                }
            },
            move |d, id| {
                if d.settings.remote.pending != Some(generation) {
                    d.command(Command::Cancel(id))
                }
            },
            move |d, _, reply| {
                let visible = d.remote_visible();
                let r = &mut d.settings.remote;
                if r.pending != Some(generation) {
                    return;
                }
                r.pending = None;
                if !visible {
                    return;
                }
                match reply {
                    Ok(OperationOutput::RemotePin(pin, issued)) => {
                        r.pin = Some((issued, pin));
                        // A private result can arrive after expiry, a restart or another pairing.
                        // Show it only once the public generation and receiver are both current.
                        d.read_remote();
                    }
                    Err(err) => {
                        r.failed = true;
                        d.operation_error(err)
                    }
                    _ => r.failed = true,
                }
            },
        )
    }
    fn remote_action(&mut self, command: RemoteCommand) {
        let id = self.new_id();
        let r = &mut self.settings.remote;
        r.action = Some(id);
        r.pending = None;
        r.pin = None;
        r.failed = false;
        self.start_tracked(
            Command::Remote(command),
            move |d| d.remote_done(id),
            |_, _| {},
            move |d, _, result| {
                if let Err(e) = result {
                    d.operation_error(e)
                }
                d.remote_done(id)
            },
        )
    }
    fn remote_done(&mut self, id: u64) {
        if self.settings.remote.action == Some(id) {
            self.settings.remote.action = None;
            self.read_remote()
        }
    }
    pub(crate) fn read_remote(&mut self) {
        if !self.remote_visible() {
            return;
        }
        self.settings.remote.checking_service = true;
        self.settings.remote.checking_state = true;
        self.query(
            || SnapshotRequest::RemoteService,
            |d, p| {
                if let Projection::RemoteService(v) = p
                    && d.remote_visible()
                {
                    let remote = &mut d.settings.remote;
                    if remote.service.running != v.running {
                        remote.failed = false
                    }
                    remote.service = v.clone();
                    remote.checking_service = false;
                    d.refresh_pairing()
                }
            },
        );
        self.query(
            || SnapshotRequest::Remote,
            |d, p| {
                if let Projection::Remote(state) = p
                    && d.remote_visible()
                {
                    let remote = &mut d.settings.remote;
                    if remote.state.as_ref() != Some(state) {
                        remote.failed = false
                    }
                    remote.state = Some(state.clone());
                    remote.checking_state = false;
                    d.refresh_pairing()
                }
            },
        );
    }
    fn remote_config(&mut self, set: impl FnOnce(&mut RemoteConfig)) {
        if let Some(pref) = self.preferences() {
            let mut config = pref.settings.desktop.remote.clone();
            set(&mut config);
            self.remote_action(RemoteCommand::Configure(config))
        }
    }
    pub(super) fn remote(&self, u: &Ui) -> Vec<Control> {
        let state = &self.settings.remote;
        let mut body = vec![u.hint("settings.remoteInput.securityHint")];
        if let Some(saved) = self.preferences() {
            let config = &saved.settings.desktop.remote;
            body.push(
                u.toggle("settings.remoteInput.title", config.enabled, |d, v| {
                    d.remote_config(|cfg| cfg.enabled = v)
                }),
            );
            let port = state
                .port
                .clone()
                .unwrap_or_else(|| config.port.to_string());
            body.push(
                self.input_setting(
                    u,
                    u.field("settings.remoteInput.portLabel", &port, |d, text| {
                        d.settings.remote.port = Some(text)
                    }),
                    u.button("channelEditor.save", Button::Secondary, move |d| {
                        if let Ok(value) = port.parse() {
                            d.remote_config(|cfg| cfg.port = value);
                            d.settings.remote.port = None
                        } else {
                            d.error("settings.invalidNumber")
                        }
                    })
                    .active_if(state.port.is_some()),
                    None,
                ),
            );
            body.push(u.picker(
                "settings.remoteInput.defaultModeLabel",
                vec![
                    (RemoteMode::Toggle, u.t("settings.remoteInput.modeToggle")),
                    (RemoteMode::Hold, u.t("settings.remoteInput.modeHold")),
                ],
                &config.mode,
                |d, v| d.remote_config(|cfg| cfg.mode = v),
            ));
        }
        if state.service.running {
            body.push(u.heading("settings.remoteInput.urlLabel"));
            for (i, url) in state.service.urls.iter().enumerate() {
                let target = url.clone();
                body.push(u.row(vec![
                    u.document(url).grow(),
                    u.icon(("remote", i), "common.copy", "copy", move |d| {
                        d.effects.push(Effect::Copy(target.clone()))
                    }),
                ]))
            }
            if let Some(fingerprint) = state.service.fingerprint.clone() {
                body.push(u.heading("settings.remoteInput.certFingerprintLabel"));
                body.push(u.row(vec![
                    u.document(&fingerprint).grow(),
                    u.icon(
                        "copy-fingerprint",
                        "settings.remoteInput.certFingerprintCopy",
                        "copy",
                        move |d| d.effects.push(Effect::Copy(fingerprint.clone())),
                    ),
                ]));
                body.push(u.hint("settings.remoteInput.certVerifyHint"))
            } else {
                body.push(u.hint("settings.remoteInput.certFingerprintUnavailable"))
            }
            body.push(u.button("desktop.restartService", Button::Secondary, |d| {
                d.remote_action(RemoteCommand::Restart)
            }));
        } else {
            body.push(u.hint("settings.remoteInput.waitingStart"))
        }
        for device in &state.service.devices {
            let id = device.id;
            body.push(u.row(vec![
                u.text(&device.name, 14., Weight::Medium, u.p.ink).grow(),
                u.tap(
                    ("revoke", id),
                    u.t("settings.remoteInput.revoke"),
                    Kind::Button(Button::Destructive),
                    move |d| {
                        d.confirm(
                            "settings.remoteInput.revoke",
                            "settings.remoteInput.revokeConfirm",
                            move |d| d.remote_action(RemoteCommand::Revoke(id)),
                        )
                    },
                ),
            ]))
        }
        if !state.service.devices.is_empty() {
            body.push(u.button(
                "settings.remoteInput.forgetDevices",
                Button::Destructive,
                |d| {
                    d.confirm(
                        "settings.remoteInput.forgetDevices",
                        "settings.remoteInput.forgetDevicesConfirm",
                        |d| d.remote_action(RemoteCommand::ForgetAll),
                    );
                },
            ));
        }
        match &state.state {
            Some(RemoteState::Offline | RemoteState::Pairing { .. }) => {
                if let Some((_, pin)) = &state.pin
                    && !state.checking_service
                    && !state.checking_state
                {
                    body.push(u.heading("settings.remoteInput.pinLabel"));
                    body.push(u.text(
                        String::from_utf8_lossy(&pin.0).into_owned(),
                        22.,
                        Weight::Semibold,
                        u.p.ink,
                    ));
                    if let Some(RemoteState::Pairing { expires_at, .. }) = state.state {
                        body.push(u.text(
                            u.count(
                                "common.durationSeconds",
                                expires_at.0.saturating_sub(u.env.uptime.0) / 1_000_000_000,
                            ),
                            13.,
                            Weight::Medium,
                            u.p.muted,
                        ));
                    }
                } else if state.failed {
                    body.push(u.button(
                        "emptyStates.tryAgain",
                        Button::Secondary,
                        Self::request_pin,
                    ))
                } else if state.pending.is_some() || state.checking_service || state.checking_state
                {
                    body.push(u.loading())
                }
            }
            Some(
                RemoteState::Paired(id)
                | RemoteState::Streaming {
                    source: RemoteSession { peer: id, .. },
                    ..
                },
            ) => {
                let id = *id;
                body.push(u.text(
                    u.count("vaultSync.deviceNumber", id.0),
                    15.,
                    Weight::Medium,
                    u.p.ink,
                ));
                body.push(u.button(
                    "settings.remoteInput.disconnect",
                    Button::Secondary,
                    move |d| d.remote_action(RemoteCommand::Disconnect(id)),
                ));
            }
            None => body.push(u.loading()),
        }
        vec![self.settings_rows(u, body)]
    }
}
