use crate::{
    actions::Field,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{RemoteInputConfig, RemotePairedDevice, credentials::SecretValue};

#[derive(Default)]
pub(super) struct Remote {
    config: Option<(bool, u16, &'static str)>,
    applying: bool,
    pin: Option<SecretValue>,
    pending: bool,
    generation: u64,
    pub(super) error: Option<String>,
    /// LAN addresses from `list_local_ips`; fills the QR payload / IP list
    /// when the status snapshot carries none (older host builds).
    ips: Vec<String>,
    ips_pending: bool,
    devices: Vec<RemotePairedDevice>,
    devices_request: u64,
    revoking: Option<String>,
    pin_error: Option<SharedString>,
}
impl Remote {
    pub(super) fn leave(&mut self) {
        self.pin = None;
        self.pin_error = None;
        self.pending = false;
        self.ips.clear();
        self.ips_pending = false;
        self.devices.clear();
        self.revoking = None;
        self.generation += 1;
    }
}

/// Core builds the payload; the UI encodes and paints it.
use openless_core::remote_pairing_qr_payload as pairing_qr_payload;

fn qr_matrix(payload: &str) -> Option<Vec<Vec<bool>>> {
    let code = qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    if width == 0 || colors.len() != width * width {
        return None;
    }
    Some(
        (0..width)
            .map(|y| {
                (0..width)
                    .map(|x| colors[y * width + x] == qrcode::Color::Dark)
                    .collect()
            })
            .collect(),
    )
}

/// Renders a QR module matrix on a canvas (quiet zone included, dark runs
/// coalesced into single quads). Paper stays light in both themes so phone
/// cameras can scan it regardless of the desktop dark-mode setting.
fn qr_code_view(matrix: Vec<Vec<bool>>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let paper = Hsla::from(rgb(0xffffff));
            let ink = Hsla::from(rgb(0x111111));
            w.paint_quad(fill(bounds, paper));
            let n = matrix.len();
            if n == 0 {
                return;
            }
            let quiet = 4f32;
            let cells = n as f32 + quiet * 2.;
            let cell =
                (f32::from(bounds.size.width) / cells).min(f32::from(bounds.size.height) / cells);
            let ox = bounds.origin.x + px((f32::from(bounds.size.width) - cell * cells) / 2.);
            let oy = bounds.origin.y + px((f32::from(bounds.size.height) - cell * cells) / 2.);
            for (y, row) in matrix.iter().enumerate() {
                let mut run_start: Option<usize> = None;
                for x in 0..=row.len() {
                    let dark = x < row.len() && row[x];
                    match (dark, run_start) {
                        (true, None) => run_start = Some(x),
                        (false, Some(start)) => {
                            let origin = point(
                                ox + px((start as f32 + quiet) * cell),
                                oy + px((y as f32 + quiet) * cell),
                            );
                            w.paint_quad(fill(
                                Bounds::new(origin, size(px((x - start) as f32 * cell), px(cell))),
                                ink,
                            ));
                            run_start = None;
                        }
                        _ => {}
                    }
                }
            }
        },
    )
    .size(px(168.))
    .rounded(dp(10.))
    .flex_shrink_0()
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
                s.load_pairing_code(false, cx);
            },
        );
    }
    /// 在本机页面打开且服务运行时拉取多网卡 IP 与已配对设备（与配对码同一生命周期）。
    pub(super) fn load_remote_aux(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Settings
            || self.settings.sub != "phone"
            || !self.prefs.remote_input_enabled
        {
            return;
        }
        let core = self.desktop.core.clone();
        let running = core
            .services()
            .remote_input
            .status()
            .is_ok_and(|s| s.running);
        if !running {
            return;
        }
        let state = &mut self.settings.remote;
        let generation = state.generation;
        let load_ips = !state.ips_pending && state.ips.is_empty();
        state.ips_pending |= load_ips;
        // A new status event supersedes any outstanding device snapshot.
        state.devices_request += 1;
        let request = state.devices_request;
        if load_ips {
            let api = core.services().remote_input.clone();
            self.work(
                cx,
                async move { Ok(api.list_local_ips().await?) },
                move |s, result, _cx| {
                    let state = &mut s.settings.remote;
                    if state.generation == generation {
                        state.ips_pending = false;
                        if let Ok(ips) = result {
                            state.ips = ips;
                        }
                    }
                },
            );
        }
        let api = core.services().remote_input.clone();
        self.work(
            cx,
            async move { Ok(api.paired_devices().await?) },
            move |s, result, _cx| {
                let state = &mut s.settings.remote;
                if state.generation == generation && state.devices_request == request {
                    if let Ok(devices) = result {
                        state.devices = devices;
                    }
                }
            },
        );
    }
    fn allow_remote_clipboard(
        &mut self,
        device: String,
        connection: openless_core::SessionId,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let api = self.desktop.core.services().remote_input.clone();
        self.work(
            cx,
            async move {
                api.set_device_clipboard_sync(&device, connection, enabled).await?;
                Ok(())
            },
            |s, result, cx| {
                if let Err(error) = result { s.toast(error.to_string(), true, cx); }
                s.load_remote_aux(cx);
            },
        );
    }

    pub(super) fn revoke_remote_device(
        &mut self,
        device_id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self.settings.remote.revoking.is_some() {
            return;
        }
        self.settings.remote.revoking = Some(device_id.clone());
        let core = self.desktop.core.clone();
        let generation = self.settings.remote.generation;
        let toast_name = name;
        self.work(
            cx,
            async move {
                core.services()
                    .remote_input
                    .revoke_paired_device(&device_id)
                    .await?;
                Ok(())
            },
            move |s, result, cx| {
                let state = &mut s.settings.remote;
                if state.generation != generation {
                    return;
                }
                state.revoking = None;
                match result {
                    Ok(()) => {
                        s.load_remote_aux(cx);
                        s.toast(
                            s.lang.fmt(
                                "settings.remoteInput.deviceRevoked",
                                &[("name", toast_name)],
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(error) => s.toast(error.to_string(), true, cx),
                }
            },
        );
    }
    pub(super) fn load_pairing_code(&mut self, renew: bool, cx: &mut Context<Self>) {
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
        let state = &mut self.settings.remote;
        if state.pending || (!renew && state.pin.is_some()) {
            return;
        }
        state.pending = true;
        let generation = state.generation;
        self.work(
            cx,
            async move {
                let api = &core.services().remote_input;
                if renew {
                    api.regenerate_pairing_pin().await?
                }
                Ok(api.read_pairing_pin().await?)
            },
            move |s, result, cx| {
                let state = &mut s.settings.remote;
                if state.generation != generation {
                    return;
                }
                state.pending = false;
                match result {
                    Ok(pin) => {
                        state.pin = Some(pin);
                        state.pin_error = None;
                    }
                    Err(error) => {
                        state.pin_error = Some(error.to_string().into());
                    }
                }
                let _ = cx;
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
        let mut card = self
            .group_card("settings.remoteInput.title")
            .child(self.switch_row(
                "/remoteInputEnabled",
                "settings.remoteInput.enableLabel",
                "settings.remoteInput.enableDesc",
                v.remote_input_enabled,
                cx,
            ))
            .child(self.setting("settings.remoteInput.portLabel", "", port));
        if !v.remote_input_enabled {
            return card.child(paragraph(
                self.t("settings.remoteInput.securityHint"),
                13.,
                p.muted,
            ));
        } else if let Some(reason) = &state.error {
            return card.child(self.empty_failed(
                "remote-input-failed",
                EmptySize::Card,
                ErrorScope::RemoteInput,
                reason,
                state.applying,
                self.click(cx, |s, _, cx| {
                    s.settings.remote.error = None;
                    s.update_remote(cx);
                }),
            ));
        }
        let status = self.desktop.core.services().remote_input.status();
        let Ok(status) = status else {
            return card.child(paragraph(
                self.t("settings.remoteInput.waitingStart"),
                13.,
                p.muted,
            ));
        };
        if !status.running {
            return card.child(paragraph(
                self.t(if status.starting || state.applying {
                    "settings.remoteInput.starting"
                } else {
                    "settings.remoteInput.waitingStart"
                }),
                13.,
                p.muted,
            ));
        }
        let pin = state
            .pin
            .as_ref()
            .map(|pin| pin.expose_secret().to_owned())
            .unwrap_or_else(|| "…".into());
        // --- 监听 / mDNS / 多网卡状态 + 配对二维码 ---
        // Status values use the same left-aligned stacked layout as the LAN
        // address row. They must not go through `setting()`, whose
        // right-hand control column (max 67% width, justified to the far
        // right) squeezes long values into a narrow column and wraps them
        // character-by-character at narrow window widths.
        let mut lan_ips: Vec<String> = Vec::new();
        let mut seen_ip = std::collections::BTreeSet::new();
        for ip in status.local_ips.iter().chain(state.ips.iter()) {
            let ip = ip.trim().trim_matches(['[', ']']);
            if !ip.is_empty() && seen_ip.insert(ip.to_owned()) {
                lan_ips.push(ip.to_owned());
            }
        }
        let qr = state
            .pin
            .as_ref()
            .filter(|_| !state.pending && (!lan_ips.is_empty() || !status.urls.is_empty()))
            .and_then(|pin| {
                qr_matrix(&pairing_qr_payload(
                    &status,
                    pin.expose_secret(),
                    &state.ips,
                ))
            })
            .map(qr_code_view);
        let listen_text = self.lang.fmt(
            "settings.remoteInput.listenRunning",
            &[
                ("port", status.port.to_string()),
                ("count", status.connection_count.to_string()),
            ],
        );
        let mdns_text = if status.mdns_advertised {
            self.lang.fmt(
                "settings.remoteInput.mdnsOn",
                &[(
                    "service",
                    status
                        .mdns_service_type
                        .clone()
                        .unwrap_or_else(|| openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE.into()),
                )],
            )
        } else {
            self.t("settings.remoteInput.mdnsOff")
        };
        let ips_text = if lan_ips.is_empty() {
            self.t("settings.remoteInput.noLanIp").to_string()
        } else {
            lan_ips.join("  ·  ")
        };
        let status_row = |label_key: &str, value: Div| {
            col()
                .gap(dp(4.))
                .py(dp(6.))
                .child(label(self.t(label_key), 14., p.text))
                .child(value)
        };
        card = card
            .child(status_row(
                "settings.remoteInput.listenStateLabel",
                row()
                    .gap(dp(8.))
                    .items_center()
                    .child(
                        div()
                            .size(px(9.))
                            .rounded_full()
                            .bg(p.green)
                            .flex_shrink_0(),
                    )
                    .child(paragraph(listen_text, 13., p.text).flex_1().min_w_0()),
            ))
            .child(status_row(
                "settings.remoteInput.mdnsLabel",
                paragraph(
                    mdns_text,
                    13.,
                    if status.mdns_advertised {
                        p.text
                    } else {
                        p.muted
                    },
                ),
            ))
            .child(status_row(
                "settings.remoteInput.lanIpsLabel",
                paragraph(ips_text, 13., p.text),
            ))
            .child(self.setting(
                "settings.remoteInput.qrTitle",
                "settings.remoteInput.qrHint",
                {
                    let mut controls = row().gap(dp(14.)).items_center();
                    if let Some(qr) = qr {
                        controls = controls.child(qr);
                    }
                    controls.child(
                        p.button("refresh-qr", self.t("settings.remoteInput.refreshQr"))
                            .on_press(self.click(cx, |s, _, cx| s.load_pairing_code(true, cx))),
                    )
                },
            ));
        // --- 已配对设备（一对一）---
        card = card.child(paragraph(
            self.t("settings.remoteInput.devicesTitle"),
            13.,
            p.ink,
        ));
        if state.devices.is_empty() {
            card = card.child(paragraph(
                self.t("settings.remoteInput.noDevices"),
                13.,
                p.muted,
            ));
        }
        for device in &state.devices {
            let zh = self.lang.code.starts_with("zh");
            let connection = device.connection_id.filter(|id| {
                cfg!(target_os = "linux") && device.connected
                    && self.desktop.core.services().remote_input.clipboard_capable(*id)
            });
            let status_text = if device.connected {
                self.t("settings.remoteInput.deviceConnected")
            } else {
                self.t("settings.remoteInput.deviceOffline")
            };
            card = card.child(
                col()
                    .gap(dp(6.))
                    .py(dp(8.))
                    .child(
                        row()
                            .gap(dp(10.))
                            .items_center()
                            .child(label(device.name.clone(), 14., p.text))
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(if device.connected { p.green } else { p.idle })
                                    .flex_shrink_0(),
                            )
                            .child(paragraph(status_text, 12., p.muted))
                            .child(paragraph(device.peer.clone(), 12., p.muted)),
                    )
                    .child(self.setting(
                        "settings.remoteInput.clipboardSyncLabel",
                        "",
                        if let Some(connection) = connection {
                            let did = device.id.clone();
                            let enabled = device.clipboard_sync;
                            let label = match (zh, enabled) {
                                (true, true) => "已允许 · 关闭",
                                (true, false) => "允许本次手动传输",
                                (false, true) => "Allowed · Turn off",
                                (false, false) => "Allow manual transfers",
                            };
                            p.button(SharedString::from(format!("clipboard:{connection}")), SharedString::from(label))
                                .on_press(self.click(cx, move |s, w, cx| {
                                    if enabled {
                                        s.allow_remote_clipboard(did.clone(), connection, false, cx);
                                        return;
                                    }
                                    let id = did.clone();
                                    let message = if zh {
                                        "仅本次连接：手机可手动覆盖电脑剪贴板，或读取允许后新复制的文本。请勿复制密码等隐私内容。断开后自动关闭。"
                                    } else {
                                        "This phone can manually overwrite your clipboard or fetch text copied after approval. Avoid copying secrets. Access ends on disconnect."
                                    };
                                    s.dialog(s.t("settings.remoteInput.clipboardSyncLabel"), SharedString::from(message),
                                        SharedString::from(label), vec![], w, cx, move |s, _, _, cx| {
                                            s.confirmed(cx);
                                            s.allow_remote_clipboard(id.clone(), connection, true, cx);
                                        })
                                })).into_any_element()
                        } else if cfg!(target_os = "linux") {
                            p.badge(match (zh, device.connected) {
                                (true, false) => "请先连接手机",
                                (true, true) => "请更新手机端并重连",
                                (false, false) => "Connect your phone first",
                                (false, true) => "Update the phone app and reconnect",
                            }).into_any_element()
                        } else {
                            p.badge(self.t("common.comingSoon")).into_any_element()
                        },
                    )),
            );
            let did = device.id.clone();
            let dname = device.name.clone();
            let revoke_busy = state.revoking.as_deref() == Some(device.id.as_str());
            card = card.child(
                row().gap(dp(10.)).child(
                    p.button(
                        SharedString::from(format!("revoke:{}", device.id)),
                        self.t("settings.remoteInput.revokeDevice"),
                    )
                    .when(revoke_busy, |button| button.opacity(0.5))
                    .on_press(self.click(cx, move |s, w, cx| {
                        let did = did.clone();
                        let dname = dname.clone();
                        let title = s.t("settings.remoteInput.revokeDevice");
                        let message = s.lang.fmt(
                            "settings.remoteInput.revokeDeviceConfirm",
                            &[("name", dname.clone())],
                        );
                        s.dialog(
                            title,
                            message,
                            s.t("settings.remoteInput.revokeDevice"),
                            vec![],
                            w,
                            cx,
                            move |s, _, _, cx| {
                                s.confirmed(cx);
                                s.revoke_remote_device(did.clone(), dname.clone(), cx);
                            },
                        )
                    })),
                ),
            );
        }
        // --- 旧版配置项（保留兼容，作为下方次级区块）---
        // 新版配对流程（二维码 + 已配对设备管理 + 监听 / mDNS / 局域网地址）
        // 在上方优先展示；这里保留旧版的访问网址、根证书 SHA-256 指纹、
        // 旧配对码与默认录音方式，确保依赖手动复制网址 / 信任证书 /
        // 输入配对码的旧流程不丢失。
        let mut legacy = col()
            .gap(dp(8.))
            .mt(dp(6.))
            .p(dp(12.))
            .rounded(dp(14.))
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .child(paragraph(
                self.t("settings.remoteInput.certHint"),
                12.,
                p.muted,
            ));
        legacy = legacy.child(self.option_row(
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
            legacy = legacy
                .child(
                    self.setting(
                        "settings.remoteInput.certFingerprintLabel",
                        "",
                        p.tool(
                            "copy-sha",
                            "copy",
                            self.t("settings.remoteInput.certFingerprintCopy"),
                        )
                        .on_press(self.click(cx, move |s, _, cx| s.copy(hash.to_uppercase(), cx))),
                    ),
                )
                .child(
                    paragraph(formatted, 13., p.text)
                        .p(dp(12.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.bg),
                )
                .child(
                    paragraph(self.t("settings.remoteInput.certVerifyHint"), 12., p.muted)
                        .pt(dp(7.)),
                )
                .child(paragraph(
                    self.t("settings.remoteInput.certProfileHint"),
                    12.,
                    p.muted,
                ));
        } else {
            legacy = legacy.child(paragraph(
                self.t("settings.remoteInput.certFingerprintUnavailable"),
                13.,
                p.red,
            ));
        }
        if status.urls_stale {
            legacy = legacy.child(
                row()
                    .gap(dp(10.))
                    .child(paragraph(self.t("settings.remoteInput.urlsStale"), 13., p.red).flex_1())
                    .child(
                        p.button("remote-restart", self.t("desktop.restartService"))
                            .on_press(self.click(cx, |s, _, cx| {
                                s.settings.remote.config = None;
                                s.update_remote(cx);
                            })),
                    ),
            );
        }
        for (i, url) in status.urls.into_iter().enumerate() {
            let link = format!("{}/cert.mobileconfig", url.trim_end_matches('/'));
            legacy = legacy.child(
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
                            .on_press(self.click(cx, move |s, _, cx| s.copy(link.clone(), cx))),
                        ),
                ),
            );
        }
        // 旧配对码（手动输入配对路径；二维码是上方的新版主路径）。
        legacy = legacy.child(status_row(
            "settings.remoteInput.pinLabel",
            row()
                .gap(dp(12.))
                .items_center()
                .child(label(pin.clone(), 18., p.ink).font_weight(FontWeight::SEMIBOLD))
                .child(
                    p.button("renew", self.t("settings.remoteInput.regeneratePin"))
                        .on_press(self.click(cx, |s, _, cx| s.load_pairing_code(true, cx))),
                ),
        ));
        legacy = legacy.child(paragraph(
            self.t("settings.remoteInput.certTrustWarning"),
            13.,
            p.muted,
        ));
        legacy = legacy.child(crate::motion::Disclosure {
            id: "remote-pin-error".into(),
            body: state.pin_error.clone().map(|err| {
                row()
                    .w_full()
                    .gap(dp(10.))
                    .child(paragraph(err, 12.5, p.red).flex_1())
                    .child(
                        p.button("retry-pin", self.t("emptyStates.tryAgain"))
                            .on_press(self.click(cx, |s, _, cx| s.load_pairing_code(false, cx))),
                    )
            }),
        });
        card = card.child(legacy);
        card.child(paragraph(
            self.t("settings.remoteInput.securityHint"),
            13.,
            p.muted,
        ))
    }
}
