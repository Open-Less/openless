use super::controls::row;
use crate::{ui as design, View};
use egui::{Button, RichText, Ui};
use serde_json::Value;
use std::time::{Duration, Instant};

const MIC: &str = "check_microphone_permission";
const PLUGIN: &str = "get_linux_input_plugin_status";
const GLOBAL: &str = "get_linux_global_shortcuts_status";
const ACCESS: &str = "get_linux_text_access_status";
const IBUS: &str = "get_linux_ibus_status";
const PORTAL: &str = "get_linux_remote_desktop_status";
const NETWORK: &str = "check_network";
const LIVE: &[&str] = &[GLOBAL, ACCESS, IBUS, PORTAL];
const CHECKS: &[&str] = &[MIC, PLUGIN, GLOBAL, ACCESS, IBUS, PORTAL, NETWORK];

#[derive(Default)]
pub(super) struct Permissions {
    next_refresh: Option<Instant>,
    pending: Option<(&'static str, &'static str)>,
}

impl Permissions {
    pub(super) fn leave(&mut self) {
        self.next_refresh = None;
    }

    fn refresh(&mut self, ui: &Ui, view: &mut View<'_>) {
        // Reads never request desktop consent. Reconcile both successful and
        // rejected writes, including grants revoked by the desktop itself.
        let now = Instant::now();
        let first = self.next_refresh.is_none();
        let mut refresh = Vec::new();
        if let Some((command, status)) = self.pending {
            if !view.busy(command) {
                self.pending = None;
                if matches!(status, PORTAL | IBUS) {
                    refresh.extend([IBUS, PORTAL]);
                } else {
                    refresh.push(status);
                }
            }
        }
        if self.next_refresh.is_none_or(|deadline| deadline <= now) {
            self.next_refresh = Some(now + Duration::from_secs(5));
            refresh.extend_from_slice(if first { CHECKS } else { LIVE });
        }
        for &key in CHECKS {
            if refresh.contains(&key) && !view.data(key).is_null() {
                view.actions.invalidate.push(key);
                ui.ctx().request_repaint();
            } else {
                view.read(key);
            }
        }
        if let Some(deadline) = self.next_refresh {
            ui.ctx()
                .request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, reopen: &mut bool) {
        self.refresh(ui, view);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(view.t("settings.permissions.title")).font(design::semibold(14.0)),
            );
            let label = view.t("desktopGuide.reopen");
            let size = ui
                .painter()
                .layout_no_wrap(
                    label.into(),
                    design::medium(14.0),
                    ui.visuals().text_color(),
                )
                .size();
            ui.add_space(
                (ui.available_size_before_wrap().x
                    - size.x
                    - 2.0 * ui.spacing().button_padding.x
                    - 3.0)
                    .max(0.0),
            );
            if ui
                .add(Button::new(label).frame(false))
                .on_hover_text(view.t("desktopGuide.reopenHint"))
                .clicked()
            {
                *reopen = true;
                ui.ctx().request_repaint();
            }
        });
        ui.scope(|ui| self.rows(ui, view));
        ui.add_space(20.0);
    }

    fn rows(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let zh = view.locale.starts_with("zh");
        ui.spacing_mut().item_spacing.y = 0.0;
        self.setting(
            ui,
            view,
            MIC,
            view.t("settings.permissions.micLabel"),
            None,
            |this, ui, view, data| {
                let state = data.as_str().unwrap_or_default();
                badge(
                    ui,
                    state == "granted",
                    view.t(match state {
                        "granted" => "settings.permissions.granted",
                        "denied" | "restricted" => "settings.permissions.denied",
                        "noDevice" => "settings.permissions.micNoDevice",
                        "notApplicable" => "settings.permissions.notApplicable",
                        _ => "settings.permissions.indeterminate",
                    }),
                );
                match state {
                    "granted" | "notApplicable" => {}
                    "noDevice" => retry(ui, view, MIC),
                    "denied" | "restricted" => {
                        if button(
                            ui,
                            view.t("settings.permissions.openSystem"),
                            !view.busy("open_system_settings"),
                        ) {
                            view.run(
                                "open_system_settings",
                                serde_json::json!({"pane":"microphone"}),
                                &[MIC],
                            );
                        }
                        retry(ui, view, MIC);
                    }
                    _ => this.run(
                        ui,
                        view,
                        MIC,
                        "request_microphone_permission",
                        view.t("settings.permissions.grant"),
                    ),
                }
            },
        );
        let plugin = if zh {
            "Fcitx5 输入法插件"
        } else {
            "Fcitx5 input plugin"
        };
        let hint = if zh {
            "只读检测，不会启动或切换输入法。插件不可用时自动尝试其他输入方式。"
        } else {
            "Checks Fcitx5 without starting or switching input methods. Other input methods are used when needed."
        };
        self.setting(ui, view, PLUGIN, plugin, Some(hint), |_, ui, view, data| {
            let ready = data["insertionReady"] == true && data["hotkeysReady"] == true;
            let (cn, en) = if ready {
                ("已就绪", "Ready")
            } else if data["installed"] != true {
                ("未安装", "Not installed")
            } else if data["daemonRunning"] != true {
                ("未运行", "Not running")
            } else if data["loaded"] != true {
                ("未加载", "Not loaded")
            } else {
                ("需重载插件", "Reload required")
            };
            badge(ui, ready, if zh { cn } else { en });
            if button(
                ui,
                if zh { "重新检测" } else { "Check again" },
                !view.loading(PLUGIN),
            ) {
                view.actions.invalidate.push(PLUGIN);
            }
        });
        let global = if zh {
            "桌面全局快捷键"
        } else {
            "Desktop global shortcuts"
        };
        let hint = if zh {
            "由 Wayland 桌面授权全局快捷键。已授权动作由桌面接管，避免与 Fcitx5 重复触发。"
        } else {
            "Authorize shortcuts through the Wayland desktop. Authorized actions take precedence over Fcitx5."
        };
        self.setting(
            ui,
            view,
            GLOBAL,
            global,
            Some(hint),
            |this, ui, view, data| {
                let enabled = data["enabled"] == true;
                let count = data["shortcuts"].as_array().map_or(0, Vec::len);
                if enabled {
                    badge(
                        ui,
                        true,
                        &format!("{} ({count})", view.t("settings.permissions.granted")),
                    );
                    this.run(
                        ui,
                        view,
                        GLOBAL,
                        "disable_linux_global_shortcuts",
                        view.t("settings.shortcuts.disable"),
                    );
                } else {
                    let status = match (data["reauthorizationRequired"] == true, zh) {
                        (true, true) => "需重新授权",
                        (true, false) => "Reauthorization required",
                        (false, true) => "未启用",
                        (false, false) => "Not enabled",
                    };
                    badge(ui, false, status);
                    this.run(
                        ui,
                        view,
                        GLOBAL,
                        "enable_linux_global_shortcuts",
                        view.t("settings.permissions.grant"),
                    );
                }
            },
        );
        let access = if zh {
            "辅助功能文本目标"
        } else {
            "Accessibility text targets"
        };
        let hint = if zh {
            "通过 AT-SPI 在非 Fcitx5 文本框中插入文本和编辑整个字段，排除密码框。"
        } else {
            "Use AT-SPI for insertion and full-field editing outside Fcitx5. Password fields are excluded."
        };
        self.setting(
            ui,
            view,
            ACCESS,
            access,
            Some(hint),
            |this, ui, view, data| {
                let enabled = data["enabled"] == true;
                let (cn, en) = if enabled {
                    ("已启用", "Enabled")
                } else {
                    ("未启用", "Not enabled")
                };
                badge(ui, enabled, if zh { cn } else { en });
                if enabled {
                    this.run(
                        ui,
                        view,
                        ACCESS,
                        "disable_linux_text_access",
                        view.t("settings.shortcuts.disable"),
                    );
                } else {
                    this.run(
                        ui,
                        view,
                        ACCESS,
                        "enable_linux_text_access",
                        view.t("settings.shortcuts.enable"),
                    );
                }
            },
        );
        let ibus = if zh {
            "IBus 输入引擎"
        } else {
            "IBus input engine"
        };
        let hint = if zh {
            "注册后请在 IBus 中手动选择 OpenLess。只向已验证的非敏感输入框提交文本。"
        } else {
            "After registration, select OpenLess manually in IBus. Only verified, non-sensitive fields accept text."
        };
        self.setting(ui, view, IBUS, ibus, Some(hint), |this, ui, view, data| {
            let registered = data["registered"] == true;
            let selected = data["selected"] == true;
            let (cn, en) = if selected {
                ("目标已验证", "Verified target")
            } else if registered {
                ("已注册，等待目标", "Registered, awaiting target")
            } else {
                ("未注册", "Not registered")
            };
            badge(ui, selected, if zh { cn } else { en });
            if registered {
                this.run(
                    ui,
                    view,
                    IBUS,
                    "disable_linux_ibus",
                    view.t("settings.shortcuts.disable"),
                );
            } else {
                this.run(
                    ui,
                    view,
                    IBUS,
                    "enable_linux_ibus",
                    if zh {
                        "注册引擎"
                    } else {
                        "Register engine"
                    },
                );
            }
        });
        let portal = if zh {
            "Portal 键盘授权"
        } else {
            "Portal keyboard access"
        };
        let hint = if zh {
            "手动授权后仍需验证 AT-SPI 文本目标。请先解锁安全凭据库以保存恢复令牌。"
        } else {
            "Keyboard access requires explicit consent and a verified AT-SPI target. Unlock the secure vault to save the restore token."
        };
        self.setting(
            ui,
            view,
            PORTAL,
            portal,
            Some(hint),
            |this, ui, view, data| {
                let enabled = data["enabled"] == true;
                let (cn, en) = if enabled {
                    ("会话已授权", "Session authorized")
                } else {
                    ("未授权", "Not authorized")
                };
                badge(ui, enabled, if zh { cn } else { en });
                if enabled && data["restoreTokenStored"] != true {
                    badge(
                        ui,
                        false,
                        if zh {
                            "令牌未持久保存"
                        } else {
                            "Grant not persisted"
                        },
                    );
                }
                ui.add_enabled_ui(!enabled, |ui| {
                    this.run(
                        ui,
                        view,
                        PORTAL,
                        "enable_linux_remote_desktop",
                        if zh {
                            "授权键盘"
                        } else {
                            "Authorize keyboard"
                        },
                    );
                });
                this.run(
                    ui,
                    view,
                    PORTAL,
                    "disable_linux_remote_desktop",
                    if zh {
                        "停用并忘记授权"
                    } else {
                        "Disable and forget grant"
                    },
                );
            },
        );
        self.setting(
            ui,
            view,
            NETWORK,
            view.t("settings.permissions.networkLabel"),
            None,
            |_, ui, view, data| {
                let online = data["online"] == true;
                if let Some(ms) = data["latencyMs"].as_u64() {
                    ui.weak(format!("{ms} ms"));
                }
                badge(
                    ui,
                    online,
                    view.t(if online {
                        "settings.permissions.networkOk"
                    } else {
                        "settings.permissions.networkOffline"
                    }),
                );
                if !online {
                    retry(ui, view, NETWORK);
                }
            },
        );
    }

    fn setting(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        key: &'static str,
        label: &str,
        hint: Option<&str>,
        content: impl FnOnce(&mut Self, &mut Ui, &mut View<'_>, &Value),
    ) {
        let data = view.data(key);
        let busy =
            self.pending.is_some_and(|(_, status)| status == key) || data["authorizing"] == true;
        ui.push_id(key, |ui| {
            row(ui, label, hint, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if busy || (view.loading(key) && data.is_null()) {
                        ui.spinner();
                        ui.weak(view.t("settings.permissions.checking"));
                    } else if data.is_null() {
                        ui.weak(view.t("common.operationFailed"));
                        retry(ui, view, key);
                    } else {
                        content(self, ui, view, data);
                    }
                });
                if let Some(error) = data["error"].as_str().filter(|value| !value.is_empty()) {
                    ui.add(egui::Label::new(RichText::new(error).weak().small()).wrap());
                }
            });
        });
    }

    fn run(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        key: &'static str,
        command: &'static str,
        label: &str,
    ) {
        if button(
            ui,
            label,
            self.pending.is_none()
                && !view.busy(command)
                && !view.loading(key)
                && !view.actions.invalidate.contains(&key),
        ) {
            self.pending = Some((command, key));
            view.run(command, Value::Null, &[]);
        }
    }
}

fn button(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let response = ui.add_enabled(
        enabled,
        Button::new(RichText::new(label).font(design::medium(13.0)))
            .frame(false)
            .wrap(),
    );
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response.clicked()
}

fn retry(ui: &mut Ui, view: &mut View<'_>, key: &'static str) {
    if button(ui, view.t("common.retry"), !view.loading(key)) {
        view.actions.invalidate.push(key);
    }
}

fn badge(ui: &mut Ui, active: bool, label: &str) {
    let color = if active {
        if ui.visuals().dark_mode {
            egui::Color32::from_rgb(74, 222, 128)
        } else {
            egui::Color32::from_rgb(21, 128, 61)
        }
    } else {
        design::secondary(ui)
    };
    let fill = if active {
        color.gamma_multiply(0.16)
    } else {
        ui.visuals().faint_bg_color
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .corner_radius(14)
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(12.0).color(color));
        });
}
