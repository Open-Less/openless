use super::{Desktop, Page};
use crate::locale::LANGUAGES;
use gpui::{Context, Div, FontWeight, Stateful, Window, div, prelude::*, px};
use gpui_component::input::Input;
use openless_core::{HotkeyMode, UserPreferences};

const SECTIONS: [&str; 8] = [
    "general",
    "shortcuts",
    "services",
    "cloudServices",
    "appearance",
    "privacy",
    "advanced",
    "about",
];

impl Desktop {
    pub(super) fn font_family(&self, role: &str) -> Option<&'static str> {
        let names = match self.settings.typography.fonts.get(role)?.as_str() {
            "humanist" => ["Avenir Next", "Aptos", "Noto Sans"],
            "cjk" => ["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC"],
            "serif" => ["New York", "Georgia", "Noto Serif"],
            "song" => ["Songti SC", "SimSun", "Noto Serif CJK SC"],
            "mono" => ["SF Mono", "Cascadia Code", "DejaVu Sans Mono"],
            "menlo" => ["Menlo", "Consolas", "Liberation Mono"],
            _ => return None,
        };
        Some(
            names[if cfg!(target_os = "macos") {
                0
            } else if cfg!(windows) {
                1
            } else {
                2
            }],
        )
    }

    pub(super) fn reading_width(&self) -> f32 {
        match self.settings.typography.width.as_str() {
            "narrow" => 600.,
            "wide" => 960.,
            _ => 760.,
        }
    }

    pub(super) fn settings_header(&self, cx: &Context<Self>) -> Div {
        let title = if self.page == Page::Models {
            self.t("modal.serviceViews.models")
        } else {
            self.t(&format!("modal.sections.{}", self.section))
        };
        let mut header = self
            .row()
            .child(
                div()
                    .flex_1()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(self.label(self.t("modal.autoSaveHint")));
        if self.detail.is_some() || self.page == Page::Models {
            header =
                header.child(
                    self.button("up", self.t("modal.back"), cx, |view, window, cx| {
                        if view.page == Page::Models {
                            view.navigate(Page::Services, window, cx);
                        } else {
                            view.detail = None;
                            cx.notify();
                        }
                    }),
                );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(self.label(self.t(&format!("modal.descriptions.{}", self.section))))
    }

    pub(super) fn settings_sidebar(&self, cx: &Context<Self>) -> Stateful<Div> {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut sidebar = div()
            .id("settings-nav")
            .flex()
            .flex_col()
            .gap_1()
            .h_full()
            .w(px(272.))
            .flex_shrink_0()
            .px_4()
            .py_6()
            .bg(self.colors.sidebar)
            .overflow_y_scroll()
            .child(
                self.link("back-to-app", "modal.back", self.return_page, cx)
                    .justify_start()
                    .mb_4(),
            )
            .child(div().mb_2().child(Input::new(&self.input)));
        let mut found = false;
        for (section, icon) in SECTIONS.into_iter().zip([
            "mic", "bolt", "style", "cloud", "settings", "shield", "flask", "info",
        ]) {
            let title = self.t(&format!("modal.sections.{section}"));
            let keywords = self.t(&format!("modal.searchKeywords.{section}"));
            if !query.is_empty()
                && !title.to_lowercase().contains(&query)
                && !keywords.to_lowercase().contains(&query)
            {
                continue;
            }
            found = true;
            let colors = self.colors;
            sidebar = sidebar.child(
                self.row()
                    .id(section)
                    .cursor_pointer()
                    .tab_stop(true)
                    .px_3()
                    .min_h(px(46.))
                    .rounded(px(12.))
                    .when(self.section == section, |row| {
                        row.bg(colors.active).font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(move |row| row.bg(colors.active))
                    .child(crate::assets::icon(icon))
                    .child(title)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let page = match section {
                            "services" => Page::Services,
                            "cloudServices" => Page::Sync,
                            _ => Page::Settings,
                        };
                        view.navigate(page, window, cx);
                        view.section = section;
                        view.detail = None;
                        view.binding_shortcut = false;
                        window.focus(&view.focus);
                        cx.notify();
                    })),
            );
        }
        if !found {
            sidebar = sidebar.child(self.label(self.t("modal.noResults")));
        }
        sidebar
            .child(div().flex_1())
            .child(
                self.button(
                    "help",
                    self.t("modal.sections.helpCenter"),
                    cx,
                    |_, _, cx| {
                        cx.open_url("https://openless.top/en/docs/installation/");
                    },
                )
                .justify_start(),
            )
            .child(
                self.button(
                    "release-notes",
                    self.t("modal.sections.releaseNotes"),
                    cx,
                    |_, _, cx| {
                        cx.open_url("https://github.com/Open-Less/openless/releases");
                    },
                )
                .justify_start(),
            )
    }

    fn switch(
        &self,
        key: &'static str,
        checked: bool,
        cx: &Context<Self>,
        change: fn(&mut UserPreferences, bool),
    ) -> Div {
        let colors = self.colors;
        self.row()
            .min_h(px(52.))
            .border_b_1()
            .border_color(colors.line)
            .child(div().flex_1().child(self.t(key)))
            .child(
                self.row()
                    .id(key)
                    .tab_stop(true)
                    .cursor_pointer()
                    .w(px(40.))
                    .h(px(23.))
                    .rounded_full()
                    .p(px(3.))
                    .bg(if checked {
                        colors.accent
                    } else {
                        colors.active
                    })
                    .when(checked, |row| row.justify_end())
                    .child(div().size(px(17.)).rounded_full().bg(gpui::white()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.update_setting(cx, move |prefs| change(prefs, !checked));
                    })),
            )
    }

    pub(super) fn settings_page(&self, cx: &Context<Self>) -> Div {
        let prefs = self.backend.get_preferences();
        match self.section {
            "appearance" => self.appearance_settings(cx),
            "shortcuts" => self.shortcuts(&prefs, cx),
            "privacy" => {
                let mut days = self
                    .row()
                    .child(self.label(self.t("settings.recording.historyRetentionLabel")));
                for duration in [7, 30, 90, 365] {
                    days = days.child(
                        self.button(
                            ("days", duration as usize),
                            duration.to_string(),
                            cx,
                            move |view, _, cx| {
                                view.update_setting(cx, move |p| {
                                    p.history_retention_days = duration
                                })
                            },
                        )
                        .when(duration == prefs.history_retention_days, |b| {
                            b.bg(self.colors.muted)
                        }),
                    );
                }
                self.card().child(self.permission_controls(cx)).child(days)
            }
            "advanced" => self
                .card()
                .child(self.switch(
                    "settings.network.useSystemProxyLabel",
                    prefs.use_system_proxy,
                    cx,
                    |p, v| p.use_system_proxy = v,
                ))
                .child(self.switch(
                    "settings.recording.stableTranscriptionLabel",
                    prefs.stable_transcription_enabled,
                    cx,
                    |p, v| p.stable_transcription_enabled = v,
                ))
                .child(self.switch(
                    "settings.dictationReferences.enabledLabel",
                    prefs.dictation_references_enabled,
                    cx,
                    |p, v| p.dictation_references_enabled = v,
                )),
            "about" => self
                .card()
                .child(format!("OpenLess {}", env!("CARGO_PKG_VERSION")))
                .child(self.t("modal.about.tagline"))
                .child(self.button(
                    "check-updates",
                    self.t("modal.about.checkUpdate"),
                    cx,
                    |_, _, cx| {
                        cx.open_url("https://github.com/Open-Less/openless/releases");
                    },
                ))
                .child(self.button(
                    "guide",
                    self.t("desktopGuide.reopen"),
                    cx,
                    |view, window, cx| {
                        view.navigate(Page::Guide, window, cx);
                    },
                )),
            _ => self.general(&prefs, cx),
        }
    }

    fn general(&self, prefs: &UserPreferences, cx: &Context<Self>) -> Div {
        match self.detail {
            Some("recording") => self.recording_settings(cx),
            Some("capsule") => self
                .card()
                .child(self.switch(
                    "settings.recording.capsuleLabel",
                    prefs.show_capsule,
                    cx,
                    |p, v| p.show_capsule = v,
                ))
                .child(self.switch(
                    "settings.recording.capsuleTranscriptLabel",
                    prefs.capsule_transcript_enabled,
                    cx,
                    |p, v| p.capsule_transcript_enabled = v,
                )),
            Some("textInput") => self
                .card()
                .child(self.switch(
                    "settings.recording.restoreClipboardLabel",
                    prefs.restore_clipboard_after_paste,
                    cx,
                    |p, v| p.restore_clipboard_after_paste = v,
                ))
                .child(self.switch(
                    "settings.recording.insertAtCurrentCursorLabel",
                    prefs.insert_at_current_cursor,
                    cx,
                    |p, v| p.insert_at_current_cursor = v,
                )),
            Some("phone") => self.remote_input(cx),
            Some("translation") => {
                let mut row = self.row().child(self.t("shiftTranslation.count"));
                for n in 1..=3 {
                    row = row.child(
                        self.button(
                            ("taps", n as usize),
                            n.to_string(),
                            cx,
                            move |view, _, cx| {
                                view.update_setting(cx, move |p| {
                                    p.translation_shift_tap_count = std::num::NonZeroU8::new(n)
                                })
                            },
                        )
                        .when(
                            prefs
                                .translation_shift_tap_count
                                .map(|count| count.get())
                                .unwrap_or(1)
                                == n,
                            |b| b.bg(self.colors.muted),
                        ),
                    );
                }
                self.card()
                    .child(row)
                    .child(self.label(self.t("shiftTranslation.scope")))
            }
            _ => {
                let mut panel = div()
                    .flex()
                    .flex_col()
                    .rounded(px(24.))
                    .bg(self.colors.muted)
                    .p_2();
                for (name, icon) in [
                    ("recording", "mic"),
                    ("translation", "translate"),
                    ("capsule", "layout"),
                    ("textInput", "pencil"),
                    ("phone", "link"),
                ] {
                    let (title, description) = if name == "translation" {
                        (
                            self.t("shiftTranslation.title"),
                            self.t("shiftTranslation.description"),
                        )
                    } else {
                        (
                            self.t(&format!("settings.generalPages.{name}Title")),
                            self.t(&format!("settings.generalPages.{name}Desc")),
                        )
                    };
                    let colors = self.colors;
                    panel = panel.child(
                        self.row()
                            .id(name)
                            .tab_stop(true)
                            .cursor_pointer()
                            .min_h(px(84.))
                            .px_4()
                            .gap_4()
                            .rounded(px(16.))
                            .hover(move |row| row.bg(colors.active))
                            .child(crate::assets::icon(icon))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                                    .child(self.label(description)),
                            )
                            .child(crate::assets::icon("chevRight"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.detail = Some(name);
                                cx.notify();
                            })),
                    );
                }
                panel
            }
        }
    }

    fn shortcuts(&self, prefs: &UserPreferences, cx: &Context<Self>) -> Div {
        let key = &prefs.dictation_hotkey;
        let shortcut = key
            .modifiers
            .iter()
            .chain([&key.primary])
            .cloned()
            .collect::<Vec<_>>()
            .join(" + ");
        let button = self.button(
            "record-binding",
            if self.binding_shortcut {
                self.t("settings.recording.comboRecordHint")
            } else {
                shortcut
            },
            cx,
            |view, window, cx| {
                window.focus(&view.focus);
                view.binding_shortcut = true;
                cx.notify();
            },
        );
        let mut modes = self
            .row()
            .child(div().flex_1().child(self.t("settings.recording.modeLabel")));
        for (key, mode) in [
            ("modeToggle", HotkeyMode::Toggle),
            ("modeHold", HotkeyMode::Hold),
            ("modeAuto", HotkeyMode::Auto),
        ] {
            modes = modes.child(
                self.button(
                    key,
                    self.t(&format!("settings.recording.{key}")),
                    cx,
                    move |view, _, cx| view.update_setting(cx, move |p| p.hotkey.mode = mode),
                )
                .when(mode == prefs.hotkey.mode, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        self.card()
            .child(
                self.row()
                    .justify_between()
                    .child(self.t("settings.recording.hotkeyLabel"))
                    .child(button),
            )
            .child(modes)
            .child(self.label(self.t("settings.recording.modeDesc")))
    }

    pub(super) fn capture_binding(&mut self, key: &gpui::Keystroke, cx: &mut Context<Self>) {
        self.binding_shortcut = false;
        if key.key == "escape" {
            cx.notify();
            return;
        }
        let modifiers: Vec<_> = [
            (key.modifiers.control, "Ctrl"),
            (key.modifiers.alt, "Alt"),
            (key.modifiers.shift, "Shift"),
            (key.modifiers.platform, "Meta"),
        ]
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, key)| key.to_string())
        .collect();
        if modifiers.is_empty() && key.key.chars().count() == 1 {
            self.notice = Some(self.t("settings.recording.comboConflict"));
            cx.notify();
            return;
        }
        let binding = openless_core::ShortcutBinding {
            primary: key.key.clone(),
            modifiers,
        };
        self.update_setting(cx, move |prefs| prefs.dictation_hotkey = binding);
    }

    fn remote_input(&self, cx: &Context<Self>) -> Div {
        let prefs = self.backend.get_preferences();
        let status = self.backend.services().remote_input.status();
        let mut panel = self.card().child(self.t("settings.remoteInput.enableDesc"));
        match status {
            Ok(status) => {
                let enabled = prefs.remote_input_enabled;
                panel = panel.child(self.button(
                    "remote-toggle",
                    self.t(if enabled {
                        "settings.advanced.disable"
                    } else {
                        "settings.advanced.enable"
                    }),
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            let (mut prefs, revision) = backend.settings_snapshot();
                            let previous = openless_core::RemoteInputConfig {
                                enabled: prefs.remote_input_enabled,
                                port: prefs.remote_input_port,
                            };
                            let next = openless_core::RemoteInputConfig {
                                enabled: !enabled,
                                port: previous.port,
                            };
                            let api = &backend.services().remote_input;
                            api.configure(next).await?;
                            prefs.remote_input_enabled = !enabled;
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
                    },
                ));
                for url in status.urls {
                    panel = panel.child(self.label(url));
                }
            }
            Err(error) => panel = panel.child(self.label(error.to_string())),
        }
        panel
    }

    fn appearance_settings(&self, cx: &Context<Self>) -> Div {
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
                .get("ui")
                .is_some_and(|font| font == id);
            fonts = fonts.child(
                self.button(
                    gpui::SharedString::from(format!("font-{id}")),
                    name,
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |settings| {
                            for role in ["ui", "body", "title", "numbers"] {
                                settings.typography.fonts.insert(role.into(), id.into());
                            }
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
        panel.child(scales).child(self.switch(
            "settings.theme.activityHeatmapLabel",
            prefs.show_overview_activity_heatmap,
            cx,
            |prefs, value| prefs.show_overview_activity_heatmap = value,
        ))
    }

    fn recording_settings(&self, cx: &Context<Self>) -> Div {
        let mut panel = self
            .card()
            .child(self.label(self.t("settings.recording.microphoneLabel")));
        let prefs = self.backend.get_preferences();
        for (i, device) in std::iter::once(String::new())
            .chain(self.data.microphones.iter().cloned())
            .enumerate()
        {
            let selected = device == prefs.microphone_device_name;
            let label = if device.is_empty() {
                self.t("settings.recording.microphoneDefault")
            } else {
                device.clone()
            };
            panel = panel.child(
                self.button(("microphone", i), label, cx, move |view, _, cx| {
                    let name = device.clone();
                    view.update_setting(cx, move |prefs| prefs.microphone_device_name = name);
                })
                .when(selected, |button| button.bg(self.colors.muted)),
            );
        }
        panel
            .child(self.switch(
                "settings.recording.audioCueLabel",
                prefs.audio_cue_on_record,
                cx,
                |p, v| p.audio_cue_on_record = v,
            ))
            .child(self.switch(
                "settings.recording.muteDuringRecordingLabel",
                prefs.mute_during_recording,
                cx,
                |p, v| p.mute_during_recording = v,
            ))
            .child(self.switch(
                "settings.recording.silenceAutoStopLabel",
                prefs.silence_auto_stop_enabled,
                cx,
                |p, v| p.silence_auto_stop_enabled = v,
            ))
            .child(self.switch(
                "settings.recording.audioEnhancementLabel",
                prefs.audio_enhancement_enabled,
                cx,
                |p, v| p.audio_enhancement_enabled = v,
            ))
            .child(self.switch(
                "settings.recording.echoCancellationLabel",
                prefs.echo_cancellation_enabled,
                cx,
                |p, v| p.echo_cancellation_enabled = v,
            ))
    }
}
