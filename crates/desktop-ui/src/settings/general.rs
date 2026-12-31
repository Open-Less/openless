use crate::{capsule::Preview, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::shared_types::{
    CapsuleStyle, CapsuleTranscriptStyle, HotkeyMode, PasteShortcut, WindowsInsertionMode,
};

impl Workspace {
    pub(super) fn general_settings(
        &mut self,
        id: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        match id {
            "phone" => self.remote_page(cx),
            "textInput" => self.text_settings(cx),
            "capsule" => self.capsule_settings(cx),
            "translation" => {
                let count = self.prefs.translation_shift_tap_count();
                let mut counts = vec![1, 2, 3, count];
                counts.sort_unstable();
                counts.dedup();
                self.group_card("shiftTranslation.title")
                    .child(
                        self.setting(
                            "shiftTranslation.count",
                            "",
                            self.select_number(
                                "/translationShiftTapCount",
                                count,
                                counts
                                    .into_iter()
                                    .map(|n| {
                                        (n.into(), self.lang.count("shiftTranslation.times", n))
                                    })
                                    .collect(),
                                cx,
                            ),
                        ),
                    )
                    .child(paragraph(
                        self.t("shiftTranslation.scope"),
                        13.,
                        self.p.muted,
                    ))
            }
            _ => self.recording_page(cx),
        }
    }
    fn capsule_settings(&mut self, cx: &mut Context<Self>) -> Div {
        let v = &self.prefs;
        let preview = self
            .settings
            .preview
            .get_or_insert_with(|| cx.new(|_| Preview::new()))
            .clone();
        let style = crate::capsule::capsule_style(v);
        preview.read(cx).set_aurora(
            v.capsule_transcript_enabled
                && v.capsule_transcript_style == CapsuleTranscriptStyle::Aurora,
        );
        preview.read(cx).set_style(style);
        let style_segments = self.p.segments();
        let capsule_style_control = style_segments.track().children(
            [
                (
                    "classic",
                    "settings.recording.capsuleStyleClassic",
                    CapsuleStyle::Classic,
                ),
                (
                    "siri",
                    "settings.recording.capsuleStyleSiri",
                    CapsuleStyle::Siri,
                ),
            ]
            .into_iter()
            .map(|(id, key, item_style)| {
                style_segments
                    .item(key, self.t(key), item_style == style)
                    .on_press(self.click(cx, move |s, _, cx| s.edit("/capsuleStyle", id, cx)))
            }),
        );
        let display = if cfg!(windows) {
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
            ][..]
        } else {
            &[
                (
                    "cursorScreen",
                    "settings.recording.capsuleDisplayCursorScreen",
                ),
                ("allScreens", "settings.recording.capsuleDisplayAllScreens"),
            ][..]
        };
        self.group_card("")
            .child(self.switch_row(
                "/showCapsule",
                "settings.recording.capsuleLabel",
                "settings.recording.capsuleDesc",
                v.show_capsule,
                cx,
            ))
            .when(!cfg!(target_os = "linux"), |d| {
                d.child(self.option_row(
                    "/capsuleDisplayMode",
                    "settings.recording.capsuleDisplayModeLabel",
                    "settings.recording.capsuleDisplayModeDesc",
                    crate::capsule::display_mode(v),
                    display,
                    cx,
                ))
            })
            .child(self.setting(
                "settings.recording.capsuleStyleLabel",
                "",
                capsule_style_control,
            ))
            .child(
                self.setting(
                    "desktop.capsulePreviewTitle",
                    "",
                    row()
                        .id("capsule-preview")
                        .max_w_full()
                        .named(self.t("desktop.capsulePreview"))
                        .cursor_pointer()
                        .hover_label(self.t("desktop.capsulePreview"))
                        .child(preview)
                        .on_press(self.click(cx, |s, _, cx| s.preview_capsule(cx))),
                ),
            )
            .child(self.switch_row(
                "/capsuleTranscriptEnabled",
                "settings.recording.capsuleTranscriptLabel",
                "settings.recording.capsuleTranscriptDesc",
                v.capsule_transcript_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "capsule-transcript-font-size".into(),
                body: v.capsule_transcript_enabled.then(|| {
                    let segments = self.p.segments();
                    let style_control = segments.track().children(
                        [
                            (
                                "default",
                                "settings.recording.capsuleTranscriptStyleDefault",
                                CapsuleTranscriptStyle::Default,
                            ),
                            (
                                "aurora",
                                "settings.recording.capsuleTranscriptStyleAurora",
                                CapsuleTranscriptStyle::Aurora,
                            ),
                        ]
                        .into_iter()
                        .map(|(id, key, style)| {
                            segments
                                .item(key, self.t(key), style == v.capsule_transcript_style)
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.edit("/capsuleTranscriptStyle", id, cx)
                                }))
                        }),
                    );
                    col()
                        .child(self.setting(
                            "settings.recording.capsuleTranscriptStyleLabel",
                            "settings.recording.capsuleTranscriptStyleDesc",
                            style_control,
                        ))
                        .child(self.setting(
                            "settings.recording.capsuleTranscriptFontSize",
                            "",
                            self.select_number(
                                "/capsuleTranscriptFontSize",
                                v.capsule_transcript_font_size,
                                [12, 14, 16, 18, 20]
                                    .into_iter()
                                    .map(|n| (n.into(), format!("{n}px").into()))
                                    .collect(),
                                cx,
                            ),
                        ))
                }),
            })
    }
    fn recording_page(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        let p = self.p;
        let shortcut = self.lang.shortcut(&v.dictation_hotkey);
        let segments = p.segments();
        let mode = segments.track().children(
            [
                (
                    "toggle",
                    "settings.recording.modeToggle",
                    HotkeyMode::Toggle,
                ),
                ("hold", "settings.recording.modeHold", HotkeyMode::Hold),
                ("auto", "settings.recording.modeAuto", HotkeyMode::Auto),
            ]
            .into_iter()
            .map(|(id, key, mode)| {
                segments
                    .item(key, self.t(key), mode == v.hotkey.mode)
                    .on_press(self.click(cx, move |s, _, cx| s.edit("/hotkey/mode", id, cx)))
            }),
        );
        let capture = self
            .group_card("settings.recording.captureGroupTitle")
            .child(
                self.setting(
                    "settings.recording.hotkeyLabel",
                    if cfg!(windows) {
                        ""
                    } else {
                        "settings.recording.mouseSideHint"
                    },
                    p.button("record-hotkey", shortcut)
                        .on_press(self.click(cx, |s, w, cx| {
                            s.capture_binding(super::shortcuts::Command::Record, w, cx)
                        })),
                ),
            )
            .child(self.setting(
                "settings.recording.modeLabel",
                "settings.recording.modeDesc",
                mode,
            ))
            .child(crate::motion::Disclosure {
                id: "recording-toggle-autostop".into(),
                body: (v.hotkey.mode == HotkeyMode::Toggle).then(|| {
                    col()
                        .child(self.switch_row(
                            "/enterToFinishRecording",
                            "settings.recording.enterToFinishLabel",
                            if cfg!(target_os = "macos") {
                                "settings.recording.enterToFinishDescMacos"
                            } else if cfg!(target_os = "linux") {
                                "settings.recording.enterToFinishDescLinux"
                            } else {
                                "settings.recording.enterToFinishDesc"
                            },
                            v.enter_to_finish_recording,
                            cx,
                        ))
                        .child(self.switch_row(
                            "/silenceAutoStopEnabled",
                            "settings.recording.silenceAutoStopLabel",
                            "settings.recording.silenceAutoStopDesc",
                            v.silence_auto_stop_enabled,
                            cx,
                        ))
                        .child(crate::motion::Disclosure {
                            id: "recording-autostop-seconds".into(),
                            body: v.silence_auto_stop_enabled.then(|| {
                                self.setting(
                                    "settings.recording.silenceAutoStopSecondsLabel",
                                    "",
                                    self.select_number(
                                        "/silenceAutoStopSeconds",
                                        v.silence_auto_stop_seconds,
                                        [1f32, 1.5, 2., 3., 4., 5.]
                                            .into_iter()
                                            .map(|n| {
                                                (
                                                    n.into(),
                                                    self.lang.fmt(
                                                        "settings.recording.silenceAutoStopSecondsValue",
                                                        &[("value", n.to_string())],
                                                    ),
                                                )
                                            })
                                            .collect(),
                                        cx,
                                    ),
                                )
                            }),
                        })
                }),
            });
        let recognition = self
            .group_card("settings.recording.recognitionGroupTitle")
            .child(self.switch_row(
                "/stableTranscriptionEnabled",
                "settings.recording.stableTranscriptionLabel",
                "settings.recording.stableTranscriptionDesc",
                v.stable_transcription_enabled,
                cx,
            ))
            .when(!cfg!(target_os = "macos"), |d| {
                d.child(self.switch_row(
                    "/lowLatencyDictationEnabled",
                    "settings.recording.lowLatencyDictationLabel",
                    if cfg!(target_os = "linux") {
                        "settings.recording.linuxEarlyCaptureDesc"
                    } else {
                        "settings.recording.lowLatencyDictationDesc"
                    },
                    v.low_latency_dictation_enabled,
                    cx,
                ))
            })
            .when(cfg!(target_os = "linux"), |d| {
                d.child(self.setting(
                    "settings.recording.voiceActivationLabel",
                    "settings.recording.voiceActivationDesc",
                    p.badge(self.t("common.comingSoon")),
                ))
            })
            .when(cfg!(windows), |d| {
                d.child(self.switch_row(
                    "/voiceActivationEnabled",
                    "settings.recording.voiceActivationLabel",
                    "settings.recording.voiceActivationDesc",
                    v.voice_activation_enabled,
                    cx,
                ))
                .child(crate::motion::Disclosure {
                    id: "voice-activation-group".into(),
                    body: v
                        .voice_activation_enabled
                        .then(|| self.voice_activation_settings(cx)),
                })
            })
            .child(self.switch_row(
                "/muteDuringRecording",
                "settings.recording.muteDuringRecordingLabel",
                "settings.recording.muteDuringRecordingDesc",
                v.mute_during_recording,
                cx,
            ))
            .child(
                self.setting(
                    "settings.recording.audioCueLabel",
                    "settings.recording.audioCueDesc",
                    row()
                        .gap(dp(12.))
                        .child(
                            p.button("sound", self.t("settings.recording.audioCuePreview"))
                                .on_press(
                                    self.click(cx, |s, _, _| s.desktop.platform.preview_cue()),
                                ),
                        )
                        .child(self.switch_control(
                            "/audioCueOnRecord",
                            self.t("settings.recording.audioCueLabel"),
                            v.audio_cue_on_record,
                            cx,
                            |s, value, _, cx| s.edit("/audioCueOnRecord", value, cx),
                        )),
                ),
            )
            .child(self.microphone_row(cx));
        col().gap(dp(16.)).child(capture).child(recognition)
    }
    fn voice_activation_settings(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        col()
            .pt(dp(8.))
            .border_t_1()
            .border_color(self.p.line)
            .flex_shrink_0()
            .child(paragraph(
                self.t("settings.recording.voiceActivationLocalOnly"),
                12.,
                self.p.muted,
            ))
            .child(self.switch_row(
                "/voiceActivationHotkeyLinked",
                "settings.recording.voiceActivationHotkeyLinked",
                "settings.recording.voiceActivationHotkeyLinkedDesc",
                v.voice_activation_hotkey_linked,
                cx,
            ))
            .child(self.switch_row(
                "/voiceActivationWakeEnabled",
                "settings.recording.voiceActivationWakeEnabled",
                "",
                v.voice_activation_wake_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "voice-activation-wake-phrase".into(),
                body: v.voice_activation_wake_enabled.then(|| {
                    self.string_row(
                        "/voiceActivationWakePhrase",
                        "settings.recording.voiceActivationWakePhrase",
                        "",
                        &v.voice_activation_wake_phrase,
                        1,
                        cx,
                    )
                }),
            })
            .child(self.switch_row(
                "/voiceActivationFinishEnabled",
                "settings.recording.voiceActivationFinishEnabled",
                "",
                v.voice_activation_finish_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "voice-activation-finish-phrase".into(),
                body: v.voice_activation_finish_enabled.then(|| {
                    self.string_row(
                        "/voiceActivationFinishPhrase",
                        "settings.recording.voiceActivationFinishPhrase",
                        "",
                        &v.voice_activation_finish_phrase,
                        1,
                        cx,
                    )
                }),
            })
            .child(self.switch_row(
                "/voiceActivationTimeoutEnabled",
                "settings.recording.voiceActivationTimeoutEnabled",
                "",
                v.voice_activation_timeout_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "voice-activation-timeout-seconds".into(),
                body: v.voice_activation_timeout_enabled.then(|| {
                    self.number_row(
                        openless_core::settings::edits::NumberSetting::VoiceActivationTimeout,
                        "settings.recording.voiceActivationTimeoutSeconds",
                        "",
                        cx,
                    )
                }),
            })
    }

    fn text_settings(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        let p = self.p;
        let plain = cfg!(windows) && v.paste_shortcut == PasteShortcut::ShiftInsert;
        let insert = self
            .group_card("settings.recording.insertGroupTitle")
            .when(
                self.desktop
                    .core
                    .platform_profile()
                    .supports_current_cursor_insertion,
                |group| {
                    group.child(self.switch_row(
                        "/insertAtCurrentCursor",
                        "settings.recording.insertAtCurrentCursorLabel",
                        "settings.recording.insertAtCurrentCursorDesc",
                        v.insert_at_current_cursor,
                        cx,
                    ))
                },
            )
            .child(self.switch_row(
                "/restoreClipboardAfterPaste",
                "settings.recording.restoreClipboardLabel",
                "settings.recording.restoreClipboardDesc",
                v.restore_clipboard_after_paste,
                cx,
            ))
            .when(!cfg!(target_os = "macos"), |d| {
                d.child(if plain {
                    self.setting(
                        "settings.recording.pasteShortcutLabel",
                        "settings.recording.pasteShortcutDesc",
                        p.badge(self.t("settings.recording.pasteShortcutShiftInsert")),
                    )
                } else {
                    self.option_row(
                        "/pasteShortcut",
                        "settings.recording.pasteShortcutLabel",
                        "settings.recording.pasteShortcutDesc",
                        v.paste_shortcut,
                        &[
                            ("ctrlV", "settings.recording.pasteShortcutCtrlV"),
                            ("ctrlShiftV", "settings.recording.pasteShortcutCtrlShiftV"),
                        ],
                        cx,
                    )
                })
            })
            .when(cfg!(windows), |d| {
                let modes = [
                    (
                        WindowsInsertionMode::Tsf,
                        "settings.recording.windowsInsertionModeTsf",
                    ),
                    (
                        WindowsInsertionMode::SendInput,
                        "settings.recording.windowsInsertionModeSendInput",
                    ),
                    (
                        WindowsInsertionMode::Paste,
                        "settings.recording.windowsInsertionModePaste",
                    ),
                ];
                let selected = v.windows_insertion_mode;
                let options = modes
                    .iter()
                    .map(|(value, key)| (self.t(key), selected == *value))
                    .collect::<Vec<_>>();
                let title = options
                    .iter()
                    .find(|e| e.1)
                    .unwrap_or(&options[0])
                    .0
                    .clone();
                let picker =
                    self.picker("insertion-mode", title, options, cx, move |s, i, _, cx| {
                        s.edit_patch(
                            openless_core::settings::edits::windows_insertion_edit(modes[i].0),
                            cx,
                        );
                    });
                d.child(self.setting(
                    "settings.recording.plainTextInsertionLabel",
                    "settings.recording.plainTextInsertionDesc",
                    self.switch_control(
                        "plain",
                        self.t("settings.recording.plainTextInsertionLabel"),
                        plain,
                        cx,
                        |s, on, _, cx| {
                            s.edit(
                                "/pasteShortcut",
                                if on { "shiftInsert" } else { "ctrlV" },
                                cx,
                            )
                        },
                    ),
                ))
                .child(self.setting(
                    "settings.recording.windowsInsertionModeLabel",
                    "settings.recording.windowsInsertionModeDesc",
                    picker,
                ))
                .child(crate::motion::Disclosure {
                    id: "win-sendinput-newline".into(),
                    body: (v.windows_insertion_mode == WindowsInsertionMode::SendInput
                        || v.streaming_insert)
                        .then(|| {
                            self.option_row(
                                "/windowsSendInputNewlineMode",
                                "settings.recording.windowsSendInputNewlineModeLabel",
                                "settings.recording.windowsSendInputNewlineModeDesc",
                                v.windows_sendinput_newline_mode,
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
                                cx,
                            )
                        }),
                })
                .child(self.switch_row(
                    "/allowNonTsfInsertionFallback",
                    "settings.recording.allowNonTsfFallbackLabel",
                    "",
                    v.allow_non_tsf_insertion_fallback,
                    cx,
                ))
            })
            .when(cfg!(target_os = "macos"), |d| {
                d.child(self.option_row(
                    "/macosNewlineMode",
                    "settings.recording.macosNewlineModeLabel",
                    "settings.recording.macosNewlineModeDesc",
                    v.macos_newline_mode,
                    &[
                        ("auto", "settings.recording.macosNewlineModeAuto"),
                        (
                            "shiftReturn",
                            "settings.recording.macosNewlineModeShiftReturn",
                        ),
                        ("lineFeed", "settings.recording.macosNewlineModeLineFeed"),
                        ("return", "settings.recording.macosNewlineModeReturn"),
                    ],
                    cx,
                ))
            })
            .child(self.switch_row(
                "/autoEnterAfterInsert",
                "settings.recording.autoEnterAfterInsertLabel",
                if cfg!(target_os = "linux") {
                    "settings.recording.autoEnterAfterInsertDescLinux"
                } else {
                    "settings.recording.autoEnterAfterInsertDesc"
                },
                v.auto_enter_after_insert,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "auto-enter-after-insert-delay".into(),
                body: v.auto_enter_after_insert.then(|| {
                    self.number_row(
                        openless_core::settings::edits::NumberSetting::AutoEnterDelay,
                        "settings.recording.autoEnterAfterInsertDelayLabel",
                        "settings.recording.autoEnterAfterInsertDelayDesc",
                        cx,
                    )
                }),
            })
            .child(self.switch_row(
                "/streamingInsert",
                "settings.advanced.streamingInsertLabel",
                "",
                v.streaming_insert,
                cx,
            ))
            .child(self.switch_row(
                "/streamingInsertSaveClipboard",
                "settings.advanced.streamingInsertSaveClipboardLabel",
                "",
                v.streaming_insert_save_clipboard,
                cx,
            ));
        let show_approval = self.desktop.core.startup_requires_approval();
        let startup = self
            .group_card("settings.recording.startupGroupTitle")
            .child(self.switch_row(
                "/launchAtLogin",
                "settings.recording.startupAtBoot",
                "settings.recording.startupAtBootDesc",
                v.launch_at_login,
                cx,
            ))
            .child(self.switch_row(
                "/startMinimized",
                "settings.recording.startMinimizedLabel",
                if cfg!(target_os = "linux") {
                    "settings.recording.startMinimizedDescLinux"
                } else {
                    "settings.recording.startMinimizedDesc"
                },
                v.start_minimized,
                cx,
            ))
            .child(self.switch_row(
                "/autoUpdateCheck",
                "settings.recording.autoUpdateCheckLabel",
                "",
                v.auto_update_check,
                cx,
            ))
            .when(show_approval, |card| {
                card.child(
                    row()
                        .items_center()
                        .gap(dp(10.))
                        .px(dp(14.))
                        .py(dp(8.))
                        .child(
                            label(
                                self.t("settings.recording.startupAtBootRequiresApproval"),
                                12.,
                                self.p.secondary,
                            )
                            .flex_1(),
                        )
                        .child(
                            self.p
                                .button("open-login-items-approval", self.t("onboarding.actionOpenSystem"))
                                .on_press(self.click(cx, move |s, _, cx| {
                                    if let Err(error) = s.desktop.core.request_host_action(
                                        openless_core::HostAction::OpenSystemSettings(
                                            openless_core::SettingsPane::LoginItems,
                                        ),
                                    ) {
                                        s.toast(error.to_string(), true, cx);
                                    }
                                })),
                        ),
                )
            });
        let selection_key = v
            .selection_polish_hotkey
            .as_ref()
            .map(|key| self.lang.shortcut(key).into())
            .unwrap_or_else(|| self.t("uiRefinement.unassigned"));
        col()
            .gap(dp(14.))
            .when(
                self.desktop
                    .core
                    .platform_profile()
                    .capabilities
                    .supports_voice_edit,
                |d| {
                    d.child(
                        self.group_card("settings.selectionPolish.title")
                            .child(
                                self.setting(
                                    "settings.selectionPolish.hotkey",
                                    "settings.selectionPolish.hotkeyDesc",
                                    self.p.button("selection-key", selection_key).on_press(
                                        self.click(cx, |s, w, cx| {
                                            s.capture_binding(
                                                super::shortcuts::Command::Selection,
                                                w,
                                                cx,
                                            )
                                        }),
                                    ),
                                ),
                            )
                            .child(self.option_row(
                                "/selectionPolishOutputMode",
                                "settings.selectionPolish.delivery",
                                "settings.selectionPolish.previewConfirmHint",
                                v.selection_polish_output_mode,
                                &[
                                    ("directReplace", "settings.selectionPolish.directReplace"),
                                    ("previewConfirm", "settings.selectionPolish.previewConfirm"),
                                ],
                                cx,
                            ))
                            .child(paragraph(
                                self.t("settings.selectionPolish.hint"),
                                12.5,
                                p.muted,
                            )),
                    )
                },
            )
            .child(insert)
            .child(startup)
    }
}
