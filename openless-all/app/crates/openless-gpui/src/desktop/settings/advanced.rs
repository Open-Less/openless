use super::editor::Field;
use super::*;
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
        match self.detail {
            Some("localModels") => self
                .card()
                .child(self.label(self.t("experimentalAsr.description")))
                .child(self.label(self.t("experimentalAsr.memoryHint")))
                .child(self.link("local-asr", "modal.serviceViews.models", Page::Models, cx))
                .child(self.link("asr", "overview.actions.services", Page::Services, cx)),
            Some("intentRouting") => self.routing_settings(cx),
            Some("dictationReferences") => self.card().child(self.switch(
                "settings.dictationReferences.enabledLabel",
                p.dictation_references_enabled,
                cx,
                |p, v| p.dictation_references_enabled = v,
            )),
            Some("cursorContext") => self.awareness(p, cx),
            Some("voiceEnhancement") if self.settings_ui.dsp => self.dsp(p, cx),
            Some("voiceEnhancement") => self
                .card()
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
                ))
                .child(
                    self.button(
                        "dsp",
                        self.t("settings.recording.dsp.title"),
                        cx,
                        |view, _, cx| {
                            view.settings_ui.dsp = true;
                            cx.notify();
                        },
                    )
                    .justify_between()
                    .child(crate::assets::icon("chevRight")),
                )
                .child(self.label(self.t("settings.recording.dsp.description"))),
            Some("liveInput") => self.card().child(self.switch(
                "settings.advanced.windowsCompositionInputLabel",
                p.windows_composition_input,
                cx,
                |p, v| p.windows_composition_input = v,
            )),
            Some("polishStrategy") => self
                .card()
                .child(self.switch(
                    "settings.recording.polishStrategyEnabledLabel",
                    p.polish_strategy_enabled,
                    cx,
                    |p, v| p.polish_strategy_enabled = v,
                ))
                .child(self.edit_setting(Field::Script, cx))
                .child(
                    self.label(p.polish_strategy_script.clone())
                        .font_family("monospace")
                        .line_clamp(10),
                )
                .child(self.button(
                    "copy-strategy",
                    self.t("settings.recording.polishStrategySkillCopy"),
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
            Some("webSearch") => self.search_settings(cx),
            Some("startupDiagnostics") => self.diagnostics(cx),
            Some("customSyncServer") => self
                .card()
                .child(self.label(self.t("cloudSyncE2ee.customServerHint")))
                .child(self.edit_setting(Field::Server, cx))
                .when_some(p.sync_custom_server_origin.clone(), |card, url| {
                    card.child(self.label(url))
                }),
            Some("debug") => self
                .card()
                .gap_1()
                .child(self.switch(
                    "settings.recording.recordAudioForDebugLabel",
                    p.record_audio_for_debug,
                    cx,
                    |p, v| p.record_audio_for_debug = v,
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
                .child(self.button(
                    "recordings",
                    self.t("settings.recording.historyGroupTitle"),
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
            _ => self.section_list(cx),
        }
    }

    fn routing_settings(&self, cx: &Context<Self>) -> Div {
        let Some(chosen) = &self.data.intent else {
            return self.card().child(self.label(self.t(if self.loading {
                "common.loading"
            } else {
                "askEntrySettings.loadFailed"
            })));
        };
        let mut panel = self.card();
        for mode in ["semanticHybrid", "separateModel", "mainModelTool"] {
            panel = panel
                .child(
                    self.button(
                        mode,
                        self.t(&format!("askEntrySettings.{mode}")),
                        cx,
                        move |view, _, cx| {
                            let root = view.backend.data_dir().to_owned();
                            view.perform(cx, async move {
                                use std::io::Write;
                                let mut value = crate::service::load_entry_settings(&root)?;
                                value["intentMode"] = serde_json::json!(mode);
                                let path = root.join("ask-entry-settings.json");
                                let temp = root.join(format!(".ask-{}.tmp", uuid::Uuid::new_v4()));
                                let mut file = std::fs::OpenOptions::new()
                                    .create_new(true)
                                    .write(true)
                                    .open(&temp)?;
                                let result = file
                                    .write_all(&serde_json::to_vec(&value)?)
                                    .and_then(|_| file.sync_all());
                                drop(file);
                                if let Err(error) =
                                    result.and_then(|_| std::fs::rename(&temp, &path))
                                {
                                    let _ = std::fs::remove_file(temp);
                                    return Err(error.into());
                                }
                                Ok(())
                            });
                        },
                    )
                    .justify_between()
                    .when(chosen == mode, |b| {
                        b.bg(self.colors.active).child(crate::assets::icon("check"))
                    }),
                )
                .child(self.label(self.t(&format!("askEntrySettings.{mode}Hint"))));
        }
        panel
    }

    fn search_settings(&self, cx: &Context<Self>) -> Div {
        use SearchProvider::*;
        let Some((selected, endpoint, configured)) = &self.data.search_provider else {
            return self
                .card()
                .child(self.label(self.t(if self.loading {
                    "common.loading"
                } else {
                    "emptyStates.failed.settingsTitle"
                })))
                .child(
                    self.button("retry", self.t("common.retry"), cx, |view, _, cx| {
                        view.reload(cx)
                    }),
                );
        };
        let mut panel = self.card();
        for provider in [Free, Hybrid, Tavily, Brave, Searxng, Off] {
            let current = selected == &provider || (*selected == Auto && provider == Free);
            let title = provider_name(&provider);
            panel = panel.child(
                self.button(title, title, cx, move |view, window, cx| {
                    view.begin_settings_editor(Field::Search(provider.clone()), window, cx);
                })
                .justify_between()
                .when(current, |b| {
                    b.bg(self.colors.active).child(crate::assets::icon("check"))
                }),
            );
        }
        panel
            .when(*configured, |card| {
                card.child(self.label(self.t("common.apiKeySaved")))
            })
            .when(!endpoint.is_empty(), |card| {
                card.child(self.label(endpoint.clone()))
            })
    }

    fn diagnostics(&self, cx: &Context<Self>) -> Div {
        let mut panel = self.card().child(self.permission_controls(cx));
        if let Some(status) = &self.data.hotkey_status {
            panel = panel.child(
                self.setting_row("settings.shortcuts.title")
                    .child(self.label(format!("{:?} · {:?}", status.adapter, status.state))),
            );
            if let Some(message) = &status.message {
                panel = panel.child(self.label(message.clone()));
            }
        }
        for (key, ms) in &self.data.settings_latency {
            panel = panel.child(self.setting_row(key).child(self.label(format!("{ms} ms"))));
        }
        panel.child(
            self.button("rerun", self.t("common.refresh"), cx, |view, _, cx| {
                view.reload(cx)
            }),
        )
    }

    fn awareness(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let tuning = p.vocabulary_learning_settings;
        let context = self
            .card()
            .gap_1()
            .child(self.switch(
                "settings.dataStorage.cursorContextLabel",
                p.cursor_context_enabled,
                cx,
                |p, v| p.cursor_context_enabled = v,
            ))
            .child(self.number_control(
                "settings.recording.polishSkipMaxCharsLabel",
                p.polish_skip_max_chars as i32,
                0..=500,
                1,
                cx,
                |p, v| p.polish_skip_max_chars = v as u32,
            ));
        let vocabulary = self
            .card()
            .gap_1()
            .child(self.t("settings.vocabularyLearning.title"))
            .child(self.label(self.t("settings.vocabularyLearning.description")))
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
                .child(self.button(
                    "reset-learning",
                    self.t("settings.vocabularyLearning.reset"),
                    cx,
                    |view, _, cx| {
                        view.update_setting(cx, |p| {
                            p.vocabulary_learning_settings = VocabularyLearningSettings::default()
                        });
                    },
                ))
            });
        let mut expression = self
            .card()
            .gap_1()
            .child(self.t("settings.expressionLearning.title"))
            .child(self.label(self.t("settings.expressionLearning.description")))
            .child(self.switch(
                "settings.expressionLearning.enabled",
                p.expression_learning_enabled,
                cx,
                |p, v| p.expression_learning_enabled = v,
            ));
        if let Some(items) = &self.data.expression_directions {
            expression = expression.child(
                self.label(
                    self.t("settings.expressionLearning.status")
                        .replace("{{count}}", &items.len().to_string()),
                ),
            );
            for key in items {
                expression = expression.child(self.label(self.t(key)));
            }
            expression = expression.child(self.edit_setting(Field::ForgetExpression, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(context)
            .child(vocabulary)
            .child(expression)
    }

    fn dsp(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        use AudioDspStage::*;
        let d = p.audio_dsp;
        let mut panel = self
            .card()
            .gap_1()
            .child(self.button(
                "reset-dsp",
                self.t("settings.recording.dsp.reset"),
                cx,
                |view, _, cx| {
                    view.update_setting(cx, |p| p.audio_dsp = AudioDspConfig::default());
                },
            ))
            .child(self.label(self.t("settings.recording.dsp.order")));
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
            let mut title = self.row().mt_2().child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t(&format!("settings.recording.dsp.{name}"))),
            );
            for (key, offset) in [("up", -1isize), ("down", 1)] {
                if let Some(j) = i
                    .checked_add_signed(offset)
                    .filter(|j| *j < d.processing_order.len())
                {
                    title = title.child(self.button(
                        (key, i),
                        self.t(&format!("settings.recording.dsp.{key}")),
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
