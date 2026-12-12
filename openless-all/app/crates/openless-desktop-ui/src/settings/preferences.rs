use serde_json::{json, Value};

use super::{controls::card, Settings};

impl Settings {
    pub(super) fn recording(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.recording.captureGroupTitle"), |ui| {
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
            view.read("list_microphone_devices");
            let devices = view.data("list_microphone_devices").clone();
            let previous = view.prefs()["microphoneDeviceName"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let mut selected = previous.clone();
            ui.label(view.t("settings.recording.microphoneLabel"));
            ui.add_enabled_ui(
                devices.is_array() && !view.busy("update_setting_fields"),
                |ui| {
                    egui::ComboBox::from_id_salt("microphone")
                        .width(ui.available_width().min(320.0))
                        .selected_text(if previous.is_empty() {
                            view.t("settings.recording.microphoneDefault")
                        } else {
                            &previous
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut selected,
                                String::new(),
                                view.t("settings.recording.microphoneDefault"),
                            );
                            if let Some(devices) = devices.as_array() {
                                for device in devices {
                                    if let Some(name) = device["name"].as_str() {
                                        ui.selectable_value(&mut selected, name.to_owned(), name);
                                    }
                                }
                            }
                        });
                },
            );
            if selected != previous {
                view.edit("/microphoneDeviceName", selected.into());
            }
            if ui
                .add_enabled(
                    !view.busy("list_microphone_devices"),
                    egui::Button::new(view.t("emptyStates.tryAgain")),
                )
                .clicked()
            {
                view.run(
                    "list_microphone_devices",
                    json!({}),
                    &["list_microphone_devices"],
                );
            }
            self.toggle(
                ui,
                view,
                "/silenceAutoStopEnabled",
                "settings.recording.silenceAutoStopLabel",
                Some("settings.recording.silenceAutoStopDesc"),
            );
            if view.prefs()["silenceAutoStopEnabled"] == true {
                self.number(
                    ui,
                    view,
                    "/silenceAutoStopSeconds",
                    "settings.recording.silenceAutoStopSecondsLabel",
                    0.5,
                    10.0,
                    false,
                );
            }
            self.toggle(
                ui,
                view,
                "/stableTranscriptionEnabled",
                "settings.recording.stableTranscriptionLabel",
                Some("settings.recording.stableTranscriptionDesc"),
            );
            self.toggle(
                ui,
                view,
                "/lowLatencyDictationEnabled",
                "settings.recording.lowLatencyDictationLabel",
                Some(if cfg!(target_os = "linux") {
                    "settings.recording.linuxEarlyCaptureDesc"
                } else {
                    "settings.recording.lowLatencyDictationDesc"
                }),
            );
            self.toggle(
                ui,
                view,
                "/muteDuringRecording",
                "settings.recording.muteDuringRecordingLabel",
                Some("settings.recording.muteDuringRecordingDesc"),
            );
            self.toggle(
                ui,
                view,
                "/audioCueOnRecord",
                "settings.recording.audioCueLabel",
                Some("settings.recording.audioCueDesc"),
            );
        });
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
                self.choice(
                    ui,
                    view,
                    "/capsuleDisplayMode",
                    "settings.recording.capsuleDisplayModeLabel",
                    &[
                        (
                            "cursorScreen",
                            "settings.recording.capsuleDisplayCursorScreen",
                        ),
                        (
                            "primaryScreen",
                            "settings.recording.capsuleDisplayPrimaryScreen",
                        ),
                        (
                            "foregroundWindowScreen",
                            "settings.recording.capsuleDisplayForegroundWindowScreen",
                        ),
                        ("allScreens", "settings.recording.capsuleDisplayAllScreens"),
                    ],
                );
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
        if !cfg!(target_os = "macos") {
            self.toggle(
                ui,
                view,
                "/restoreClipboardAfterPaste",
                "settings.recording.restoreClipboardLabel",
                Some("settings.recording.restoreClipboardDesc"),
            );
            self.choice(
                ui,
                view,
                "/pasteShortcut",
                "settings.recording.pasteShortcutLabel",
                &[
                    ("ctrlV", "settings.recording.pasteShortcutCtrlV"),
                    ("ctrlShiftV", "settings.recording.pasteShortcutCtrlShiftV"),
                    ("shiftInsert", "settings.recording.pasteShortcutShiftInsert"),
                ],
            );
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
            if view.prefs()["windowsInsertionMode"] == "sendInput" {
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
            self.toggle(
                ui,
                view,
                "/windowsCompositionInput",
                "settings.advanced.windowsCompositionInputLabel",
                Some("settings.advanced.windowsCompositionInputDesc"),
            );
        }
        if cfg!(target_os = "macos") {
            self.toggle(
                ui,
                view,
                "/macosCompositionInput",
                "settings.advanced.macosCompositionInputLabel",
                Some("settings.advanced.macosCompositionInputDesc"),
            );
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
                        ui.label(url);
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

    pub(crate) fn interface(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let snapshot = view.data(crate::INTERFACE);
        let prefs = &snapshot["preferences"];
        let current = prefs["locale"].as_str().unwrap_or("system");
        let scale = prefs["fontScale"].as_str().unwrap_or("large");
        let mut next = current;
        let mut next_scale = scale;
        let languages = [
            ("system", "settings.language.followSystem"),
            ("zh-CN", "settings.language.zh"),
            ("zh-TW", "settings.language.zhTW"),
            ("en", "settings.language.en"),
            ("ja", "settings.language.ja"),
            ("ko", "settings.language.ko"),
            ("es", "settings.language.es"),
            ("fr", "settings.language.fr"),
            ("de", "settings.language.de"),
        ];
        ui.add_enabled_ui(
            snapshot.is_object()
                && !view.busy(crate::SAVE_INTERFACE)
                && !view.loading(crate::INTERFACE),
            |ui| {
                card(ui, view.t("settings.language.title"), |ui| {
                    let label = languages
                        .iter()
                        .find(|(tag, _)| *tag == current)
                        .map_or("settings.language.followSystem", |(_, key)| *key);
                    egui::ComboBox::from_id_salt("interface-language")
                        .selected_text(view.t(label))
                        .show_ui(ui, |ui| {
                            for (tag, key) in languages {
                                ui.selectable_value(&mut next, tag, view.t(key));
                            }
                        });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("uiRefinement.fontSize"));
                        for (key, text) in [("small", "90%"), ("medium", "100%"), ("large", "110%")]
                        {
                            ui.selectable_value(&mut next_scale, key, text);
                        }
                    });
                });
            },
        );
        if current != next || scale != next_scale {
            view.run(
                crate::SAVE_INTERFACE,
                json!({
                    "locale":next, "fontScale":next_scale, "expectedRevision":snapshot["revision"]
                }),
                &[crate::INTERFACE],
            );
        }
    }

    pub(super) fn appearance(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.interface(ui, view);
        card(ui, view.t("settings.theme.title"), |ui| {
            self.choice(
                ui,
                view,
                "/themeMode",
                "settings.theme.label",
                &[
                    ("system", "settings.theme.system"),
                    ("light", "settings.theme.light"),
                    ("dark", "settings.theme.dark"),
                ],
            );
            self.toggle(
                ui,
                view,
                "/showOverviewActivityHeatmap",
                "settings.theme.activityHeatmapLabel",
                None,
            );
            self.toggle(
                ui,
                view,
                "/stackedRowLayout",
                "settings.theme.stackedRowLayoutLabel",
                Some("settings.theme.stackedRowLayoutDesc"),
            );
            self.toggle(
                ui,
                view,
                "/conservativeLayout",
                "settings.theme.conservativeLayoutLabel",
                Some("settings.theme.conservativeLayoutDesc"),
            );
        });
    }

    pub(super) fn privacy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.permissions.title"), |ui| {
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
                if view.prefs()["vocabularyLearningEnabled"] == true {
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
            self.toggle(
                ui,
                view,
                "/localAsrFallbackEnabled",
                "settings.advanced.localAsrFallbackLabel",
                Some("settings.advanced.localAsrFallbackDesc"),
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
        if cfg!(target_os = "windows") {
            card(
                ui,
                view.t("settings.recording.voiceActivationLabel"),
                |ui| {
                    self.toggle(
                        ui,
                        view,
                        "/voiceActivationEnabled",
                        "settings.recording.voiceActivationLabel",
                        Some("settings.recording.voiceActivationDesc"),
                    );
                    ui.add_enabled_ui(view.prefs()["voiceActivationEnabled"] == true, |ui| {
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
                        self.text(
                            ui,
                            view,
                            "/voiceActivationWakePhrase",
                            "settings.recording.voiceActivationWakePhrase",
                            false,
                        );
                        self.toggle(
                            ui,
                            view,
                            "/voiceActivationFinishEnabled",
                            "settings.recording.voiceActivationFinishEnabled",
                            None,
                        );
                        self.text(
                            ui,
                            view,
                            "/voiceActivationFinishPhrase",
                            "settings.recording.voiceActivationFinishPhrase",
                            false,
                        );
                        self.toggle(
                            ui,
                            view,
                            "/voiceActivationTimeoutEnabled",
                            "settings.recording.voiceActivationTimeoutEnabled",
                            None,
                        );
                        self.number(
                            ui,
                            view,
                            "/voiceActivationTimeoutSeconds",
                            "settings.recording.voiceActivationTimeoutSeconds",
                            5.0,
                            300.0,
                            true,
                        );
                    });
                },
            );
        }
    }

    pub(super) fn about(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, "OpenLess", |ui| {
            ui.label(view.t("settings.about.tagline"));
            ui.small(view.t("settings.about.privacyDesc"));
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to(
                    view.t("settings.about.source"),
                    "https://github.com/Open-Less/openless",
                );
            });
        });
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

    pub(crate) fn shortcuts(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.shortcuts.title"), |ui| {
            for (field, label, command, optional) in [
                (
                    "dictationHotkey",
                    "settings.shortcuts.startStop",
                    "set_dictation_hotkey",
                    false,
                ),
                (
                    "translationHotkey",
                    "translation.title",
                    "set_translation_hotkey",
                    false,
                ),
                (
                    "selectionPolishHotkey",
                    "settings.shortcuts.agentPolish",
                    "set_selection_polish_hotkey",
                    true,
                ),
                (
                    "quickNoteHotkey",
                    "settings.shortcuts.quickNote",
                    "set_quick_note_hotkey",
                    true,
                ),
                (
                    "skipAutoStyleHotkey",
                    "settings.shortcuts.skipAutoStyle",
                    "set_skip_auto_style_hotkey",
                    false,
                ),
                (
                    "switchStyleHotkey",
                    "settings.shortcuts.switchStyle",
                    "set_switch_style_hotkey",
                    true,
                ),
                (
                    "openAppHotkey",
                    "settings.shortcuts.openApp",
                    "set_open_app_hotkey",
                    true,
                ),
            ] {
                let Some(binding) = view.prefs().get(field).cloned() else {
                    continue;
                };
                if field == "skipAutoStyleHotkey" && cfg!(target_os = "linux") {
                    continue;
                }
                let success = view.success(command);
                if self
                    .shortcut_success
                    .insert(command, success)
                    .is_some_and(|previous| previous != success)
                {
                    self.shortcut_drafts.remove(field);
                }
                ui.push_id(field, |ui| {
                    ui.separator();
                    ui.label(egui::RichText::new(view.t(label)).strong());
                    let draft = self.shortcut_drafts.get(field).unwrap_or(&binding).clone();
                    let modifiers = draft["modifiers"]
                        .as_array()
                        .map(|values| {
                            values
                                .iter()
                                .filter_map(Value::as_str)
                                .map(|modifier| match modifier {
                                    "cmd" => "⌘",
                                    "ctrl" => "Ctrl",
                                    "alt" => "Alt",
                                    "shift" => "Shift",
                                    "super" => "Super",
                                    other => other,
                                })
                                .collect::<Vec<_>>()
                                .join(" + ")
                        })
                        .unwrap_or_default();
                    let primary = draft["primary"].as_str().unwrap_or_default();
                    ui.label(if primary.is_empty() {
                        view.t("settings.shortcuts.disable").to_owned()
                    } else if modifiers.is_empty() {
                        primary.to_owned()
                    } else {
                        format!("{modifiers} + {primary}")
                    });
                    let recording = self.capture == Some(field);
                    self.capture_visible |= recording;
                    let recorder = ui.add_enabled(
                        !view.busy(command),
                        egui::Button::new(view.t(if recording && view.store.shortcut.ready() {
                            "settings.recording.comboRecordHint"
                        } else {
                            "settings.recording.comboRecordBtn"
                        })),
                    );
                    if recorder.clicked() {
                        self.capture = Some(field);
                        self.capture_visible = true;
                        recorder.request_focus();
                    }
                    if self.capture == Some(field) && !view.store.shortcut.ready() {
                        ui.spinner();
                    }
                    if self.capture == Some(field) {
                        ui.memory_mut(|memory| {
                            memory.set_focus_lock_filter(
                                recorder.id,
                                egui::EventFilter {
                                    tab: true,
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    escape: true,
                                },
                            );
                        });
                    }
                    if recording && (!recorder.has_focus() || !ui.input(|input| input.focused)) {
                        self.capture = None;
                    }
                    if recording && self.capture == Some(field) {
                        let events = ui.input(|input| input.events.clone());
                        for event in events {
                            if let egui::Event::Key {
                                key,
                                pressed: true,
                                repeat: false,
                                modifiers,
                                ..
                            } = event
                            {
                                if key == egui::Key::Escape {
                                    self.capture = None;
                                    ui.input_mut(|input| {
                                        input.consume_key(modifiers, key);
                                    });
                                    break;
                                }
                                if !view.store.shortcut.ready() {
                                    continue;
                                }
                                let mut tags = Vec::new();
                                if modifiers.ctrl {
                                    tags.push("ctrl");
                                }
                                if modifiers.alt {
                                    tags.push("alt");
                                }
                                if modifiers.shift {
                                    tags.push("shift");
                                }
                                if modifiers.mac_cmd {
                                    tags.push("cmd");
                                }
                                let primary = match key {
                                    egui::Key::ArrowUp => "ArrowUp",
                                    egui::Key::ArrowDown => "ArrowDown",
                                    egui::Key::ArrowLeft => "ArrowLeft",
                                    egui::Key::ArrowRight => "ArrowRight",
                                    egui::Key::Minus => "-",
                                    egui::Key::Quote => "'",
                                    egui::Key::Colon => ":",
                                    egui::Key::Comma => ",",
                                    egui::Key::Period => ".",
                                    egui::Key::Plus => "+",
                                    egui::Key::Equals => "=",
                                    egui::Key::Semicolon => ";",
                                    egui::Key::Backslash => "\\",
                                    egui::Key::Slash => "/",
                                    egui::Key::Pipe => "|",
                                    egui::Key::Questionmark => "?",
                                    egui::Key::OpenBracket => "[",
                                    egui::Key::CloseBracket => "]",
                                    egui::Key::OpenCurlyBracket => "{",
                                    egui::Key::CloseCurlyBracket => "}",
                                    egui::Key::Backtick => "`",
                                    other => other.name(),
                                };
                                self.shortcut_drafts
                                    .insert(field, json!({"primary":primary,"modifiers":tags}));
                                self.capture = None;
                                ui.input_mut(|input| {
                                    input.consume_key(modifiers, key);
                                });
                                break;
                            }
                        }
                    }
                    let next = self.shortcut_drafts.get(field).cloned();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                next.as_ref().is_some_and(|next| next != &binding)
                                    && !view.busy(command),
                                egui::Button::new(view.t("style.pack.save")),
                            )
                            .clicked()
                        {
                            if let Some(next) = next {
                                view.run(
                                    command,
                                    json!({"binding":next}),
                                    &["get_settings_snapshot", "get_settings"],
                                );
                            }
                        }
                        if optional
                            && ui
                                .add_enabled(
                                    !binding.is_null() && !view.busy(command),
                                    egui::Button::new(view.t("settings.shortcuts.disable")),
                                )
                                .clicked()
                        {
                            view.run(
                                command,
                                json!({"binding":null}),
                                &["get_settings_snapshot", "get_settings"],
                            );
                        }
                        if field == "translationHotkey"
                            && ui
                                .button(view.t("settings.recording.comboResetBtn"))
                                .clicked()
                        {
                            self.capture = None;
                            self.shortcut_drafts
                                .insert(field, json!({"primary":"Shift","modifiers":[]}));
                        }
                        if ui.small_button(view.t("common.cancel")).clicked() {
                            self.capture = None;
                            self.shortcut_drafts.remove(field);
                        }
                    });
                });
            }
            self.toggle(
                ui,
                view,
                "/skipAutoStylePickerEnabled",
                "settings.shortcuts.skipAutoStylePicker",
                None,
            );
        });
    }
}
