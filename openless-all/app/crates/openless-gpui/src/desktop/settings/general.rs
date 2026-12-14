use super::editor::Field;
use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant, SelectOption};
use crate::desktop::theme::RADIUS_CONTROL;
use gpui::Corner;
use openless_core::shared_types::{
    CapsuleDisplayMode, CapsuleStyle, MacosNewlineMode, PasteShortcut,
};

impl Desktop {
    pub(super) fn load_pairing_pin(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let read = tokio::spawn(async move {
            backend.services().remote_input.read_pairing_pin().await
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(pin)) = read.await {
                let _ = view.update(cx, |view, cx| {
                    if view.detail == Some("phone") {
                        view.settings_ui.pairing_pin = Some(pin.into_exposed());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn configure_remote(&mut self, enabled: bool, port: u16, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let (mut prefs, revision) = backend.settings_snapshot();
            let previous = openless_core::RemoteInputConfig {
                enabled: prefs.remote_input_enabled,
                port: prefs.remote_input_port,
            };
            let api = &backend.services().remote_input;
            api.configure(openless_core::RemoteInputConfig { enabled, port })
                .await?;
            prefs.remote_input_enabled = enabled;
            prefs.remote_input_port = port;
            if let Err(error) = backend.update_settings(
                prefs,
                openless_core::SettingsUpdateOptions::STRICT.at_revision(revision),
                &openless_core::settings::NoopSettingsRuntime,
            ) {
                api.configure(previous).await?;
                return Err(error.into());
            }
            Ok(())
        });
    }

    fn remote_input(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let p = self.backend.get_preferences();
        let enabled = p.remote_input_enabled;
        let port = p.remote_input_port;
        let status = match self.backend.services().remote_input.status() {
            Ok(status) => status,
            Err(error) => return self.settings_section().child(self.label(error.to_string())),
        };
        let mut panel = self
            .settings_section()
            .child(self.setting_row("settings.remoteInput.enableLabel").child(
                self.ol_switch(
                    "remote-toggle",
                    enabled,
                    false,
                    self.pending,
                    cx,
                    move |view, next, _, cx| view.configure_remote(next, port, cx),
                ),
            ))
            .child(self.setting_row("settings.remoteInput.portLabel").child(
                self.ol_button(
                    "port",
                    port.to_string(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.begin_settings_editor(Field::Port, window, cx),
                ),
            ))
            .child(self.choices(
                "settings.remoteInput.defaultModeLabel",
                p.remote_input_default_mode == "hold",
                &[
                    (false, "settings.remoteInput.modeToggle"),
                    (true, "settings.remoteInput.modeHold"),
                ],
                cx,
                |p, v| {
                    p.remote_input_default_mode = if v { "hold".into() } else { "toggle".into() }
                },
            ));
        if enabled {
            panel = panel.child(
                div()
                    .mt(px(12. * s))
                    .text_size(px(12.5 * s))
                    .text_color(c.ink_3)
                    .child(self.t("settings.remoteInput.securityHint")),
            );
            for url in status.urls {
                panel = panel.child(
                    div()
                        .mt(px(8. * s))
                        .px(px(12. * s))
                        .py(px(8. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .bg(c.surface_raised)
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(12.5 * s))
                                .text_color(c.ink)
                                .font_family("monospace")
                                .child(url.clone()),
                        )
                        .child(self.ol_icon_button(
                            gpui::SharedString::from(url.clone()),
                            "copy",
                            self.t("common.copy"),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            cx,
                            move |view, _, cx| view.copy(url.clone(), cx),
                        )),
                );
            }
            if status.urls_stale {
                panel = panel.child(
                    div()
                        .mt(px(6. * s))
                        .text_size(px(12. * s))
                        .text_color(c.warn)
                        .child(self.t("settings.remoteInput.urlsStale")),
                );
            }
            if let Some(hash) = status.ca_fingerprint_sha256 {
                panel = panel.child(
                    self.setting_row("settings.remoteInput.certFingerprintLabel")
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap(px(8. * s))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12. * s))
                                        .text_color(c.ink_2)
                                        .font_family("monospace")
                                        .child(hash.clone()),
                                )
                                .child(self.ol_icon_button(
                                    "fingerprint",
                                    "copy",
                                    self.t("settings.remoteInput.certFingerprintCopy"),
                                    ButtonVariant::Ghost,
                                    ButtonSize::Sm,
                                    cx,
                                    move |view, _, cx| view.copy(hash.clone(), cx),
                                )),
                        ),
                );
            }
            let pin_display = self.settings_ui.pairing_pin.clone();
            panel = panel.child(
                self.setting_row("settings.remoteInput.pinLabel")
                    .when_some(pin_display, |row, pin| {
                        row.child(self.kbd_badge(pin))
                    })
                    .child(self.ol_button_icon(
                        "copy-pin",
                        "copy",
                        self.t("common.copy"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            let read = tokio::spawn(async move {
                                backend.services().remote_input.read_pairing_pin().await
                            });
                            cx.spawn(async move |view, cx| {
                                let result = read.await;
                                let _ = view.update(cx, |view, cx| {
                                    if view.detail != Some("phone") {
                                        return;
                                    }
                                    match result {
                                        Ok(Ok(pin)) => {
                                            let exposed = pin.into_exposed();
                                            view.settings_ui.pairing_pin = Some(exposed.clone());
                                            view.copy(exposed, cx);
                                        }
                                        _ => {
                                            view.show_toast(
                                                view.t("common.operationFailed"),
                                                true,
                                                cx,
                                            );
                                        }
                                    }
                                });
                            })
                            .detach();
                        },
                    ))
                    .child(self.ol_button(
                        "regenerate",
                        self.t("settings.remoteInput.regeneratePin"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            view.settings_ui.pairing_pin = None;
                            view.perform(cx, async move {
                                backend
                                    .services()
                                    .remote_input
                                    .regenerate_pairing_pin()
                                    .await?;
                                Ok(())
                            });
                            view.load_pairing_pin(cx);
                        },
                    )),
            );
        }
        panel
    }
}

impl Desktop {
    pub(super) fn general(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        match self.detail {
            Some("recording") => self.recording(p, cx),
            Some("phone") => self.remote_input(cx),
            Some("translation") => {
                let mut taps = self.segmented_track();
                let count = p.translation_shift_tap_count();
                let mut counts = vec![1, 2, 3, count];
                counts.sort_unstable();
                counts.dedup();
                for n in counts {
                    taps = taps.child(self.segmented_option(
                        ("taps", n as usize),
                        self.t(if n == 1 {
                            "shiftTranslation.times_one"
                        } else {
                            "shiftTranslation.times_other"
                        })
                        .replace("{{count}}", &n.to_string()),
                        None,
                        n == count,
                        true,
                        cx,
                        move |view, _, cx| {
                            view.update_setting(cx, move |p| {
                                p.translation_shift_tap_count = std::num::NonZeroU8::new(n)
                            })
                        },
                    ));
                }
                self.settings_section()
                    .child(self.setting_row_2col(
                        self.t("shiftTranslation.count"),
                        self.t_opt("shiftTranslation.scope").map(Into::into),
                        true,
                        taps,
                    ))
                    .child(self.shortcut_row("translation", self.t("translation.title"), p, cx))
            }
            Some("capsule") => self
                .settings_section()
                .child(self.switch(
                    "settings.recording.capsuleLabel",
                    p.show_capsule,
                    cx,
                    |p, v| p.show_capsule = v,
                ))
                .when(p.show_capsule, |card| {
                    card.child(self.choices(
                        "settings.recording.capsuleStyleLabel",
                        p.capsule_style,
                        &[
                            (
                                CapsuleStyle::Classic,
                                "settings.recording.capsuleStyleClassic",
                            ),
                            (CapsuleStyle::Siri, "settings.recording.capsuleStyleSiri"),
                        ],
                        cx,
                        |p, v| p.capsule_style = v,
                    ))
                    .child({
                        let modes: &[(CapsuleDisplayMode, &str)] = if cfg!(target_os = "macos") {
                            &[
                                (
                                    CapsuleDisplayMode::CursorScreen,
                                    "settings.recording.capsuleDisplayCursorScreen",
                                ),
                                (
                                    CapsuleDisplayMode::AllScreens,
                                    "settings.recording.capsuleDisplayAllScreens",
                                ),
                            ]
                        } else {
                            &[
                                (
                                    CapsuleDisplayMode::CursorScreen,
                                    "settings.recording.capsuleDisplayCursorScreen",
                                ),
                                (
                                    CapsuleDisplayMode::PrimaryScreen,
                                    "settings.recording.capsuleDisplayPrimaryScreen",
                                ),
                                (
                                    CapsuleDisplayMode::ForegroundWindowScreen,
                                    "settings.recording.capsuleDisplayForegroundWindowScreen",
                                ),
                                (
                                    CapsuleDisplayMode::AllScreens,
                                    "settings.recording.capsuleDisplayAllScreens",
                                ),
                            ]
                        };
                        self.choices(
                            "settings.recording.capsuleDisplayModeLabel",
                            p.capsule_display_mode_v2.unwrap_or(p.capsule_display_mode),
                            modes,
                            cx,
                            |p, v| {
                                p.capsule_display_mode = v;
                                p.capsule_display_mode_v2 = Some(v);
                            },
                        )
                    })
                    .child({
                        // Miniature live preview matching `<CapsuleStylePreview />` in RecordingInputSection.tsx.
                        let s = self.scale();
                        let c = self.colors;
                        let is_siri = p.capsule_style == CapsuleStyle::Siri;
                        let bars = [6.0f32, 10.0, 14.0, 18.0, 12.0, 16.0, 9.0, 13.0, 7.0];
                        let mut wave = div().flex().items_center().gap(px(2.5 * s));
                        for (idx, h) in bars.into_iter().enumerate() {
                            let color: gpui::Hsla = if is_siri {
                                match idx % 3 {
                                    0 => gpui::rgb(0x52e7ff).into(),
                                    1 => gpui::rgb(0xbe67ff).into(),
                                    _ => gpui::rgb(0xff6eb9).into(),
                                }
                            } else if c.is_dark {
                                gpui::rgb(0xa7c7ff).into()
                            } else {
                                gpui::rgb(0x1d4ed8).into()
                            };
                            wave = wave.child(
                                div()
                                    .w(px(2. * s))
                                    .h(px(h * s))
                                    .rounded_full()
                                    .bg(color),
                            );
                        }
                        div()
                            .w_full()
                            .py(px(12. * s))
                            .px(px(16. * s))
                            .my(px(4. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .bg(c.surface_2)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .h(px(if is_siri { 40. } else { 32. } * s))
                                    .px(px(18. * s))
                                    .rounded_full()
                                    .bg(if is_siri {
                                        gpui::rgb(0x101221).into()
                                    } else if c.is_dark {
                                        gpui::rgb(0x202734).into()
                                    } else {
                                        gpui::white()
                                    })
                                    .border_1()
                                    .border_color(if is_siri {
                                        gpui::transparent_black()
                                    } else {
                                        c.line_strong
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(wave),
                            )
                    })
                    .child(self.switch(
                        "settings.recording.capsuleTranscriptLabel",
                        p.capsule_transcript_enabled,
                        cx,
                        |p, v| p.capsule_transcript_enabled = v,
                    ))
                    .when(p.capsule_transcript_enabled, |card| {
                        card.child(self.number_control(
                            "settings.recording.capsuleTranscriptFontSize",
                            p.capsule_transcript_font_size.into(),
                            12..=20,
                            1,
                            cx,
                            |p, v| p.capsule_transcript_font_size = v as u8,
                        ))
                    })
                }),
            Some("textInput") => self.text_input(p, cx),
            _ => self.section_list(cx),
        }
    }

    fn recording(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let default_label = self.t("settings.recording.microphoneDefault");
        let mut mic_options = vec![SelectOption::new("", default_label.clone())];
        for name in &self.data.microphones {
            mic_options.push(SelectOption::new(name.clone(), name.clone()));
        }
        let current_mic_label = if p.microphone_device_name.is_empty() {
            default_label
        } else {
            p.microphone_device_name.clone()
        };
        let mic_picker = self
            .row()
            .flex_1()
            .min_w_0()
            .child(div().w(px(280. * s)).max_w_full().child(self.ol_select(
                "recording-mic",
                current_mic_label,
                p.microphone_device_name.clone(),
                mic_options,
                Corner::TopLeft,
                Some(c.surface_2),
                280.0,
                cx,
                |view, device, _, cx| {
                    view.update_control("settings.recording.microphoneLabel", cx, move |p| {
                        p.microphone_device_name = device
                    });
                },
            )))
            .child(self.ol_icon_button(
                "devices",
                "refresh",
                self.t("common.refresh"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                |view, _, cx| view.reload(cx),
            ));

        let basic = self
            .settings_section()
            .child(self.setting_row_2col(
                self.t("settings.recording.microphoneLabel"),
                None,
                true,
                mic_picker,
            ))
            .child(self.mode_controls(p, cx))
            .child(self.switch(
                "settings.recording.audioCueLabel",
                p.audio_cue_on_record,
                cx,
                |p, v| p.audio_cue_on_record = v,
            ))
            .child(self.switch(
                "settings.recording.muteDuringRecordingLabel",
                p.mute_during_recording,
                cx,
                |p, v| p.mute_during_recording = v,
            ))
            .when(p.hotkey.mode == openless_core::HotkeyMode::Toggle, |card| {
                card.child(self.switch(
                    "settings.recording.silenceAutoStopLabel",
                    p.silence_auto_stop_enabled,
                    cx,
                    |p, v| p.silence_auto_stop_enabled = v,
                ))
                .when(p.silence_auto_stop_enabled, |card| {
                    card.child(self.choices(
                        "settings.recording.silenceAutoStopSecondsLabel",
                        p.silence_auto_stop_seconds,
                        &[
                            (1., "1 s"),
                            (1.5, "1.5 s"),
                            (2., "2 s"),
                            (3., "3 s"),
                            (4., "4 s"),
                            (5., "5 s"),
                        ],
                        cx,
                        |p, v| p.silence_auto_stop_seconds = v,
                    ))
                })
            })
            .child(self.switch(
                "settings.recording.stableTranscriptionLabel",
                p.stable_transcription_enabled,
                cx,
                |p, v| p.stable_transcription_enabled = v,
            ))
            .when(!cfg!(target_os = "macos"), |card| {
                card.child(self.switch(
                    "settings.recording.lowLatencyDictationLabel",
                    p.low_latency_dictation_enabled,
                    cx,
                    |p, v| p.low_latency_dictation_enabled = v,
                ))
            })
            .child(self.switch(
                "settings.recording.startupAtBoot",
                p.launch_at_login,
                cx,
                |p, v| p.launch_at_login = v,
            ))
            .child(self.switch(
                "settings.recording.startMinimizedLabel",
                p.start_minimized,
                cx,
                |p, v| p.start_minimized = v,
            ));
        let activation = self
            .settings_section()
            .child(self.section_title(self.t("settings.recording.voiceActivationLabel")))
            .child(self.switch(
                "settings.recording.voiceActivationLabel",
                p.voice_activation_enabled,
                cx,
                |p, v| p.voice_activation_enabled = v,
            ))
            .when(p.voice_activation_enabled, |card| {
                card.child(self.switch(
                    "settings.recording.voiceActivationHotkeyLinked",
                    p.voice_activation_hotkey_linked,
                    cx,
                    |p, v| p.voice_activation_hotkey_linked = v,
                ))
                .child(self.switch(
                    "settings.recording.voiceActivationWakeEnabled",
                    p.voice_activation_wake_enabled,
                    cx,
                    |p, v| p.voice_activation_wake_enabled = v,
                ))
                .when(p.voice_activation_wake_enabled, |card| {
                    card.child(self.edit_setting(Field::Wake, cx))
                        .child(self.label(p.voice_activation_wake_phrase.clone()))
                })
                .child(self.switch(
                    "settings.recording.voiceActivationFinishEnabled",
                    p.voice_activation_finish_enabled,
                    cx,
                    |p, v| p.voice_activation_finish_enabled = v,
                ))
                .when(p.voice_activation_finish_enabled, |card| {
                    card.child(self.edit_setting(Field::Finish, cx))
                        .child(self.label(p.voice_activation_finish_phrase.clone()))
                })
                .child(self.switch(
                    "settings.recording.voiceActivationTimeoutEnabled",
                    p.voice_activation_timeout_enabled,
                    cx,
                    |p, v| p.voice_activation_timeout_enabled = v,
                ))
                .when(p.voice_activation_timeout_enabled, |card| {
                    card.child(self.number_control(
                        "settings.recording.voiceActivationTimeoutSeconds",
                        p.voice_activation_timeout_seconds as i32,
                        5..=300,
                        1,
                        cx,
                        |p, v| p.voice_activation_timeout_seconds = v as u32,
                    ))
                })
                .child(
                    div().pt(px(12. * s)).child(self.ol_button(
                        "activation-model",
                        self.t("modal.serviceViews.models"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| view.navigate(Page::Models, window, cx),
                    )),
                )
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(basic)
            .when(cfg!(windows), |col| col.child(activation))
    }

    fn text_input(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let selection = self
            .settings_section()
            .child(self.setting_row_2col(
                self.t("voiceEdit.title"),
                self.t_opt("voiceEdit.description").map(Into::into),
                true,
                self.row()
                    .gap(px(8. * s))
                    .child(self.ol_switch(
                        "voice-edit-enabled",
                        p.voice_edit_enabled,
                        false,
                        self.pending,
                        cx,
                        |view, next, _, cx| {
                            view.update_setting(cx, move |p| p.voice_edit_enabled = next);
                        },
                    ))
                    .child(
                        self.ol_button(
                            "open-voice-edit-panel",
                            self.t("voiceEdit.openPanel"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |_, _, _| {
                                crate::platform_voice_edit::start();
                            },
                        )
                        .when(!p.voice_edit_enabled, |b| b.opacity(0.45)),
                    ),
            ))
            .child(self.shortcut_row(
                "selection",
                self.t("settings.selectionWorkspace.polishHotkey"),
                p,
                cx,
            ))
            .child(self.switch(
                "settings.selectionWorkspace.voiceEnable",
                p.selection_voice_enabled,
                cx,
                |p, v| p.selection_voice_enabled = v,
            ))
            .when(p.selection_voice_enabled, |card| {
                card.child(self.switch(
                    "settings.selectionWorkspace.autoIntent",
                    p.selection_voice_intent_mode == openless_core::SelectionVoiceIntentMode::Auto,
                    cx,
                    |p, v| {
                        p.selection_voice_intent_mode = if v {
                            openless_core::SelectionVoiceIntentMode::Auto
                        } else {
                            openless_core::SelectionVoiceIntentMode::Heuristic
                        }
                    },
                ))
                .child(self.choices(
                    "settings.selectionWorkspace.editPlanFormat",
                    p.selection_voice_edit_plan_format,
                    &[
                        (
                            openless_core::edit_plan::EditPlanFormat::Xml,
                            "settings.selectionWorkspace.editPlanFormatXml",
                        ),
                        (
                            openless_core::edit_plan::EditPlanFormat::Json,
                            "settings.selectionWorkspace.editPlanFormatJson",
                        ),
                    ],
                    cx,
                    |p, v| p.selection_voice_edit_plan_format = v,
                ))
                .child(self.edit_setting(Field::Keywords, cx))
                .child(self.edit_setting(Field::Prompt, cx))
            });
        let insertion = self
            .settings_section()
            .child(self.switch(
                "settings.recording.insertAtCurrentCursorLabel",
                p.insert_at_current_cursor,
                cx,
                |p, v| p.insert_at_current_cursor = v,
            ))
            .child(self.switch(
                "settings.advanced.streamingInsertLabel",
                p.streaming_insert,
                cx,
                |p, v| p.streaming_insert = v,
            ))
            .when(p.streaming_insert, |card| {
                card.child(self.switch(
                    "settings.advanced.streamingInsertSaveClipboardLabel",
                    p.streaming_insert_save_clipboard,
                    cx,
                    |p, v| p.streaming_insert_save_clipboard = v,
                ))
            })
            .child(self.switch(
                "settings.recording.restoreClipboardLabel",
                p.restore_clipboard_after_paste,
                cx,
                |p, v| p.restore_clipboard_after_paste = v,
            ))
            .when(cfg!(target_os = "macos"), |card| {
                card.child(self.choices(
                    "settings.recording.macosNewlineModeLabel",
                    p.macos_newline_mode,
                    &[
                        (
                            MacosNewlineMode::Auto,
                            "settings.recording.macosNewlineModeAuto",
                        ),
                        (
                            MacosNewlineMode::ShiftReturn,
                            "settings.recording.macosNewlineModeShiftReturn",
                        ),
                        (
                            MacosNewlineMode::LineFeed,
                            "settings.recording.macosNewlineModeLineFeed",
                        ),
                        (
                            MacosNewlineMode::Return,
                            "settings.recording.macosNewlineModeReturn",
                        ),
                    ],
                    cx,
                    |p, v| p.macos_newline_mode = v,
                ))
            })
            .when(!cfg!(target_os = "macos"), |card| {
                card.child(self.choices(
                    "settings.recording.pasteShortcutLabel",
                    p.paste_shortcut,
                    &[
                        (PasteShortcut::CtrlV, "Ctrl + V"),
                        (PasteShortcut::CtrlShiftV, "Ctrl + Shift + V"),
                        (PasteShortcut::ShiftInsert, "Shift + Insert"),
                    ],
                    cx,
                    |p, v| p.paste_shortcut = v,
                ))
            })
            .when(cfg!(windows), |card| {
                use openless_core::shared_types::{
                    WindowsInsertionMode as Mode, WindowsSendInputNewlineMode as Newline,
                };
                card.child(self.choices(
                    "settings.recording.windowsInsertionModeLabel",
                    p.windows_insertion_mode,
                    &[
                        (Mode::Tsf, "TSF"),
                        (Mode::SendInput, "SendInput"),
                        (Mode::Paste, "Ctrl + V"),
                    ],
                    cx,
                    |p, v| p.windows_insertion_mode = v,
                ))
                .child(self.choices(
                    "settings.recording.windowsSendInputNewlineModeLabel",
                    p.windows_sendinput_newline_mode,
                    &[
                        (Newline::Enter, "Enter"),
                        (Newline::ShiftEnter, "Shift + Enter"),
                        (Newline::CrLf, "CRLF"),
                    ],
                    cx,
                    |p, v| p.windows_sendinput_newline_mode = v,
                ))
                .child(self.switch(
                    "settings.recording.allowNonTsfFallbackLabel",
                    p.allow_non_tsf_insertion_fallback,
                    cx,
                    |p, v| p.allow_non_tsf_insertion_fallback = v,
                ))
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(selection)
            .child(insertion)
    }
}
