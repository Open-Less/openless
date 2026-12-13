#[path = "appearance.rs"]
mod appearance;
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

    pub(super) fn capsule(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.recording.capsuleGroupTitle"), |ui| {
            self.toggle(
                ui,
                view,
                "/showCapsule",
                "settings.recording.capsuleLabel",
                Some("settings.recording.capsuleDesc"),
            );
            ui.add_enabled_ui(view.prefs()["showCapsule"] == true, |ui| {
                if cfg!(any(windows, target_os = "macos")) {
                    let mut choices = vec![(
                        "cursorScreen",
                        "settings.recording.capsuleDisplayCursorScreen",
                    )];
                    if cfg!(windows) {
                        choices.extend([
                            (
                                "primaryScreen",
                                "settings.recording.capsuleDisplayPrimaryScreen",
                            ),
                            (
                                "foregroundWindowScreen",
                                "settings.recording.capsuleDisplayForegroundWindowScreen",
                            ),
                        ]);
                    }
                    choices.push(("allScreens", "settings.recording.capsuleDisplayAllScreens"));
                    self.choice(
                        ui,
                        view,
                        "/capsuleDisplayMode",
                        "settings.recording.capsuleDisplayModeLabel",
                        &choices,
                    );
                }
                self.choice(
                    ui,
                    view,
                    "/capsuleStyle",
                    "settings.recording.capsuleStyleLabel",
                    &[
                        ("classic", "settings.recording.capsuleStyleClassic"),
                        ("siri", "settings.recording.capsuleStyleSiri"),
                    ],
                );
                self.toggle(
                    ui,
                    view,
                    "/capsuleTranscriptEnabled",
                    "settings.recording.capsuleTranscriptLabel",
                    Some("settings.recording.capsuleTranscriptDesc"),
                );
                if view.prefs()["capsuleTranscriptEnabled"] == true {
                    self.number(
                        ui,
                        view,
                        "/capsuleTranscriptFontSize",
                        "settings.recording.capsuleTranscriptFontSize",
                        12.0,
                        20.0,
                        true,
                    );
                }
            });
        });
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

    pub(super) fn text_input(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let caps = view.data("get_platform_capabilities");
        if caps["supportsVoiceEdit"] == true {
            group(
                ui,
                view.t("settings.selectionWorkspace.title"),
                true,
                |ui| {
                    row(
                        ui,
                        view.t("voiceEdit.title"),
                        Some(view.t("voiceEdit.description")),
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let mut enabled = view.prefs()["voiceEditEnabled"] == true;
                                if switch(ui, view.t("voiceEdit.title"), &mut enabled) {
                                    view.edit("/voiceEditEnabled", json!(enabled));
                                }
                                #[cfg(target_os = "linux")]
                                self.linux_voice_edit.action(ui, view, enabled);
                                #[cfg(not(target_os = "linux"))]
                                {
                                    let can_open = view.prefs()["voiceEditEnabled"] == true
                                        && enabled
                                        && !view.busy("voice_edit_window_open");
                                    let open = ui.add_enabled(
                                        can_open,
                                        egui::Button::new(view.t("voiceEdit.openPanel")).wrap(),
                                    );
                                    #[cfg(feature = "desktop-qa")]
                                    crate::qa::button(
                                        ui.ctx(),
                                        view.t("voiceEdit.openPanel"),
                                        &open,
                                    );
                                    if open.clicked() {
                                        view.run("voice_edit_window_open", json!({}), &[]);
                                    }
                                }
                            });
                            #[cfg(target_os = "linux")]
                            self.linux_voice_edit.notice(ui, view);
                        },
                    );
                    self.toggle(
                        ui,
                        view,
                        "/selectionVoiceEnabled",
                        "settings.selectionWorkspace.voiceEnable",
                        Some("settings.selectionWorkspace.hint"),
                    );
                    if view.prefs()["selectionVoiceEnabled"] == true {
                        row(
                            ui,
                            view.t("settings.selectionWorkspace.extraControls"),
                            Some(view.t("settings.selectionWorkspace.extraControlsDesc")),
                            |ui| {
                                if ui
                                    .button(view.t("settings.selectionWorkspace.openExtraControls"))
                                    .clicked()
                                {
                                    self.open_selection_controls();
                                }
                            },
                        );
                    } else {
                        self.navigation.selection_open = false;
                    }
                },
            );
            if self.navigation.selection_open {
                self.selection_controls(ui, view);
            }
        } else {
            self.navigation.selection_open = false;
        }
        if caps["supportsDesktopHotkey"] == false {
            return;
        }
        card(ui, view.t("settings.recording.insertGroupTitle"), |ui| {
            self.insertion(ui, view)
        });
        card(ui, view.t("settings.recording.startupGroupTitle"), |ui| {
            view.read("plugin:autostart|is_enabled");
            let autostart = view.data("plugin:autostart|is_enabled").as_bool();
            ui.add_enabled_ui(
                autostart.is_some()
                    && !view.busy("plugin:autostart|enable")
                    && !view.busy("plugin:autostart|disable"),
                |ui| {
                    let mut enabled = autostart.unwrap_or(false);
                    if ui
                        .checkbox(&mut enabled, view.t("settings.recording.startupAtBoot"))
                        .changed()
                    {
                        view.run(
                            if enabled {
                                "plugin:autostart|enable"
                            } else {
                                "plugin:autostart|disable"
                            },
                            json!({}),
                            &["plugin:autostart|is_enabled"],
                        );
                    }
                },
            );
            self.toggle(
                ui,
                view,
                "/startMinimized",
                "settings.recording.startMinimizedLabel",
                Some(if cfg!(target_os = "linux") {
                    "settings.recording.startMinimizedDescLinux"
                } else {
                    "settings.recording.startMinimizedDesc"
                }),
            );
            self.toggle(
                ui,
                view,
                "/autoUpdateCheck",
                "settings.recording.autoUpdateCheckLabel",
                Some("settings.recording.autoUpdateCheckDesc"),
            );
        });
    }

    fn insertion(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.toggle(
            ui,
            view,
            "/insertAtCurrentCursor",
            "settings.recording.insertAtCurrentCursorLabel",
            Some("settings.recording.insertAtCurrentCursorDesc"),
        );
        let clipboard =
            view.data("get_platform_capabilities")["supportsClipboardPasteInsertion"] != false;
        ui.add_enabled_ui(clipboard, |ui| {
            self.toggle(
                ui,
                view,
                "/restoreClipboardAfterPaste",
                "settings.recording.restoreClipboardLabel",
                Some("settings.recording.restoreClipboardDesc"),
            );
            if !cfg!(target_os = "macos") {
                let mut plain = cfg!(windows) && view.prefs()["pasteShortcut"] == "shiftInsert";
                ui.add_enabled_ui(!plain, |ui| {
                    let normal = [
                        ("ctrlV", "settings.recording.pasteShortcutCtrlV"),
                        ("ctrlShiftV", "settings.recording.pasteShortcutCtrlShiftV"),
                    ];
                    self.choice(
                        ui,
                        view,
                        "/pasteShortcut",
                        "settings.recording.pasteShortcutLabel",
                        if plain {
                            &[("shiftInsert", "settings.recording.pasteShortcutShiftInsert")]
                        } else {
                            &normal
                        },
                    );
                });
                if cfg!(windows)
                    && row(
                        ui,
                        view.t("settings.recording.plainTextInsertionLabel"),
                        Some(view.t("settings.recording.plainTextInsertionDesc")),
                        |ui| {
                            switch(
                                ui,
                                view.t("settings.recording.plainTextInsertionLabel"),
                                &mut plain,
                            )
                        },
                    )
                {
                    view.edit(
                        "/pasteShortcut",
                        json!(if plain { "shiftInsert" } else { "ctrlV" }),
                    );
                }
            }
        });
        if !clipboard {
            ui.weak(view.t("common.comingSoon"));
        }
        if cfg!(target_os = "windows") {
            self.choice(
                ui,
                view,
                "/windowsInsertionMode",
                "settings.recording.windowsInsertionModeLabel",
                &[
                    ("tsf", "settings.recording.windowsInsertionModeTsf"),
                    (
                        "sendInput",
                        "settings.recording.windowsInsertionModeSendInput",
                    ),
                    ("paste", "settings.recording.windowsInsertionModePaste"),
                ],
            );
            if view.prefs()["windowsInsertionMode"] == "sendInput"
                || (view.prefs()["windowsInsertionMode"].is_null()
                    && view.prefs()["windowsSendInputInsertionOnly"] == true)
            {
                self.choice(
                    ui,
                    view,
                    "/windowsSendInputNewlineMode",
                    "settings.recording.windowsSendInputNewlineModeLabel",
                    &[
                        (
                            "enter",
                            "settings.recording.windowsSendInputNewlineModeEnter",
                        ),
                        (
                            "shiftEnter",
                            "settings.recording.windowsSendInputNewlineModeShiftEnter",
                        ),
                        ("crLf", "settings.recording.windowsSendInputNewlineModeCrLf"),
                    ],
                );
            }
            self.toggle(
                ui,
                view,
                "/allowNonTsfInsertionFallback",
                "settings.recording.allowNonTsfFallbackLabel",
                Some("settings.recording.allowNonTsfFallbackDesc"),
            );
        }
        if cfg!(target_os = "macos") && view.prefs()["streamingInsert"] == true {
            self.choice(
                ui,
                view,
                "/macosNewlineMode",
                "settings.recording.macosNewlineModeLabel",
                &[
                    ("auto", "settings.recording.macosNewlineModeAuto"),
                    (
                        "shiftReturn",
                        "settings.recording.macosNewlineModeShiftReturn",
                    ),
                    ("lineFeed", "settings.recording.macosNewlineModeLineFeed"),
                    ("return", "settings.recording.macosNewlineModeReturn"),
                ],
            );
        }
        self.toggle(
            ui,
            view,
            "/streamingInsert",
            "settings.advanced.streamingInsertLabel",
            Some("settings.advanced.streamingInsertDesc"),
        );
        ui.add_enabled_ui(view.prefs()["streamingInsert"] == true, |ui| {
            self.toggle(
                ui,
                view,
                "/streamingInsertSaveClipboard",
                "settings.advanced.streamingInsertSaveClipboardLabel",
                Some("settings.advanced.streamingInsertSaveClipboardHint"),
            );
        });
    }

    pub(super) fn remote(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.remoteInput.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/remoteInputEnabled",
                "settings.remoteInput.enableLabel",
                Some("settings.remoteInput.enableDesc"),
            );
            self.number(
                ui,
                view,
                "/remoteInputPort",
                "settings.remoteInput.portLabel",
                1.0,
                65535.0,
                true,
            );
            self.choice(
                ui,
                view,
                "/remoteInputDefaultMode",
                "settings.remoteInput.defaultModeLabel",
                &[
                    ("toggle", "settings.remoteInput.modeToggle"),
                    ("hold", "settings.remoteInput.modeHold"),
                ],
            );
            view.query(
                "settings_remote_status",
                "get_remote_input_status",
                json!({}),
            );
            let status = view.data("settings_remote_status").clone();
            if status["starting"] == true {
                ui.label(view.t("settings.remoteInput.starting"));
            } else if status["running"] == true {
                ui.label(view.t("settings.remoteInput.urlLabel"));
                if let Some(urls) = status["urls"].as_array() {
                    for url in urls.iter().filter_map(Value::as_str) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(url);
                            if ui.small_button(view.t("common.copy")).clicked() {
                                ui.ctx().copy_text(format!(
                                    "{url}\n{}: {}",
                                    view.t("settings.remoteInput.pinLabel"),
                                    status["pin"].as_str().unwrap_or_default()
                                ));
                            }
                            let verified =
                                status["caFingerprintSha256"].as_str().is_some_and(|value| {
                                    value.len() == 64
                                        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                                });
                            if ui
                                .add_enabled(
                                    verified,
                                    egui::Button::new(view.t("settings.remoteInput.certSetupLink")),
                                )
                                .clicked()
                            {
                                ui.ctx().copy_text(format!(
                                    "{}/cert.mobileconfig",
                                    url.trim_end_matches('/')
                                ));
                            }
                        });
                    }
                }
                if status["urlsStale"] == true {
                    ui.small(view.t("settings.remoteInput.urlsStale"));
                }
                ui.label(view.t("settings.remoteInput.pinLabel"));
                ui.monospace(status["pin"].as_str().unwrap_or_default());
                if ui
                    .add_enabled(
                        !view.busy("regenerate_remote_pin"),
                        egui::Button::new(view.t("settings.remoteInput.regeneratePin")),
                    )
                    .clicked()
                {
                    view.run(
                        "regenerate_remote_pin",
                        json!({}),
                        &["settings_remote_status"],
                    );
                }
                ui.label(view.t("settings.remoteInput.certFingerprintLabel"));
                if let Some(fingerprint) = status["caFingerprintSha256"].as_str().filter(|value| {
                    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                }) {
                    ui.label(fingerprint);
                    if ui
                        .button(view.t("settings.remoteInput.certFingerprintCopy"))
                        .clicked()
                    {
                        ui.ctx().copy_text(fingerprint.to_owned());
                    }
                    ui.small(view.t("settings.remoteInput.certVerifyHint"));
                } else {
                    ui.small(view.t("settings.remoteInput.certFingerprintUnavailable"));
                }
            }
            if ui
                .add_enabled(
                    !view.busy("get_remote_input_status"),
                    egui::Button::new(view.t("emptyStates.tryAgain")),
                )
                .clicked()
            {
                view.run(
                    "get_remote_input_status",
                    json!({}),
                    &["settings_remote_status"],
                );
            }
            ui.small(view.t("settings.remoteInput.securityHint"));
        });
    }

    pub(super) fn privacy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        #[cfg(target_os = "linux")]
        self.linux_permissions
            .show(ui, view, &mut self.reopen_guide);
        #[cfg(not(target_os = "linux"))]
        card(ui, view.t("settings.permissions.title"), |ui| {
            if ui
                .button(view.t("desktopGuide.reopen"))
                .on_hover_text(view.t("desktopGuide.reopenHint"))
                .clicked()
            {
                self.reopen_guide = true;
                ui.ctx().request_repaint();
            }
            if view.data("get_platform_capabilities")["supportsDesktopHotkey"] == true {
                view.read("get_hotkey_status");
                ui.horizontal_wrapped(|ui| {
                    ui.label(view.t("settings.permissions.hotkeyLabel"));
                    ui.strong(
                        view.t(match view.data("get_hotkey_status")["state"].as_str() {
                            Some("installed") => "settings.permissions.hotkeyInstalled",
                            Some("starting") => "settings.permissions.hotkeyStarting",
                            Some("failed") => "settings.permissions.hotkeyFailed",
                            _ => "settings.permissions.checking",
                        }),
                    );
                    if ui.small_button(view.t("desktopGuide.recheck")).clicked() {
                        view.actions.invalidate.push("get_hotkey_status");
                    }
                });
            }
            Self::permission(
                ui,
                view,
                "settings.permissions.micLabel",
                "check_microphone_permission",
                "request_microphone_permission",
                "microphone",
            );
            if cfg!(target_os = "macos") {
                Self::permission(
                    ui,
                    view,
                    "settings.permissions.accLabel",
                    "check_accessibility_permission",
                    "request_accessibility_permission",
                    "accessibility",
                );
            }
        });
        card(ui, view.t("settings.dataStorage.title"), |ui| {
            self.number(
                ui,
                view,
                "/historyRetentionDays",
                "settings.recording.historyRetentionLabel",
                0.0,
                365.0,
                true,
            );
            self.number(
                ui,
                view,
                "/historyMaxEntries",
                "settings.recording.historyMaxEntriesLabel",
                5.0,
                200.0,
                true,
            );
            self.number(
                ui,
                view,
                "/polishContextWindowMinutes",
                "settings.recording.polishContextWindowLabel",
                0.0,
                60.0,
                true,
            );
            if ui
                .add_enabled(
                    !view.busy("clear_history"),
                    egui::Button::new(view.t("common.clear")),
                )
                .clicked()
            {
                view.confirm(
                    view.t("history.confirmClearLocal").to_owned(),
                    "clear_history",
                    json!({}),
                    &["list_history", "history", "get_activity_stats"],
                );
            }
        });
    }

    pub(super) fn cursor_context(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(
            ui,
            view.t("settings.advancedPages.cursorContextTitle"),
            |ui| {
                self.toggle(
                    ui,
                    view,
                    "/cursorContextEnabled",
                    "settings.dataStorage.cursorContextLabel",
                    Some("settings.dataStorage.cursorContextDesc"),
                );
                self.toggle(
                    ui,
                    view,
                    "/vocabularyLearningEnabled",
                    "settings.vocabularyLearning.enabled",
                    Some("settings.vocabularyLearning.description"),
                );
                if cfg!(windows) {
                    self.choice(
                        ui,
                        view,
                        "/vocabularyLearningSettings/suggestionPosition",
                        "settings.vocabularyLearning.suggestionPosition",
                        &[
                            ("nearInput", "settings.vocabularyLearning.positionNearInput"),
                            (
                                "bottomRight",
                                "settings.vocabularyLearning.positionBottomRight",
                            ),
                        ],
                    );
                }
                if view.prefs()["vocabularyLearningEnabled"] == true {
                    if ui
                        .add_enabled(
                            !view.busy("update_setting_fields"),
                            egui::Button::new(view.t("settings.vocabularyLearning.reset")),
                        )
                        .clicked()
                    {
                        view.edit("/vocabularyLearningSettings",json!({"observationSeconds":60,"suggestionSeconds":10,"maxPhraseChars":12,"suggestionPosition":"nearInput"}));
                    }
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/observationSeconds",
                        "settings.vocabularyLearning.observationSeconds",
                        10.0,
                        60.0,
                        true,
                    );
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/suggestionSeconds",
                        "settings.vocabularyLearning.suggestionSeconds",
                        5.0,
                        60.0,
                        true,
                    );
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/maxPhraseChars",
                        "settings.vocabularyLearning.maxPhraseChars",
                        2.0,
                        32.0,
                        true,
                    );
                }
                self.toggle(
                    ui,
                    view,
                    "/expressionLearningEnabled",
                    "settings.expressionLearning.enabled",
                    Some("settings.expressionLearning.description"),
                );
            },
        );
    }

    pub(super) fn polish_strategy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(
            ui,
            view.t("settings.advancedPages.polishStrategyTitle"),
            |ui| {
                self.number(
                    ui,
                    view,
                    "/polishSkipMaxChars",
                    "settings.recording.polishSkipMaxCharsLabel",
                    0.0,
                    10000.0,
                    true,
                );
                self.toggle(
                    ui,
                    view,
                    "/polishStrategyEnabled",
                    "settings.recording.polishStrategyEnabledLabel",
                    Some("settings.recording.polishStrategyEnabledDesc"),
                );
                if view.prefs()["polishStrategyEnabled"] == true {
                    ui.small(view.t("settings.recording.polishStrategyScriptDesc"));
                    self.text(
                        ui,
                        view,
                        "/polishStrategyScript",
                        "settings.recording.polishStrategyScriptLabel",
                        true,
                    );
                }
            },
        );
    }

    pub(super) fn network(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.network.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/useSystemProxy",
                "settings.network.useSystemProxyLabel",
                Some("settings.network.useSystemProxyDesc"),
            );
        });
    }

    pub(super) fn debug(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.debug.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/recordAudioForDebug",
                "settings.recording.recordAudioForDebugLabel",
                Some("settings.recording.recordAudioForDebugDesc"),
            );
            if view.prefs()["recordAudioForDebug"] == true {
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveProcessed",
                    "settings.recording.debugArchiveProcessedLabel",
                    Some("settings.recording.debugArchiveProcessedDesc"),
                );
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveRaw",
                    "settings.recording.debugArchiveRawLabel",
                    Some("settings.recording.debugArchiveRawDesc"),
                );
            }
            self.number(
                ui,
                view,
                "/audioRecordingMaxEntries",
                "settings.recording.audioRecordingMaxEntriesLabel",
                1.0,
                10000.0,
                true,
            );
        });
    }

    pub(super) fn audio(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.recording.dsp.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/echoCancellationEnabled",
                "settings.recording.echoCancellationLabel",
                Some("settings.recording.echoCancellationDesc"),
            );
            self.toggle(
                ui,
                view,
                "/audioEnhancementEnabled",
                "settings.recording.audioEnhancementLabel",
                Some("settings.recording.audioEnhancementDesc"),
            );
            self.choice(
                ui,
                view,
                "/audioDsp/aecMode",
                "settings.recording.dsp.aec",
                &[
                    ("off", "settings.recording.dsp.aecOff"),
                    ("light", "settings.recording.dsp.aecLight"),
                    ("model", "settings.recording.dsp.aecModel"),
                ],
            );
            self.choice(
                ui,
                view,
                "/audioDsp/noiseReduction",
                "settings.recording.dsp.noise",
                &[
                    ("off", "settings.recording.dsp.off"),
                    ("rnnoise", "RNNoise"),
                    ("purevox", "PureVox 6"),
                    ("spectral", "settings.recording.dsp.spectral"),
                ],
            );
            self.number(
                ui,
                view,
                "/audioDsp/noiseStrength",
                "settings.recording.dsp.strength",
                0.0,
                100.0,
                true,
            );
            self.number(
                ui,
                view,
                "/audioDsp/gainDb",
                "settings.recording.dsp.gain",
                -50.0,
                50.0,
                true,
            );
            self.toggle(
                ui,
                view,
                "/audioDsp/agcEnabled",
                "settings.recording.dsp.agc",
                None,
            );
            if view.prefs().pointer("/audioDsp/agcEnabled") == Some(&Value::Bool(true)) {
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcTarget",
                    "settings.recording.dsp.target",
                    0.0,
                    100.0,
                    true,
                );
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcAttack",
                    "settings.recording.dsp.attack",
                    1.0,
                    100.0,
                    true,
                );
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcDecay",
                    "settings.recording.dsp.decay",
                    1.0,
                    100.0,
                    true,
                );
            }
            self.toggle(
                ui,
                view,
                "/audioDsp/vadEnabled",
                "settings.recording.dsp.vad",
                Some("settings.recording.dsp.vadHint"),
            );
            self.number(
                ui,
                view,
                "/audioDsp/vadThresholdDb",
                "settings.recording.dsp.threshold",
                -100.0,
                0.0,
                true,
            );
            self.number(
                ui,
                view,
                "/audioDsp/dereverbLevel",
                "settings.recording.dsp.dereverb",
                0.0,
                100.0,
                true,
            );
            self.toggle(
                ui,
                view,
                "/audioDsp/equalizerEnabled",
                "settings.recording.dsp.equalizer",
                None,
            );
            self.number(
                ui,
                view,
                "/audioDsp/equalizerPreampDb",
                "settings.recording.dsp.preamp",
                -20.0,
                20.0,
                true,
            );
            if view.prefs().pointer("/audioDsp/equalizerEnabled") == Some(&Value::Bool(true)) {
                for (pointer, frequency) in [
                    ("/audioDsp/equalizerBandsDb/0", "31 Hz"),
                    ("/audioDsp/equalizerBandsDb/1", "63 Hz"),
                    ("/audioDsp/equalizerBandsDb/2", "125 Hz"),
                    ("/audioDsp/equalizerBandsDb/3", "250 Hz"),
                    ("/audioDsp/equalizerBandsDb/4", "500 Hz"),
                    ("/audioDsp/equalizerBandsDb/5", "1 kHz"),
                    ("/audioDsp/equalizerBandsDb/6", "2 kHz"),
                    ("/audioDsp/equalizerBandsDb/7", "4 kHz"),
                    ("/audioDsp/equalizerBandsDb/8", "8 kHz"),
                    ("/audioDsp/equalizerBandsDb/9", "16 kHz"),
                ] {
                    ui.label(frequency);
                    self.number(
                        ui,
                        view,
                        pointer,
                        "settings.recording.dsp.equalizer",
                        -15.0,
                        15.0,
                        true,
                    );
                }
            }
            let order = view
                .prefs()
                .pointer("/audioDsp/processingOrder")
                .and_then(Value::as_array)
                .cloned();
            if let Some(order) = order {
                ui.collapsing(view.t("settings.recording.dsp.order"), |ui| {
                    for (index, stage) in order.iter().enumerate() {
                        let label = match stage.as_str() {
                            Some("acousticEchoCancellation") => "settings.recording.dsp.aec",
                            Some("noiseReduction") => "settings.recording.dsp.noise",
                            Some("dereverb") => "settings.recording.dsp.dereverb",
                            Some("equalizer") => "settings.recording.dsp.equalizer",
                            Some("amplifier") => "settings.recording.dsp.gain",
                            Some("agc") => "settings.recording.dsp.agc",
                            Some("vad") => "settings.recording.dsp.vad",
                            _ => continue,
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(view.t(label));
                            for (offset, title) in [
                                (-1_isize, "settings.recording.dsp.up"),
                                (1, "settings.recording.dsp.down"),
                            ] {
                                let target = index
                                    .checked_add_signed(offset)
                                    .filter(|target| *target < order.len());
                                if ui
                                    .add_enabled(
                                        target.is_some() && !view.busy("update_setting_fields"),
                                        egui::Button::new(view.t(title)),
                                    )
                                    .clicked()
                                {
                                    if let Some(target) = target {
                                        let mut next = order.clone();
                                        next.swap(index, target);
                                        view.edit("/audioDsp/processingOrder", json!(next));
                                    }
                                }
                            }
                        });
                    }
                });
            }
        });
    }

    pub(super) fn about(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.about_resources(ui, view);
        view.read("get_platform_capabilities");
        if view.data("get_platform_capabilities")["supportsAutoUpdate"] == true {
            card(ui, view.t("settings.about.autoUpdateSectionTitle"), |ui| {
                self.toggle(
                    ui,
                    view,
                    "/autoUpdateCheck",
                    "settings.recording.autoUpdateCheckLabel",
                    Some("settings.recording.autoUpdateCheckDesc"),
                );
                view.read("get_update_channel");
                let mut beta = view.data("get_update_channel").as_str() == Some("beta");
                ui.add_enabled_ui(
                    view.data("get_update_channel").is_string() && !view.busy("set_update_channel"),
                    |ui| {
                        if ui
                            .checkbox(&mut beta, view.t("settings.about.betaChannelToggleLabel"))
                            .changed()
                        {
                            view.run(
                                "set_update_channel",
                                json!({"channel":if beta {"beta"} else {"stable"}}),
                                &["get_update_channel", "get_settings_snapshot"],
                            );
                        }
                    },
                );
            });
        }
    }
}
