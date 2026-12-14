use super::editor::Field;
use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone};
use crate::desktop::theme::{RADIUS_CARD, RADIUS_CONTROL, RADIUS_PANEL};
use openless_core::{
    audio_dsp::{AecMode, AudioDspConfig, AudioDspStage},
    shared_types::{VocabularyLearningSettings, VocabularySuggestionPosition},
    web_search::SearchProvider,
};

pub(super) fn provider_name(provider: &SearchProvider) -> &'static str {
    match provider {
        SearchProvider::Auto | SearchProvider::Free => "Free",
        SearchProvider::FreeSerp => "Free SERP",
        SearchProvider::Hybrid => "DeepSeek + Free",
        SearchProvider::Bing => "Bing",
        SearchProvider::Tavily => "Tavily",
        SearchProvider::Brave => "Brave",
        SearchProvider::Searxng => "SearXNG",
        SearchProvider::Off => "Off",
    }
}

impl Desktop {
    pub(super) fn advanced(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        match self.detail {
            Some("localModels") => self
                .settings_section()
                .gap(px(10. * s))
                .child(self.label(self.t("experimentalAsr.description")))
                .child(self.label(self.t("experimentalAsr.memoryHint")))
                .child(
                    self.row()
                        .flex_wrap()
                        .pt(px(6. * s))
                        .child(self.ol_button(
                            "local-asr",
                            self.t("modal.serviceViews.models"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| view.navigate(Page::Models, window, cx),
                        ))
                        .child(self.ol_button(
                            "asr",
                            self.t("overview.actions.services"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| view.navigate(Page::Services, window, cx),
                        )),
                ),
            Some("intentRouting") => self.routing_settings(cx),
            Some("dictationReferences") => self.settings_section().child(self.switch(
                "settings.dictationReferences.enabledLabel",
                p.dictation_references_enabled,
                cx,
                |p, v| p.dictation_references_enabled = v,
            )),
            Some("cursorContext") => self.awareness(p, cx),
            Some("voiceEnhancement") if self.settings_ui.dsp => self.dsp(p, cx),
            Some("voiceEnhancement") => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(14. * s))
                .child(
                    self.settings_section()
                        .child(self.switch(
                            "settings.recording.echoCancellationLabel",
                            p.echo_cancellation_enabled,
                            cx,
                            |p, v| p.echo_cancellation_enabled = v,
                        ))
                        .child(self.switch(
                            "settings.recording.audioEnhancementLabel",
                            p.audio_enhancement_enabled,
                            cx,
                            |p, v| p.audio_enhancement_enabled = v,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .p(px(8. * s))
                        .rounded(px(RADIUS_CARD * s))
                        .bg(c.surface_raised)
                        .child(
                            div()
                                .id("dsp")
                                .tab_index(0)
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(12. * s))
                                .p(px(14. * s))
                                .rounded(px(20. * s))
                                .cursor_pointer()
                                .hover(move |st| st.bg(c.surface_2))
                                .child(
                                    div()
                                        .size(px(36. * s))
                                        .rounded(px(RADIUS_CONTROL * s))
                                        .bg(c.surface_2)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(c.ink_2)
                                        .child(crate::assets::icon("mic").size(px(18. * s))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3. * s))
                                        .child(
                                            div()
                                                .text_size(px(14. * s))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(c.ink)
                                                .child(self.t("settings.recording.dsp.title")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12. * s))
                                                .text_color(c.ink_3)
                                                .child(
                                                    self.t("settings.recording.dsp.description"),
                                                ),
                                        ),
                                )
                                .child(
                                    crate::assets::icon("chevRight")
                                        .size(px(16. * s))
                                        .text_color(c.ink_4),
                                )
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.settings_ui.dsp = true;
                                    cx.notify();
                                })),
                        ),
                ),
            Some("liveInput") => {
                let tsf_ready = p.windows_insertion_mode
                    == openless_core::shared_types::WindowsInsertionMode::Tsf;
                self.settings_section().child(
                    self.setting_row("settings.advanced.windowsCompositionInputLabel")
                        .child(self.ol_switch(
                            "settings.advanced.windowsCompositionInputLabel",
                            p.windows_composition_input,
                            false,
                            self.pending || !tsf_ready,
                            cx,
                            |view, next, _, cx| {
                                view.update_control(
                                    "settings.advanced.windowsCompositionInputLabel",
                                    cx,
                                    move |p| p.windows_composition_input = next,
                                );
                            },
                        )),
                )
            }
            Some("polishStrategy") => self
                .settings_section()
                .gap(px(10. * s))
                .child(self.switch(
                    "settings.recording.polishStrategyEnabledLabel",
                    p.polish_strategy_enabled,
                    cx,
                    |p, v| p.polish_strategy_enabled = v,
                ))
                .child(self.edit_setting(Field::Script, cx))
                .child(
                    div()
                        .w_full()
                        .p(px(12. * s))
                        .rounded(px(RADIUS_PANEL * s))
                        .bg(c.surface_raised)
                        .text_size(px(12. * s))
                        .text_color(c.ink_2)
                        .font_family("monospace")
                        .line_clamp(10)
                        .child(p.polish_strategy_script.clone()),
                )
                .child(
                    div().pt(px(4. * s)).child(self.ol_button_icon(
                        "copy-strategy",
                        "copy",
                        self.t("settings.recording.polishStrategySkillCopy"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let instructions = format!(
                                "{}\n{}\n{}",
                                view.t("settings.recording.polishStrategyScriptDesc"),
                                openless_core::polish_strategy::INPUT_KEYS.join(", "),
                                view.t("settings.recording.polishStrategyScriptPlaceholder")
                            );
                            view.copy(instructions, cx);
                        },
                    )),
                ),
            Some("webSearch") => self.search_settings(cx),
            Some("startupDiagnostics") => self.diagnostics(cx),
            Some("customSyncServer") => self
                .settings_section()
                .gap(px(8. * s))
                .child(self.label(self.t("cloudSyncE2ee.customServerHint")))
                .child(self.edit_setting(Field::Server, cx))
                .when_some(p.sync_custom_server_origin.clone(), |card, url| {
                    card.child(
                        div()
                            .px(px(12. * s))
                            .py(px(8. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .bg(c.surface_raised)
                            .text_size(px(12.5 * s))
                            .font_family("monospace")
                            .text_color(c.ink_2)
                            .child(url),
                    )
                }),
            Some("debug") => self
                .settings_section()
                .child(self.switch(
                    "settings.recording.recordAudioForDebugLabel",
                    p.record_audio_for_debug,
                    cx,
                    |p, v| {
                        p.record_audio_for_debug = v;
                        if v && !p.debug_archive_processed && !p.debug_archive_raw {
                            p.debug_archive_processed = true;
                        }
                    },
                ))
                .when(p.record_audio_for_debug, |card| {
                    card.child(self.switch(
                        "settings.recording.debugArchiveProcessedLabel",
                        p.debug_archive_processed,
                        cx,
                        |p, v| p.debug_archive_processed = v,
                    ))
                    .child(self.switch(
                        "settings.recording.debugArchiveRawLabel",
                        p.debug_archive_raw,
                        cx,
                        |p, v| p.debug_archive_raw = v,
                    ))
                    .child(self.number_control(
                        "settings.recording.audioRecordingMaxEntriesLabel",
                        p.audio_recording_max_entries.unwrap_or(200) as i32,
                        1..=200,
                        1,
                        cx,
                        |p, v| p.audio_recording_max_entries = Some(v as u32),
                    ))
                })
                .child(self.switch(
                    "settings.network.useSystemProxyLabel",
                    p.use_system_proxy,
                    cx,
                    |p, v| p.use_system_proxy = v,
                ))
                .child(self.hotword_inspector(cx))
                .child(
                    div()
                        .pt(px(14. * s))
                        .border_t(px(0.5))
                        .border_color(c.line_soft)
                        .child(self.ol_button_icon(
                            "recordings",
                            "archive",
                            self.t("settings.recording.historyGroupTitle"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            |view, _, cx| {
                                let folder = view.backend.data_dir().join("recordings");
                                if folder.is_dir() {
                                    cx.open_with_system(&folder);
                                } else {
                                    cx.open_with_system(view.backend.data_dir());
                                }
                            },
                        )),
                ),
            _ => self.section_list(cx),
        }
    }

    fn toggle_hotword_inspector(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.settings_ui.hotword_capture_id.take() {
            let _ = openless_core::asr::hotword_trace::control("stop", &id);
            self.settings_ui.hotword_rows.clear();
            self.settings_ui.hotword_error = false;
            self.settings_ui.hotword_task = None;
            cx.notify();
            return;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.settings_ui.hotword_error = false;
        self.settings_ui.hotword_rows.clear();
        match openless_core::asr::hotword_trace::control("start", &id) {
            Ok(Some(rows)) => {
                self.settings_ui.hotword_capture_id = Some(id.clone());
                self.settings_ui.hotword_rows = rows;
                let poll_id = id.clone();
                self.settings_ui.hotword_task = Some(cx.spawn(async move |view, cx| {
                    let started = std::time::Instant::now();
                    while started.elapsed() < std::time::Duration::from_secs(300) {
                        gpui::Timer::after(std::time::Duration::from_secs(2)).await;
                        let result = openless_core::asr::hotword_trace::control("read", &poll_id);
                        let keep_going = view
                            .update(cx, |view, cx| {
                                if view.settings_ui.hotword_capture_id.as_deref()
                                    != Some(poll_id.as_str())
                                {
                                    return false;
                                }
                                match result {
                                    Ok(Some(rows)) => {
                                        view.settings_ui.hotword_rows = rows;
                                        cx.notify();
                                        true
                                    }
                                    Ok(None) => {
                                        view.settings_ui.hotword_capture_id = None;
                                        view.settings_ui.hotword_rows.clear();
                                        view.settings_ui.hotword_task = None;
                                        cx.notify();
                                        false
                                    }
                                    Err(_) => {
                                        view.settings_ui.hotword_error = true;
                                        view.settings_ui.hotword_capture_id = None;
                                        view.settings_ui.hotword_rows.clear();
                                        view.settings_ui.hotword_task = None;
                                        cx.notify();
                                        false
                                    }
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            return;
                        }
                    }
                    let _ = openless_core::asr::hotword_trace::control("stop", &poll_id);
                    let _ = view.update(cx, |view, cx| {
                        if view.settings_ui.hotword_capture_id.as_deref()
                            == Some(poll_id.as_str())
                        {
                            view.settings_ui.hotword_capture_id = None;
                            view.settings_ui.hotword_rows.clear();
                            view.settings_ui.hotword_task = None;
                            cx.notify();
                        }
                    });
                }));
            }
            _ => {
                self.settings_ui.hotword_error = true;
            }
        }
        cx.notify();
    }

    fn hotword_inspector(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let active = self.settings_ui.hotword_capture_id.is_some();
        let mut section = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(self.setting_row_2col(
                self.t("settings.debug.hotwordLabel"),
                Some(gpui::SharedString::from(self.t("settings.debug.hotwordDesc"))),
                self.ol_button(
                    "hotword-inspector-toggle",
                    self.t(if active {
                        "settings.debug.hotwordStop"
                    } else {
                        "settings.debug.hotwordStart"
                    }),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| view.toggle_hotword_inspector(cx),
                )
                .into_any_element(),
            ));

        if self.settings_ui.hotword_error {
            section = section.child(
                div()
                    .text_size(px(12. * s))
                    .text_color(c.err)
                    .child(self.t("settings.debug.hotwordError")),
            );
        }

        if active {
            let mut box_el = div()
                .w_full()
                .p(px(12. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .bg(c.surface_2)
                .border_1()
                .border_color(c.line_soft)
                .flex()
                .flex_col()
                .gap(px(10. * s));
            if self.settings_ui.hotword_rows.is_empty() {
                box_el = box_el.child(
                    div()
                        .text_size(px(12. * s))
                        .text_color(c.ink_3)
                        .child(self.t("settings.debug.hotwordWait")),
                );
            } else {
                for row in &self.settings_ui.hotword_rows {
                    let time_str = chrono::DateTime::from_timestamp_millis(row.sent_at)
                        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
                        .unwrap_or_default();
                    let candidates = self
                        .t("settings.debug.hotwordCandidates")
                        .replace("{{n}}", &row.candidates.to_string());
                    let header = format!("{time_str} · {} · {candidates}", row.provider);
                    let mut entry = div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4. * s))
                        .child(
                            div()
                                .text_size(px(12.5 * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.ink)
                                .child(header),
                        );
                    if row.fields.is_empty() {
                        entry = entry.child(
                            div()
                                .text_size(px(12. * s))
                                .text_color(c.ink_3)
                                .child(self.t("settings.debug.hotwordNone")),
                        );
                    } else {
                        for field in &row.fields {
                            let mut words = field.words.join(" · ");
                            if field.count > field.words.len() {
                                words.push_str(" …");
                            }
                            entry = entry.child(
                                div()
                                    .pl(px(8. * s))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2. * s))
                                    .child(
                                        div()
                                            .text_size(px(11.5 * s))
                                            .font_family("monospace")
                                            .text_color(c.ink_2)
                                            .child(format!("{} · {}", field.name, field.count)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12. * s))
                                            .text_color(c.ink_3)
                                            .child(words),
                                    ),
                            );
                        }
                    }
                    box_el = box_el.child(entry);
                }
            }
            section = section.child(box_el);
        }

        section
    }

    fn routing_settings(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let Some(chosen) = &self.data.intent else {
            return self.settings_section().child(self.empty_state_card(
                "sparkle",
                if self.loading {
                    EmptyStateKind::Neutral
                } else {
                    EmptyStateKind::Failed
                },
                self.t(if self.loading {
                    "common.loading"
                } else {
                    "askEntrySettings.loadFailed"
                }),
                (!self.loading)
                    .then(|| gpui::SharedString::from(self.t("askEntrySettings.restoreDefaultsHint"))),
                (!self.loading).then(|| {
                    self.ol_button(
                        "restore-ask-defaults",
                        self.t("askEntrySettings.restoreDefaults"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let root = view.backend.data_dir().to_owned();
                            view.pending_toast = Some(view.t("common.saved"));
                            view.perform(cx, async move {
                                crate::app_service::reset_entry_settings(&root)
                            });
                        },
                    )
                    .into_any_element()
                }),
            ));
        };
        let mut panel = self.settings_section().gap(px(8. * s));
        for mode in ["semanticHybrid", "separateModel", "mainModelTool"] {
            let active = chosen == mode;
            panel = panel.child(
                div()
                    .id(mode)
                    .tab_index(0)
                    .w_full()
                    .p(px(14. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(if active {
                        c.blue_soft
                    } else {
                        c.surface_raised
                    })
                    .border_1()
                    .border_color(if active {
                        c.pill_blue_border
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(move |st| {
                        if active {
                            st
                        } else {
                            st.bg(c.surface_2)
                        }
                    })
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12. * s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4. * s))
                            .child(
                                div()
                                    .text_size(px(13.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { c.blue } else { c.ink })
                                    .child(self.t(&format!("askEntrySettings.{mode}"))),
                            )
                            .child(
                                div()
                                    .text_size(px(12. * s))
                                    .text_color(c.ink_3)
                                    .child(self.t(&format!("askEntrySettings.{mode}Hint"))),
                            ),
                    )
                    .when(active, |row| {
                        row.child(
                            crate::assets::icon("check")
                                .size(px(15. * s))
                                .text_color(c.blue)
                                .flex_shrink_0(),
                        )
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let root = view.backend.data_dir().to_owned();
                        view.pending_toast = Some(view.t("common.saved"));
                        view.perform(cx, async move {
                            crate::app_service::save_entry_intent_mode(&root, mode)
                        });
                    })),
            );
        }
        panel
    }

    fn search_settings(&self, cx: &Context<Self>) -> Div {
        use SearchProvider::*;
        let s = self.scale();
        let c = self.colors;
        let Some(cfg) = &self.data.search_config else {
            return self.settings_section().child(self.empty_state_card(
                "search",
                if self.loading {
                    EmptyStateKind::Neutral
                } else {
                    EmptyStateKind::Failed
                },
                self.t(if self.loading {
                    "common.loading"
                } else {
                    "emptyStates.failed.settingsTitle"
                }),
                None,
                (!self.loading).then(|| {
                    self.ol_button(
                        "retry",
                        self.t("common.retry"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| view.reload(cx),
                    )
                    .into_any_element()
                }),
            ));
        };
        let mut panel = self.settings_section().gap(px(8. * s));
        for provider in [Free, FreeSerp, Hybrid, Bing, Tavily, Brave, Searxng, Off] {
            let current = cfg.provider == provider || (cfg.provider == Auto && provider == Free);
            let title = provider_name(&provider);
            let needs_config = matches!(provider, Hybrid | Tavily | Brave | Searxng);
            let saved_entry = cfg.provider_configs.get(provider.as_key());
            let has_key = if current {
                !cfg.api_key.trim().is_empty()
            } else {
                saved_entry.is_some_and(|e| !e.api_key.trim().is_empty())
            };
            let has_endpoint = if current {
                !cfg.endpoint.trim().is_empty()
            } else {
                saved_entry.is_some_and(|e| !e.endpoint.trim().is_empty())
            };
            let configured = match provider {
                Searxng => has_endpoint,
                Hybrid | Tavily | Brave => has_key,
                _ => false,
            };
            panel = panel.child(
                div()
                    .id(title)
                    .tab_index(0)
                    .w_full()
                    .px(px(14. * s))
                    .py(px(11. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(if current {
                        c.blue_soft
                    } else {
                        c.surface_raised
                    })
                    .border_1()
                    .border_color(if current {
                        c.pill_blue_border
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(move |st| if current { st } else { st.bg(c.surface_2) })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8. * s))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8. * s))
                            .child(
                                div()
                                    .text_size(px(13.5 * s))
                                    .font_weight(if current {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(if current { c.blue } else { c.ink })
                                    .child(title),
                            )
                            .when(configured, |r| {
                                r.child(self.pill(
                                    self.t("common.apiKeySaved"),
                                    PillTone::Ok,
                                    PillSize::Sm,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6. * s))
                            .when(needs_config, |r| {
                                r.child(
                                    crate::assets::icon("pencil")
                                        .size(px(13. * s))
                                        .text_color(c.ink_4),
                                )
                            })
                            .when(current, |r| {
                                r.child(
                                    crate::assets::icon("check")
                                        .size(px(14. * s))
                                        .text_color(c.blue),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if needs_config {
                            view.begin_settings_editor(Field::Search(provider), window, cx);
                        } else {
                            let backend = view.backend.clone();
                            view.pending_toast = Some(view.t("common.saved"));
                            view.perform(cx, async move {
                                crate::app_service::save_web_search(
                                    &backend,
                                    provider,
                                    String::new(),
                                    String::new(),
                                )
                                .await?;
                                Ok(())
                            });
                        }
                    })),
            );
        }
        panel.when(!cfg.endpoint.trim().is_empty(), |card| {
            card.child(
                div()
                    .pt(px(4. * s))
                    .px(px(12. * s))
                    .py(px(6. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(c.surface_raised)
                    .text_size(px(12. * s))
                    .font_family("monospace")
                    .text_color(c.ink_2)
                    .child(cfg.endpoint.clone()),
            )
        })
    }

    fn diagnostics(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let mut panel = self.settings_section().child(self.permission_controls(cx));
        if let Some(status) = &self.data.hotkey_status {
            let adapter = match status.adapter {
                openless_core::shared_types::HotkeyAdapterKind::MacEventTap => "macOS Event Tap",
                openless_core::shared_types::HotkeyAdapterKind::WindowsLowLevel => "Windows Hook",
                openless_core::shared_types::HotkeyAdapterKind::Fcitx5 => "fcitx5",
                openless_core::shared_types::HotkeyAdapterKind::Unavailable => "Unavailable",
            };
            let (state_text, tone) = match status.state {
                openless_core::shared_types::HotkeyStatusState::Installed => {
                    (self.t("settings.permissions.hotkeyInstalled"), PillTone::Ok)
                }
                openless_core::shared_types::HotkeyStatusState::Starting => {
                    (self.t("settings.permissions.hotkeyStarting"), PillTone::Blue)
                }
                openless_core::shared_types::HotkeyStatusState::Failed => {
                    (self.t("settings.permissions.hotkeyFailed"), PillTone::Warn)
                }
            };
            panel = panel.child(self.setting_row("settings.shortcuts.title").child(
                self.pill(format!("{adapter} · {state_text}"), tone, PillSize::Md),
            ));
            if let Some(message) = &status.message {
                panel = panel.child(self.label(message.clone()));
            }
        }
        for (key, ms) in &self.data.settings_latency {
            panel = panel.child(self.setting_row(key).child(self.label(format!("{ms} ms"))));
        }
        panel.child(div().pt(px(14. * s)).child(self.ol_button_icon(
            "rerun",
            "refresh",
            self.t("common.refresh"),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| view.reload(cx),
        )))
    }

    fn awareness(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let tuning = p.vocabulary_learning_settings;
        let context = self
            .settings_section()
            .child(self.switch(
                "settings.dataStorage.cursorContextLabel",
                p.cursor_context_enabled,
                cx,
                |p, v| p.cursor_context_enabled = v,
            ))
            .child(self.number_control(
                "settings.recording.polishSkipMaxCharsLabel",
                p.polish_skip_max_chars as i32,
                0..=50,
                1,
                cx,
                |p, v| p.polish_skip_max_chars = v as u32,
            ));
        let vocabulary = self
            .settings_section()
            .child(self.section_title(self.t("settings.vocabularyLearning.title")))
            .child(
                div()
                    .pb(px(8. * s))
                    .text_size(px(12.5 * s))
                    .text_color(self.colors.ink_3)
                    .child(self.t("settings.vocabularyLearning.description")),
            )
            .child(self.switch(
                "settings.vocabularyLearning.enabled",
                p.vocabulary_learning_enabled,
                cx,
                |p, v| p.vocabulary_learning_enabled = v,
            ))
            .when(p.vocabulary_learning_enabled, |card| {
                card.child(self.choices(
                    "settings.vocabularyLearning.suggestionPosition",
                    tuning.suggestion_position,
                    &[
                        (
                            VocabularySuggestionPosition::NearInput,
                            "settings.vocabularyLearning.positionNearInput",
                        ),
                        (
                            VocabularySuggestionPosition::BottomRight,
                            "settings.vocabularyLearning.positionBottomRight",
                        ),
                    ],
                    cx,
                    |p, v| p.vocabulary_learning_settings.suggestion_position = v,
                ))
                .child(self.number_control(
                    "settings.vocabularyLearning.observationSeconds",
                    tuning.observation_seconds as i32,
                    10..=60,
                    1,
                    cx,
                    |p, v| p.vocabulary_learning_settings.observation_seconds = v as u32,
                ))
                .child(self.number_control(
                    "settings.vocabularyLearning.suggestionSeconds",
                    tuning.suggestion_seconds as i32,
                    5..=60,
                    1,
                    cx,
                    |p, v| p.vocabulary_learning_settings.suggestion_seconds = v as u32,
                ))
                .child(self.number_control(
                    "settings.vocabularyLearning.maxPhraseChars",
                    tuning.max_phrase_chars as i32,
                    2..=32,
                    1,
                    cx,
                    |p, v| p.vocabulary_learning_settings.max_phrase_chars = v as u32,
                ))
                .child(div().pt(px(12. * s)).child(self.ol_button(
                    "reset-learning",
                    self.t("settings.vocabularyLearning.reset"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.update_setting(cx, |p| {
                            p.vocabulary_learning_settings = VocabularyLearningSettings::default()
                        });
                    },
                )))
            });
        let mut expression = self
            .settings_section()
            .child(self.section_title(self.t("settings.expressionLearning.title")))
            .child(
                div()
                    .pb(px(8. * s))
                    .text_size(px(12.5 * s))
                    .text_color(self.colors.ink_3)
                    .child(self.t("settings.expressionLearning.description")),
            )
            .child(self.switch(
                "settings.expressionLearning.enabled",
                p.expression_learning_enabled,
                cx,
                |p, v| p.expression_learning_enabled = v,
            ));
        if let Some(items) = &self.data.expression_directions {
            expression = expression.child(
                div().pt(px(8. * s)).child(self.label(
                    self.t("settings.expressionLearning.status")
                        .replace("{{count}}", &items.len().to_string()),
                )),
            );
            let mut chips = div().flex().flex_wrap().gap(px(6. * s)).py(px(6. * s));
            for key in items {
                chips = chips.child(self.pill(self.t(key), PillTone::Default, PillSize::Md));
            }
            expression = expression
                .child(chips)
                .child(self.edit_setting(Field::ForgetExpression, cx));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(context)
            .child(vocabulary)
            .child(expression)
    }

    fn dsp(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        use AudioDspStage::*;
        let s = self.scale();
        let d = p.audio_dsp;
        let mut panel = self
            .settings_section()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(12. * s))
                    .child(self.label(self.t("settings.recording.dsp.order")))
                    .child(self.ol_button(
                        "reset-dsp",
                        self.t("settings.recording.dsp.reset"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.update_setting(cx, |p| p.audio_dsp = AudioDspConfig::default());
                        },
                    )),
            );
        for (i, stage) in d.processing_order.into_iter().enumerate() {
            let name = match stage {
                AcousticEchoCancellation => "aec",
                NoiseReduction => "noise",
                Dereverb => "dereverb",
                Equalizer => "equalizer",
                Amplifier => "gain",
                Agc => "agc",
                Vad => "vad",
            };
            let mut title = self
                .row()
                .mt(px(14. * s))
                .pb(px(6. * s))
                .border_b(px(0.5))
                .border_color(self.colors.line)
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13. * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(self.colors.ink_2)
                        .child(self.t(&format!("settings.recording.dsp.{name}"))),
                );
            for (key, offset) in [("up", -1isize), ("down", 1)] {
                if let Some(j) = i
                    .checked_add_signed(offset)
                    .filter(|j| *j < d.processing_order.len())
                {
                    title = title.child(self.ol_button(
                        (key, i),
                        self.t(&format!("settings.recording.dsp.{key}")),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.update_setting(cx, move |p| {
                                p.audio_dsp.processing_order.swap(i, j)
                            });
                        },
                    ));
                }
            }
            panel = panel.child(title);
            panel = match stage {
                AcousticEchoCancellation => panel.child(self.choices(
                    "settings.recording.dsp.aec",
                    d.aec_mode,
                    &[
                        (AecMode::Off, "settings.recording.dsp.aecOff"),
                        (AecMode::Light, "settings.recording.dsp.aecLight"),
                        (AecMode::Model, "settings.recording.dsp.aecModel"),
                    ],
                    cx,
                    |p, v| p.audio_dsp.aec_mode = v,
                )),
                NoiseReduction => panel
                    .child(self.choices(
                        "settings.recording.dsp.noise",
                        d.noise_reduction,
                        &[
                            (
                                openless_core::audio_dsp::NoiseReduction::Off,
                                "settings.recording.dsp.off",
                            ),
                            (openless_core::audio_dsp::NoiseReduction::Rnnoise, "RNNoise"),
                            (openless_core::audio_dsp::NoiseReduction::Purevox, "PureVox"),
                            (
                                openless_core::audio_dsp::NoiseReduction::Spectral,
                                "settings.recording.dsp.spectral",
                            ),
                        ],
                        cx,
                        |p, v| p.audio_dsp.noise_reduction = v,
                    ))
                    .child(self.number_control(
                        "settings.recording.dsp.strength",
                        d.noise_strength.into(),
                        0..=100,
                        1,
                        cx,
                        |p, v| p.audio_dsp.noise_strength = v as u8,
                    )),
                Dereverb => panel.child(self.number_control(
                    "settings.recording.dsp.dereverb",
                    d.dereverb_level.into(),
                    0..=100,
                    1,
                    cx,
                    |p, v| p.audio_dsp.dereverb_level = v as u8,
                )),
                Amplifier => panel.child(self.number_control(
                    "settings.recording.dsp.gain",
                    d.gain_db.into(),
                    -50..=50,
                    1,
                    cx,
                    |p, v| p.audio_dsp.gain_db = v as i8,
                )),
                Agc => panel
                    .child(
                        self.switch("settings.recording.dsp.agc", d.agc_enabled, cx, |p, v| {
                            p.audio_dsp.agc_enabled = v
                        }),
                    )
                    .child(self.number_control(
                        "settings.recording.dsp.target",
                        d.agc_target.into(),
                        0..=100,
                        1,
                        cx,
                        |p, v| p.audio_dsp.agc_target = v as u8,
                    ))
                    .child(self.number_control(
                        "settings.recording.dsp.attack",
                        d.agc_attack.into(),
                        1..=100,
                        1,
                        cx,
                        |p, v| p.audio_dsp.agc_attack = v as u8,
                    ))
                    .child(self.number_control(
                        "settings.recording.dsp.decay",
                        d.agc_decay.into(),
                        1..=100,
                        1,
                        cx,
                        |p, v| p.audio_dsp.agc_decay = v as u8,
                    )),
                Vad => panel
                    .child(
                        self.switch("settings.recording.dsp.vad", d.vad_enabled, cx, |p, v| {
                            p.audio_dsp.vad_enabled = v
                        }),
                    )
                    .child(self.number_control(
                        "settings.recording.dsp.threshold",
                        d.vad_threshold_db.into(),
                        -100..=0,
                        1,
                        cx,
                        |p, v| p.audio_dsp.vad_threshold_db = v as i8,
                    )),
                Equalizer => {
                    let mut eq = panel
                        .child(self.switch(
                            "settings.recording.dsp.equalizer",
                            d.equalizer_enabled,
                            cx,
                            |p, v| p.audio_dsp.equalizer_enabled = v,
                        ))
                        .child(self.number_control(
                            "settings.recording.dsp.preamp",
                            d.equalizer_preamp_db.into(),
                            -20..=20,
                            1,
                            cx,
                            |p, v| p.audio_dsp.equalizer_preamp_db = v as i8,
                        ));
                    if d.equalizer_enabled {
                        for (band, label) in [
                            "31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz",
                            "4 kHz", "8 kHz", "16 kHz",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            eq = eq.child(self.number_control(
                                label,
                                d.equalizer_bands_db[band].into(),
                                -15..=15,
                                1,
                                cx,
                                move |p, v| p.audio_dsp.equalizer_bands_db[band] = v as i8,
                            ));
                        }
                    }
                    eq
                }
            };
        }
        panel
    }
}
