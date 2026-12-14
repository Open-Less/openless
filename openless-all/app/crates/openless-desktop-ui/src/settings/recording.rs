use serde_json::{json, Value};

use super::{
    controls::{card, group, row, switch},
    Settings,
};

impl Settings {
    pub(super) fn recording(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let desktop = cfg!(target_os = "linux")
            || view.data("get_platform_capabilities")["supportsDesktopHotkey"] == true;
        group(
            ui,
            view.t("settings.recording.captureGroupTitle"),
            true,
            |ui| {
                if desktop {
                    let label = view.t("settings.recording.hotkeyLabel");
                    let width = ui.available_width();
                    let text_width = ui
                        .painter()
                        .layout_no_wrap(
                            label.to_owned(),
                            egui::FontId::proportional(14.0),
                            ui.visuals().text_color(),
                        )
                        .size()
                        .x;
                    ui.add_space(12.0);
                    if width >= 432.0 && text_width < width - 220.0 {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x =
                                ((width * 0.34).clamp(190.0, 280.0) + 16.0 - text_width).max(12.0);
                            self.dictation_shortcut(ui, view);
                        });
                    } else {
                        self.dictation_shortcut(ui, view);
                    }
                    ui.add_space(12.0);
                    self.choice(
                        ui,
                        view,
                        "/hotkey/mode",
                        "settings.recording.modeLabel",
                        &[
                            ("toggle", "settings.recording.modeToggle"),
                            ("hold", "settings.recording.modeHold"),
                            ("auto", "settings.recording.modeAuto"),
                        ],
                    );
                    if view.prefs()["hotkey"]["mode"] == "toggle" {
                        self.toggle(
                            ui,
                            view,
                            "/silenceAutoStopEnabled",
                            "settings.recording.silenceAutoStopLabel",
                            Some("settings.recording.silenceAutoStopDesc"),
                        );
                        if view.prefs()["silenceAutoStopEnabled"] == true {
                            row(
                                ui,
                                view.t("settings.recording.silenceAutoStopSecondsLabel"),
                                None,
                                |ui| {
                                    let current = view.prefs()["silenceAutoStopSeconds"]
                                        .as_f64()
                                        .unwrap_or(3.0);
                                    let label = |value: f64| {
                                        view.t("settings.recording.silenceAutoStopSecondsValue")
                                            .replace("{{value}}", &value.to_string())
                                    };
                                    let mut selected = current;
                                    egui::ComboBox::from_id_salt("silence-delay")
                                        .width(ui.available_width().min(200.0))
                                        .truncate()
                                        .selected_text(label(current))
                                        .show_ui(ui, |ui| {
                                            for value in [1.0, 1.5, 2.0, 3.0, 4.0, 5.0] {
                                                ui.selectable_value(
                                                    &mut selected,
                                                    value,
                                                    label(value),
                                                );
                                            }
                                        });
                                    if selected != current {
                                        view.edit("/silenceAutoStopSeconds", json!(selected));
                                    }
                                },
                            );
                        }
                    }
                }
                row(
                    ui,
                    view.t("settings.recording.microphoneLabel"),
                    Some(view.t("settings.recording.microphoneDesc")),
                    |ui| self.microphone(ui, view),
                );
            },
        );
        group(
            ui,
            view.t("settings.recording.recognitionGroupTitle"),
            true,
            |ui| {
                self.toggle(
                    ui,
                    view,
                    "/stableTranscriptionEnabled",
                    "settings.recording.stableTranscriptionLabel",
                    Some("settings.recording.stableTranscriptionDesc"),
                );
                if desktop && cfg!(any(windows, target_os = "linux")) {
                    self.toggle(
                        ui,
                        view,
                        "/lowLatencyDictationEnabled",
                        "settings.recording.lowLatencyDictationLabel",
                        Some(if cfg!(windows) {
                            "settings.recording.lowLatencyDictationDesc"
                        } else {
                            "settings.recording.linuxEarlyCaptureDesc"
                        }),
                    );
                    if cfg!(windows) {
                        self.toggle(
                            ui,
                            view,
                            "/voiceActivationEnabled",
                            "settings.recording.voiceActivationLabel",
                            Some("settings.recording.voiceActivationDesc"),
                        );
                        if view.prefs()["voiceActivationEnabled"] == true {
                            if crate::services::models_available(view)
                                && ui
                                    .button(view.t("settings.providers.localAsrManage"))
                                    .clicked()
                            {
                                self.open(Some(crate::services::MODELS));
                                ui.ctx().request_repaint();
                            }
                            self.toggle(
                                ui,
                                view,
                                "/voiceActivationHotkeyLinked",
                                "settings.recording.voiceActivationHotkeyLinked",
                                Some("settings.recording.voiceActivationHotkeyLinkedDesc"),
                            );
                            self.toggle(
                                ui,
                                view,
                                "/voiceActivationWakeEnabled",
                                "settings.recording.voiceActivationWakeEnabled",
                                None,
                            );
                            if view.prefs()["voiceActivationWakeEnabled"] == true {
                                self.text(
                                    ui,
                                    view,
                                    "/voiceActivationWakePhrase",
                                    "settings.recording.voiceActivationWakePhrase",
                                    false,
                                );
                            }

                            self.toggle(
                                ui,
                                view,
                                "/voiceActivationFinishEnabled",
                                "settings.recording.voiceActivationFinishEnabled",
                                None,
                            );
                            if view.prefs()["voiceActivationFinishEnabled"] == true {
                                self.text(
                                    ui,
                                    view,
                                    "/voiceActivationFinishPhrase",
                                    "settings.recording.voiceActivationFinishPhrase",
                                    false,
                                );
                            }

                            self.toggle(
                                ui,
                                view,
                                "/voiceActivationTimeoutEnabled",
                                "settings.recording.voiceActivationTimeoutEnabled",
                                None,
                            );
                            if view.prefs()["voiceActivationTimeoutEnabled"] == true {
                                self.number(
                                    ui,
                                    view,
                                    "/voiceActivationTimeoutSeconds",
                                    "settings.recording.voiceActivationTimeoutSeconds",
                                    5.0,
                                    300.0,
                                    true,
                                );
                            }
                        }
                    } else {
                        row(
                            ui,
                            view.t("settings.recording.voiceActivationLabel"),
                            Some(view.t("settings.recording.voiceActivationDesc")),
                            |ui| {
                                ui.weak(view.t("common.comingSoon"));
                            },
                        );
                    }
                }
                self.toggle(
                    ui,
                    view,
                    "/muteDuringRecording",
                    "settings.recording.muteDuringRecordingLabel",
                    Some("settings.recording.muteDuringRecordingDesc"),
                );
                row(
                    ui,
                    view.t("settings.recording.audioCueLabel"),
                    Some(view.t("settings.recording.audioCueDesc")),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let mut enabled = view.prefs()["audioCueOnRecord"] == true;
                            let changed = ui
                                .add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                                    switch(
                                        ui,
                                        view.t("settings.recording.audioCueLabel"),
                                        &mut enabled,
                                    )
                                })
                                .inner;
                            if changed {
                                view.edit("/audioCueOnRecord", json!(enabled));
                            }
                            let preview = ui.add_enabled(
                                !view.busy("preview_recording_cue"),
                                egui::Button::new(view.t("settings.recording.audioCuePreview"))
                                    .wrap(),
                            );
                            #[cfg(feature = "desktop-qa")]
                            crate::qa::button(
                                ui.ctx(),
                                view.t("settings.recording.audioCuePreview"),
                                &preview,
                            );
                            if preview.clicked() {
                                view.run("preview_recording_cue", json!({}), &[]);
                            }
                        });
                    },
                );
            },
        );
    }

    fn microphone(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        const PERMISSION: &str = "check_microphone_permission";
        const DEVICES: &str = "list_microphone_devices";
        const REQUEST: &str = "request_microphone_permission";
        view.read(PERMISSION);
        let focused = ui.input(|input| input.focused);
        let focus_id = ui.make_persistent_id("microphone-focus");
        let resumed = ui.ctx().data_mut(|data| {
            let previous = data.get_temp::<bool>(focus_id);
            data.insert_temp(focus_id, focused);
            previous == Some(false) && focused
        });
        if resumed {
            view.actions.invalidate.extend([PERMISSION, DEVICES]);
            ui.ctx().request_repaint();
        }
        let status = view.data(PERMISSION).as_str();
        if !matches!(status, Some("granted" | "notApplicable")) {
            if view.loading(PERMISSION) || view.busy(REQUEST) {
                ui.spinner();
                return;
            }
            let denied = matches!(status, Some("denied" | "restricted"));
            let retry = status.is_none() || status == Some("noDevice");
            if status == Some("noDevice") {
                ui.weak(view.t("emptyStates.noAccess.micMissingTitle"));
            }
            let label = if retry {
                "emptyStates.tryAgain"
            } else if denied {
                "settings.permissions.openSystem"
            } else {
                "settings.permissions.grant"
            };
            if ui.button(view.t(label)).clicked() {
                if retry {
                    view.actions.invalidate.extend([PERMISSION, DEVICES]);
                    ui.ctx().request_repaint();
                } else if denied {
                    view.run(
                        "open_system_settings",
                        json!({"pane":"microphone"}),
                        &[PERMISSION, DEVICES],
                    );
                } else {
                    view.run(REQUEST, json!({}), &[PERMISSION, DEVICES]);
                }
            }
            return;
        }
        view.read(DEVICES);
        let Some(devices) = view.data(DEVICES).as_array() else {
            if view.loading(DEVICES) {
                ui.spinner();
            } else if ui.button(view.t("emptyStates.tryAgain")).clicked() {
                view.actions.invalidate.push(DEVICES);
                ui.ctx().request_repaint();
            }
            return;
        };
        let previous = view.prefs()["microphoneDeviceName"]
            .as_str()
            .unwrap_or_default();
        let default = view.t("settings.recording.microphoneDefault");
        let names = devices
            .iter()
            .filter_map(|item| item["name"].as_str())
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>();
        let selected = if names.contains(&previous) {
            previous
        } else {
            default
        };
        let mut next = previous;
        let result = egui::ComboBox::from_id_salt("microphone")
            .width(ui.available_width().min(200.0))
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut next, "", default);
                for name in names {
                    ui.selectable_value(&mut next, name, name);
                }
            });
        if result.response.clicked() && result.inner.is_some() && !view.loading(DEVICES) {
            view.actions.invalidate.push(DEVICES);
            ui.ctx().request_repaint();
        }
        if next != previous {
            view.edit("/microphoneDeviceName", Value::from(next));
        }
    }

    pub(super) fn recording_translation(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("shiftTranslation.title"), |ui| {
            let previous = view.prefs()["translationShiftTapCount"]
                .as_u64()
                .unwrap_or(1);
            let mut selected = previous;
            let count_label = |count: u64| {
                view.t(if count == 1 {
                    "shiftTranslation.times_one"
                } else {
                    "shiftTranslation.times_other"
                })
                .replace("{{count}}", &count.to_string())
            };
            ui.label(view.t("shiftTranslation.count"));
            ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                egui::ComboBox::from_id_salt("shift-translation-count")
                    .selected_text(count_label(previous))
                    .show_ui(ui, |ui| {
                        let mut counts = vec![1, 2, 3, previous];
                        counts.sort_unstable();
                        counts.dedup();
                        for count in counts {
                            ui.selectable_value(&mut selected, count, count_label(count));
                        }
                    });
            });
            if selected != previous {
                view.edit("/translationShiftTapCount", json!(selected));
            }
            ui.small(view.t("shiftTranslation.scope"));
        });
    }
}
