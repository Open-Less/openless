use super::editor::Field;
use super::*;
use openless_core::shared_types::{
    CapsuleDisplayMode, CapsuleStyle, MacosNewlineMode, PasteShortcut, UpdateChannel,
};

impl Desktop {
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
        let p = self.backend.get_preferences();
        let enabled = p.remote_input_enabled;
        let port = p.remote_input_port;
        let status = match self.backend.services().remote_input.status() {
            Ok(status) => status,
            Err(error) => return self.card().child(self.label(error.to_string())),
        };
        let mut panel = self
            .card()
            .child(
                self.setting_row("settings.remoteInput.enableLabel").child(
                    self.button(
                        "remote-toggle",
                        self.t(if enabled {
                            "settings.advanced.disable"
                        } else {
                            "settings.advanced.enable"
                        }),
                        cx,
                        move |view, _, cx| view.configure_remote(!enabled, port, cx),
                    )
                    .bg(self.colors.active),
                ),
            )
            .child(
                self.setting_row("settings.remoteInput.portLabel")
                    .child(
                        self.button("port", port.to_string(), cx, |view, window, cx| {
                            view.begin_settings_editor(Field::Port, window, cx)
                        }),
                    ),
            )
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
            panel = panel.child(self.label(self.t("settings.remoteInput.securityHint")));
            for url in status.urls {
                panel = panel.child(self.row().child(self.label(url.clone()).flex_1()).child(
                    self.icon_button(
                        gpui::SharedString::from(url.clone()),
                        "copy",
                        self.t("common.copy"),
                        cx,
                        move |view, _, cx| view.copy(url.clone(), cx),
                    ),
                ));
            }
            if status.urls_stale {
                panel = panel.child(self.label(self.t("settings.remoteInput.urlsStale")));
            }
            if let Some(hash) = status.ca_fingerprint_sha256 {
                panel = panel
                    .child(self.label(self.t("settings.remoteInput.certFingerprintLabel")))
                    .child(
                        self.row()
                            .child(self.label(hash.clone()).flex_1().truncate())
                            .child(self.icon_button(
                                "fingerprint",
                                "copy",
                                self.t("settings.remoteInput.certFingerprintCopy"),
                                cx,
                                move |view, _, cx| view.copy(hash.clone(), cx),
                            )),
                    );
            }
            panel = panel.child(
                self.setting_row("settings.remoteInput.pinLabel")
                    .child(
                        self.button("copy-pin", self.t("common.copy"), cx, |view, _, cx| {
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
                                        Ok(Ok(pin)) => view.copy(pin.into_exposed(), cx),
                                        _ => {
                                            view.notice = Some(view.t("common.operationFailed"));
                                            cx.notify();
                                        }
                                    }
                                });
                            })
                            .detach();
                        }),
                    )
                    .child(self.button(
                        "regenerate",
                        self.t("settings.remoteInput.regeneratePin"),
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend
                                    .services()
                                    .remote_input
                                    .regenerate_pairing_pin()
                                    .await?;
                                Ok(())
                            });
                        },
                    )),
            );
        }
        panel
    }

    pub(super) fn appearance_settings(&self, cx: &Context<Self>) -> Div {
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.label(self.t("settings.theme.label")));
        let mut themes = self.row();
        for theme in ["system", "light", "dark"] {
            themes = themes.child(
                self.button(
                    theme,
                    self.t(&format!("settings.theme.{theme}")),
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |prefs| prefs.theme = theme.into());
                    },
                )
                .when(self.settings.theme == theme, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        panel = panel
            .child(themes)
            .child(self.label(self.t("settings.language.label")));
        let mut locales = self.row().flex_wrap();
        for (code, label) in std::iter::once(("system", self.t("settings.language.followSystem")))
            .chain(LANGUAGES.map(|(code, label)| (code, label.to_owned())))
        {
            locales = locales.child(
                self.button(
                    gpui::SharedString::from(format!("lang-{code}")),
                    label,
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |prefs| prefs.locale = code.into());
                    },
                )
                .when(self.settings.locale == code, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        let mut roles = self.row().flex_wrap();
        for role in ["ui", "body", "title", "numbers", "code"] {
            let key = self.t(&format!("uiRefinement.{role}"));
            roles = roles.child(
                self.button(role, key, cx, move |view, _, cx| {
                    view.settings_ui.role = role;
                    cx.notify();
                })
                .when(self.settings_ui.role == role, |b| b.bg(self.colors.active)),
            );
        }
        let mut fonts = self.row().flex_wrap();
        for (id, name) in [
            ("system", self.t("uiRefinement.native")),
            ("humanist", "Avenir Next · Aptos".into()),
            ("cjk", "PingFang · 微软雅黑".into()),
            ("serif", "New York · Georgia".into()),
            ("song", "Songti · 宋体".into()),
            ("mono", "SF Mono · Cascadia Code".into()),
            ("menlo", "Menlo · Consolas".into()),
        ] {
            let active = self
                .settings
                .typography
                .fonts
                .get(self.settings_ui.role)
                .is_some_and(|font| font == id);
            fonts = fonts.child(
                self.button(
                    gpui::SharedString::from(format!("font-{id}")),
                    name,
                    cx,
                    move |view, window, cx| {
                        let role = view.settings_ui.role;
                        view.preference(window, cx, |settings| {
                            settings.typography.fonts.insert(role.into(), id.into());
                            settings.recent_fonts.retain(|value| value != id);
                            settings.recent_fonts.insert(0, id.into());
                            settings.recent_fonts.truncate(5);
                        });
                    },
                )
                .when(active, |button| button.bg(self.colors.muted)),
            );
        }
        let mut widths = self.row();
        for width in ["narrow", "comfortable", "wide"] {
            widths = widths.child(
                self.button(
                    width,
                    self.t(&format!("uiRefinement.{width}")),
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |settings| {
                            settings.typography.width = width.into()
                        });
                    },
                )
                .when(self.settings.typography.width == width, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        panel = panel
            .child(locales)
            .child(self.label(self.t("uiRefinement.family")))
            .child(roles)
            .child(fonts)
            .child(self.label(self.t("uiRefinement.width")))
            .child(widths)
            .child(self.label(self.t("uiRefinement.fontSize")));
        let mut scales = self.row();
        for (scale, key) in [("small", "90%"), ("medium", "100%"), ("large", "110%")] {
            scales = scales.child(
                self.button(scale, key, cx, move |view, window, cx| {
                    view.preference(window, cx, |prefs| prefs.font_scale = scale.into());
                })
                .when(self.settings.font_scale == scale, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        let prefs = self.backend.get_preferences();
        let preview = div()
            .p_4()
            .rounded_lg()
            .bg(self.colors.card)
            .when_some(self.font_family(self.settings_ui.role), |node, family| {
                node.font_family(family)
            })
            .child(self.t("uiRefinement.previewText"));
        panel.child(scales).child(preview).child(self.switch(
            "settings.theme.activityHeatmapLabel",
            prefs.show_overview_activity_heatmap,
            cx,
            |prefs, value| prefs.show_overview_activity_heatmap = value,
        ))
    }
}

impl Desktop {
    pub(super) fn general(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        match self.detail {
            Some("recording") => self.recording(p, cx),
            Some("phone") => self.remote_input(cx),
            Some("translation") => {
                let mut taps = self.row().flex_wrap();
                let count = p.translation_shift_tap_count();
                let mut counts = vec![1, 2, 3, count];
                counts.sort_unstable();
                counts.dedup();
                for n in counts {
                    taps = taps.child(
                        self.button(
                            ("taps", n as usize),
                            self.t(if n == 1 {
                                "shiftTranslation.times_one"
                            } else {
                                "shiftTranslation.times_other"
                            })
                            .replace("{{count}}", &n.to_string()),
                            cx,
                            move |view, _, cx| {
                                view.update_setting(cx, move |p| {
                                    p.translation_shift_tap_count = std::num::NonZeroU8::new(n)
                                })
                            },
                        )
                        .when(n == count, |b| b.bg(self.colors.active)),
                    );
                }
                self.card()
                    .child(self.t("shiftTranslation.count"))
                    .child(taps)
                    .child(self.label(self.t("shiftTranslation.scope")))
                    .child(self.shortcut_row("translation", self.t("translation.title"), p, cx))
            }
            Some("capsule") => self
                .card()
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
                    .child(self.choices(
                        "settings.recording.capsuleDisplayModeLabel",
                        p.capsule_display_mode_v2.unwrap_or(p.capsule_display_mode),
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
                        ],
                        cx,
                        |p, v| {
                            p.capsule_display_mode = v;
                            p.capsule_display_mode_v2 = Some(v);
                        },
                    ))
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
                            10..=28,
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
        let mut devices = self.row().flex_wrap();
        for (i, name) in std::iter::once("")
            .chain(self.data.microphones.iter().map(String::as_str))
            .enumerate()
        {
            let title = if name.is_empty() {
                self.t("settings.recording.microphoneDefault")
            } else {
                name.to_owned()
            };
            let device = name.to_owned();
            devices = devices.child(
                self.button(("microphone", i), title, cx, move |view, _, cx| {
                    let device = device.clone();
                    view.update_control("settings.recording.microphoneLabel", cx, move |p| {
                        p.microphone_device_name = device
                    });
                })
                .when(p.microphone_device_name == name, |b| {
                    b.bg(self.colors.active).child(crate::assets::icon("check"))
                }),
            );
        }
        let basic = self
            .card()
            .gap_1()
            .child(
                self.row()
                    .justify_between()
                    .child(self.t("settings.recording.microphoneLabel"))
                    .child(self.icon_button(
                        "devices",
                        "refresh",
                        self.t("common.refresh"),
                        cx,
                        |view, _, cx| view.reload(cx),
                    )),
            )
            .child(devices)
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
            .child(self.switch(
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
            .card()
            .gap_1()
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
                .child(self.link(
                    "activation-model",
                    "modal.serviceViews.models",
                    Page::Models,
                    cx,
                ))
            });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(basic)
            .child(activation)
    }

    fn text_input(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let selection = self
            .card()
            .gap_1()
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
                            openless_core::SelectionVoiceIntentMode::Prompt
                        }
                    },
                ))
                .child(self.edit_setting(Field::Keywords, cx))
                .child(self.edit_setting(Field::Prompt, cx))
            });
        let insertion = self
            .card()
            .gap_1()
            .child(self.switch(
                "settings.recording.insertAtCurrentCursorLabel",
                p.insert_at_current_cursor,
                cx,
                |p, v| p.insert_at_current_cursor = v,
            ))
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
            .flex()
            .flex_col()
            .gap_3()
            .child(selection)
            .child(insertion)
    }

    pub(super) fn privacy_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let data = self
            .card()
            .gap_1()
            .child(self.t("settings.dataStorage.title"))
            .child(self.label(self.t("settings.dataStorage.desc")))
            .child(self.number_control(
                "settings.recording.historyRetentionLabel",
                p.history_retention_days as i32,
                0..=3650,
                1,
                cx,
                |p, v| p.history_retention_days = v as u32,
            ))
            .child(self.number_control(
                "settings.recording.historyMaxEntriesLabel",
                p.history_max_entries.unwrap_or(200) as i32,
                5..=200,
                5,
                cx,
                |p, v| p.history_max_entries = Some(v as u32),
            ))
            .child(self.number_control(
                "settings.recording.polishContextWindowLabel",
                p.polish_context_window_minutes as i32,
                0..=120,
                1,
                cx,
                |p, v| p.polish_context_window_minutes = v as u32,
            ))
            .child(
                self.row()
                    .flex_wrap()
                    .child(self.button(
                        "privacy-defaults",
                        self.t("settings.recording.comboResetBtn"),
                        cx,
                        |view, _, cx| {
                            let defaults = UserPreferences::default_for_profile(
                                view.backend.platform_profile(),
                            );
                            view.update_setting(cx, move |p| {
                                p.history_max_entries = None;
                                p.history_retention_days = defaults.history_retention_days;
                                p.polish_context_window_minutes =
                                    defaults.polish_context_window_minutes;
                            });
                        },
                    ))
                    .child(self.icon_button(
                        "data-dir",
                        "archive",
                        self.backend.data_dir().display().to_string(),
                        cx,
                        |view, _, cx| cx.open_with_system(view.backend.data_dir()),
                    )),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.card().child(self.permission_controls(cx)))
            .child(data)
            .when(
                crate::profile_copy::available(self.backend.data_dir()),
                |body| body.child(self.card().child(self.import_button(cx))),
            )
    }

    pub(super) fn about_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let mut panel = self
            .card()
            .child(
                div()
                    .text_size(px(22. * self.scale()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("OpenLess {}", env!("CARGO_PKG_VERSION"))),
            )
            .child(self.label(self.t("modal.about.tagline")));
        for (key, url) in [
            (
                "modal.about.docsBtn",
                "https://openless.top/en/docs/installation/",
            ),
            (
                "modal.about.feedbackBtn",
                "https://github.com/Open-Less/openless/issues",
            ),
            (
                "modal.about.source",
                "https://github.com/Open-Less/openless",
            ),
            (
                "modal.sections.releaseNotes",
                "https://github.com/Open-Less/openless/releases",
            ),
        ] {
            panel = panel.child(
                self.button(key, self.t(key), cx, move |_, _, cx| cx.open_url(url))
                    .justify_between()
                    .child(crate::assets::icon("external")),
            );
        }
        panel
            .child(self.switch(
                "settings.recording.autoUpdateCheckLabel",
                p.auto_update_check,
                cx,
                |p, v| p.auto_update_check = v,
            ))
            .child(self.switch(
                "settings.about.betaChannelToggleLabel",
                p.update_channel == UpdateChannel::Beta,
                cx,
                |p, v| {
                    p.update_channel = if v {
                        UpdateChannel::Beta
                    } else {
                        UpdateChannel::Stable
                    };
                    p.update_channel_explicit = true;
                },
            ))
            .child(self.button(
                "reopen",
                self.t("desktopGuide.reopen"),
                cx,
                |view, window, cx| {
                    if view.preference(window, cx, |prefs| {
                        prefs.onboarding_step = Some("welcome".into());
                        prefs.onboarding_answers.clear();
                    }) {
                        view.navigate(Page::Guide, window, cx);
                    }
                },
            ))
    }
}
