use super::editor::Field;
use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant, SelectOption};
use crate::desktop::theme::RADIUS_CONTROL;
use gpui::Corner;
use openless_core::shared_types::{
    CapsuleDisplayMode, CapsuleStyle, MacosNewlineMode, PasteShortcut, UpdateChannel,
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

    pub(super) fn appearance_settings(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let prefs = self.backend.get_preferences();

        let mut theme_track = self.segmented_track();
        for theme in ["system", "light", "dark"] {
            theme_track = theme_track.child(self.segmented_option(
                theme,
                self.t(&format!("settings.theme.{theme}")),
                None,
                self.settings.theme == theme,
                false,
                cx,
                move |view, window, cx| {
                    if view.preference(window, cx, |prefs| prefs.theme = theme.into()) {
                        let mode = match theme {
                            "light" => openless_core::shared_types::ThemeMode::Light,
                            "dark" => openless_core::shared_types::ThemeMode::Dark,
                            _ => openless_core::shared_types::ThemeMode::System,
                        };
                        view.update_setting(cx, move |p| p.theme_mode = mode);
                    }
                },
            ));
        }

        let appearance_section = self
            .settings_section()
            .child(self.section_title(self.t("settings.theme.title")))
            .child(self.setting_row_2col(self.t("settings.theme.label"), None, true, theme_track))
            .child(self.setting_row_2col(
                self.t("settings.theme.activityHeatmapLabel"),
                None,
                false,
                self.ol_switch(
                    "settings.theme.activityHeatmapLabel",
                    prefs.show_overview_activity_heatmap,
                    false,
                    self.pending,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| p.show_overview_activity_heatmap = next);
                    },
                ),
            ));

        let font_catalog: [(&str, String); 7] = [
            ("system", self.t("uiRefinement.native")),
            ("humanist", "Avenir Next · Aptos".into()),
            ("cjk", "PingFang · 微软雅黑".into()),
            ("serif", "New York · Georgia".into()),
            ("song", "Songti · 宋体".into()),
            ("mono", "SF Mono · Cascadia Code".into()),
            ("menlo", "Menlo · Consolas".into()),
        ];
        let current_font = self
            .settings
            .typography
            .fonts
            .get("ui")
            .map(String::as_str)
            .unwrap_or("system");
        let current_font_label = font_catalog
            .iter()
            .find(|(id, _)| *id == current_font)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| self.t("uiRefinement.native"));
        let font_options: Vec<SelectOption> = font_catalog
            .iter()
            .map(|(id, name)| SelectOption::new(*id, name.clone()))
            .collect();
        let font_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-font",
            current_font_label,
            current_font.to_owned(),
            font_options,
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |settings| {
                    for role in ["ui", "body", "title", "numbers"] {
                        settings.typography.fonts.insert(role.into(), val.clone());
                    }
                    settings.recent_fonts.retain(|v| v != &val);
                    settings.recent_fonts.insert(0, val);
                    settings.recent_fonts.truncate(5);
                });
            },
        ));

        let scale_options = [
            ("small", "90%"),
            ("medium", "100%"),
            ("large", "110%"),
        ];
        let current_scale_label = scale_options
            .iter()
            .find(|(id, _)| *id == self.settings.font_scale.as_str())
            .map(|(_, label)| (*label).to_owned())
            .unwrap_or_else(|| "100%".into());
        let scale_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-scale",
            current_scale_label,
            self.settings.font_scale.clone(),
            scale_options
                .iter()
                .map(|(id, label)| SelectOption::new(*id, *label))
                .collect(),
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |prefs| prefs.font_scale = val);
            },
        ));

        let width_options = ["narrow", "comfortable", "wide"];
        let current_width_label = self.t(&format!("uiRefinement.{}", self.settings.typography.width));
        let width_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-width",
            current_width_label,
            self.settings.typography.width.clone(),
            width_options
                .iter()
                .map(|id| SelectOption::new(*id, self.t(&format!("uiRefinement.{id}"))))
                .collect(),
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |settings| settings.typography.width = val);
            },
        ));

        let typography_section = self
            .settings_section()
            .child(self.section_title(self.t("uiRefinement.typography")))
            .child(self.setting_row_2col(
                self.t("uiRefinement.family"),
                self.t_opt("uiRefinement.fontHint").map(Into::into),
                true,
                font_picker,
            ))
            .child(self.setting_row_2col(
                self.t("uiRefinement.fontSize"),
                None,
                false,
                scale_picker,
            ))
            .child(self.setting_row_2col(
                self.t("uiRefinement.width"),
                None,
                false,
                width_picker,
            ));

        let mut locale_options = Vec::with_capacity(LANGUAGES.len() + 1);
        locale_options.push(SelectOption::new(
            "system",
            self.t("settings.language.followSystem"),
        ));
        for (code, label) in LANGUAGES {
            locale_options.push(SelectOption::new(code, label));
        }
        let current_locale_label = locale_options
            .iter()
            .find(|opt| opt.value == self.settings.locale)
            .map(|opt| opt.label.clone())
            .unwrap_or_else(|| self.t("settings.language.followSystem"));
        let locale_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-locale",
            current_locale_label,
            self.settings.locale.clone(),
            locale_options,
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |prefs| prefs.locale = val);
            },
        ));

        let language_section = self
            .settings_section()
            .child(self.section_title(self.t("settings.language.title")))
            .child(self.setting_row_2col(
                self.t("settings.language.label"),
                None,
                true,
                locale_picker,
            ));

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(appearance_section)
            .child(typography_section)
            .child(language_section)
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

    pub(super) fn privacy_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let data = self
            .settings_section()
            .child(self.section_title(self.t("settings.dataStorage.title")))
            .child(
                div()
                    .pb(px(10. * s))
                    .text_size(px(12.5 * s))
                    .text_color(self.colors.ink_3)
                    .child(self.t("settings.dataStorage.desc")),
            )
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
                div()
                    .pt(px(14. * s))
                    .border_t(px(0.5))
                    .border_color(self.colors.line_soft)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8. * s))
                    .child(self.ol_button(
                        "privacy-defaults",
                        self.t("settings.recording.comboResetBtn"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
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
                    .child(self.ol_button_icon(
                        "data-dir",
                        "archive",
                        self.backend.data_dir().display().to_string(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| cx.open_with_system(view.backend.data_dir()),
                    )),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(self.settings_section().child(self.permission_controls(cx)))
            .child(data)
            .when(
                crate::profile_copy::available(self.backend.data_dir()),
                |body| {
                    body.child(
                        self.settings_section().child(
                            self.row()
                                .flex_wrap()
                                .gap(px(8. * s))
                                .child(self.import_button(cx))
                                .child(self.import_providers_button(cx)),
                        ),
                    )
                },
            )
    }

    pub(super) fn about_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let compact_row = |label: String, first: bool, control: gpui::AnyElement| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16. * s))
                .py(px(5. * s))
                .when(!first, |row| {
                    row.border_t(px(0.5)).border_color(c.line_soft)
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(14.5 * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.ink)
                        .child(label),
                )
                .child(div().flex_shrink_0().child(control))
        };

        let hero = self.card().p(px(14. * s)).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(14. * s))
                .child(
                    gpui::img(crate::assets::app_icon())
                        .size(px(46. * s))
                        .rounded(px(12. * s))
                        .shadow(c.shadow_sm())
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2. * s))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8. * s))
                                .child(
                                    div()
                                        .text_size(px(18.5 * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.ink)
                                        .child("OpenLess"),
                                )
                                .child(self.pill(
                                    format!("v{}", env!("CARGO_PKG_VERSION")),
                                    crate::desktop::components::PillTone::Default,
                                    crate::desktop::components::PillSize::Sm,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(13. * s))
                                .text_color(c.ink_3)
                                .child(self.t("modal.about.tagline")),
                        ),
                )
                .child(self.update_controls(cx)),
        );

        let resources = self
            .card()
            .px(px(18. * s))
            .py(px(4. * s))
            .gap_0()
            .child(compact_row(
                self.t("aboutResources.website"),
                true,
                self.ol_button(
                    "about-website",
                    "openless.top ↗",
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://openless.top"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("aboutResources.docs"),
                false,
                self.ol_button(
                    "modal.about.docsBtn",
                    format!("{} ↗", self.t("modal.about.docs")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let url = if view.catalog.language().starts_with("zh") {
                            "https://openless.top/zh/docs/installation/"
                        } else {
                            "https://openless.top/en/docs/installation/"
                        };
                        cx.open_url(url);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.source"),
                false,
                self.ol_button(
                    "modal.about.source",
                    "GitHub ↗",
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.feedback"),
                false,
                self.ol_button(
                    "modal.about.feedbackBtn",
                    self.t("modal.about.feedbackBtn"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless/issues"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.about.qq"),
                false,
                self.ol_button(
                    "modal.about.qq",
                    format!("{} ↗", self.t("modal.about.qq")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let url = if view.catalog.language().starts_with("zh") {
                            "https://openless.top/zh/community/"
                        } else {
                            "https://openless.top/en/community/"
                        };
                        cx.open_url(url);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("modal.sections.releaseNotes"),
                false,
                self.ol_button(
                    "modal.sections.releaseNotes",
                    format!("{} ↗", self.t("modal.sections.releaseNotes")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |_, _, cx| cx.open_url("https://github.com/Open-Less/openless/releases"),
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("shell.footer.helpPopover.credits"),
                false,
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(6. * s))
                    .child(self.ol_button(
                        "credit-gh-activity",
                        "Rare UI · GitHub Activity",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://rareui.com/components/githubactivity"),
                    ))
                    .child(self.ol_button(
                        "credit-pw-input",
                        "Rare UI · Password Input",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://www.rareui.com/components/passwordinput"),
                    ))
                    .child(self.ol_button(
                        "credit-toast",
                        "Rare UI · Toast",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://www.rareui.com/components/toast"),
                    ))
                    .child(self.ol_button(
                        "credit-promptbox",
                        "Rare UI · Prompt Box",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://rareui.com/components/promptbox"),
                    ))
                    .child(self.ol_button(
                        "credit-kubai",
                        "Kubai Icons",
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |_, _, cx| cx.open_url("https://icons.kubai.design/"),
                    ))
                    .into_any_element(),
            ));

        let auto_on = p.auto_update_check;
        let beta_on = crate::desktop::updates::effective_beta(p);
        let updates = self
            .card()
            .px(px(18. * s))
            .py(px(4. * s))
            .gap_0()
            .child(compact_row(
                self.t("settings.recording.autoUpdateCheckLabel"),
                true,
                self.ol_switch(
                    "settings.recording.autoUpdateCheckLabel",
                    auto_on,
                    false,
                    false,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| p.auto_update_check = next);
                    },
                )
                .into_any_element(),
            ))
            .child(compact_row(
                self.t("settings.about.betaChannelToggleLabel"),
                false,
                self.ol_switch(
                    "settings.about.betaChannelToggleLabel",
                    beta_on,
                    false,
                    false,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| {
                            p.update_channel = if next {
                                UpdateChannel::Beta
                            } else {
                                UpdateChannel::Stable
                            };
                            p.update_channel_explicit = true;
                        });
                    },
                )
                .into_any_element(),
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16. * s))
                    .py(px(6. * s))
                    .border_t(px(0.5))
                    .border_color(c.line_soft)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(13. * s))
                            .text_color(c.ink_3)
                            .child(self.t("desktopGuide.reopenHint")),
                    )
                    .child(
                        div().flex_shrink_0().child(self.ol_button(
                            "reopen",
                            self.t("desktopGuide.reopen"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| {
                                if view.preference(window, cx, |prefs| {
                                    prefs.onboarding_step = Some("welcome".into());
                                    prefs.onboarding_answers.clear();
                                }) {
                                    view.navigate(Page::Guide, window, cx);
                                }
                            },
                        )),
                    ),
            );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(hero)
            .child(resources)
            .child(updates)
    }
}
