use super::diagnostics::Bounded;
use super::*;
use openless_facade::{
    assist::{AssistCommand, VoiceTask},
    dictation::*,
    lifecycle::{AUTO_ENTER_MAX_MS, DisplayTarget},
};

impl Desktop {
    pub(super) fn display_target(&self, u: &Ui, p: &Preferences) -> Control {
        u.picker(
            "settings.recording.capsuleDisplayModeLabel",
            vec![
                (
                    DisplayTarget::CursorScreen,
                    u.t("settings.recording.capsuleDisplayCursorScreen"),
                ),
                (
                    DisplayTarget::ForegroundWindowScreen,
                    u.t("settings.recording.capsuleDisplayForegroundWindowScreen"),
                ),
                (
                    DisplayTarget::MainScreen,
                    u.t("settings.recording.capsuleDisplayPrimaryScreen"),
                ),
                (
                    DisplayTarget::AllScreens,
                    u.t("settings.recording.capsuleDisplayAllScreens"),
                ),
            ],
            &p.desktop.display_target,
            |d, v| d.edit_preferences(move |p| p.desktop.display_target = v),
        )
    }
    pub(super) fn capture_options(&self, u: &Ui, p: &Preferences) -> Control {
        let c = &p.capture;
        self.settings_rows(
            u,
            vec![
                u.toggle(
                    "settings.recording.enterToFinishLabel",
                    c.enter_to_finish,
                    |d, v| d.edit_preferences(move |p| p.capture.enter_to_finish = v),
                ),
                u.toggle(
                    "settings.recording.stableTranscriptionLabel",
                    c.stable_transcription,
                    |d, v| d.edit_preferences(move |p| p.capture.stable_transcription = v),
                )
                .tooltip(u.t("settings.recording.stableTranscriptionDesc")),
                u.toggle(
                    "settings.recording.lowLatencyDictationLabel",
                    c.low_latency,
                    |d, v| d.edit_preferences(move |p| p.capture.low_latency = v),
                )
                .tooltip(u.t("settings.recording.lowLatencyDictationDesc")),
                u.toggle(
                    "settings.recording.muteDuringRecordingLabel",
                    c.mute_during_recording,
                    |d, v| d.edit_preferences(move |p| p.capture.mute_during_recording = v),
                ),
                u.toggle("settings.recording.audioCueLabel", c.audio_cue, |d, v| {
                    d.edit_preferences(move |p| p.capture.audio_cue = v)
                }),
            ],
        )
    }
    pub(super) fn insertion(&self, u: &Ui, p: &Preferences) -> Control {
        let s = &p.capture.insertion;
        let mut fields = vec![
            u.toggle(
                "settings.recording.insertAtCurrentCursorLabel",
                s.at_cursor,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.at_cursor = v),
            ),
            u.toggle(
                "settings.recording.restoreClipboardLabel",
                s.restore_clipboard,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.restore_clipboard = v),
            ),
            u.toggle(
                "settings.dataStorage.cursorContextLabel",
                s.cursor_context,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.cursor_context = v),
            ),
        ];
        if u.env.platform == Platform::Windows {
            fields.push(u.picker(
                "settings.recording.windowsInsertionModeLabel",
                vec![
                    (
                        InsertionMode::Automatic,
                        u.t("settings.recording.macosNewlineModeAuto"),
                    ),
                    (
                        InsertionMode::Tsf,
                        u.t("settings.recording.windowsInsertionModeTsf"),
                    ),
                    (
                        InsertionMode::SendInput,
                        u.t("settings.recording.windowsInsertionModeSendInput"),
                    ),
                    (
                        InsertionMode::Paste,
                        u.t("settings.recording.windowsInsertionModePaste"),
                    ),
                ],
                &s.mode,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.mode = v),
            ));
        }
        if u.env.platform != Platform::MacOS {
            fields.push(u.picker(
                "settings.recording.pasteShortcutLabel",
                vec![
                    (PasteShortcut::System, u.t("settings.language.followSystem")),
                    (
                        PasteShortcut::ControlV,
                        u.t("settings.recording.pasteShortcutCtrlV"),
                    ),
                    (
                        PasteShortcut::ControlShiftV,
                        u.t("settings.recording.pasteShortcutCtrlShiftV"),
                    ),
                    (
                        PasteShortcut::ShiftInsert,
                        u.t("settings.recording.pasteShortcutShiftInsert"),
                    ),
                ],
                &s.paste_shortcut,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.paste_shortcut = v),
            ));
        }
        let mut endings = vec![
            (
                NewlineMode::Auto,
                u.t("settings.recording.macosNewlineModeAuto"),
            ),
            (
                NewlineMode::Enter,
                u.t("settings.recording.macosNewlineModeReturn"),
            ),
            (
                NewlineMode::ShiftEnter,
                u.t("settings.recording.macosNewlineModeShiftReturn"),
            ),
            (
                NewlineMode::LineFeed,
                u.t("settings.recording.macosNewlineModeLineFeed"),
            ),
        ];
        if u.env.platform == Platform::Windows {
            endings.push((
                NewlineMode::CrLf,
                u.t("settings.recording.windowsSendInputNewlineModeCrLf"),
            ))
        }
        fields.extend([
            u.picker(
                "settings.recording.macosNewlineModeLabel",
                endings,
                &s.newline,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.newline = v),
            ),
            u.toggle(
                "settings.recording.autoEnterAfterInsertLabel",
                s.auto_enter,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.auto_enter = v),
            )
            .tooltip(u.t("settings.recording.autoEnterAfterInsertDesc")),
            self.preference_input(
                u,
                "settings.recording.autoEnterAfterInsertDelayLabel",
                s.auto_enter_delay_ms.to_string(),
                |p, v: Bounded<0, AUTO_ENTER_MAX_MS>| p.capture.insertion.auto_enter_delay_ms = v.0,
            ),
            u.picker(
                "settings.selectionPolish.delivery",
                vec![
                    (true, u.t("settings.selectionPolish.previewConfirm")),
                    (false, u.t("settings.selectionPolish.directReplace")),
                ],
                &s.preview_selection,
                |d, v| d.edit_preferences(move |p| p.capture.insertion.preview_selection = v),
            ),
            u.button("history.selectionVoiceEdit", Button::Secondary, |d| {
                d.command(Command::Assist(AssistCommand::StartVoice(
                    VoiceTask::Selection,
                )))
            }),
        ]);
        self.settings_rows(u, fields)
    }
}
fn stage_key(stage: DspStage) -> &'static str {
    match stage {
        DspStage::Echo => "settings.recording.dsp.aec",
        DspStage::Noise => "settings.recording.dsp.noise",
        DspStage::Dereverb => "settings.recording.dsp.dereverb",
        DspStage::Equalizer => "settings.recording.dsp.equalizer",
        DspStage::Gain => "settings.recording.dsp.gain",
        DspStage::Agc => "settings.recording.dsp.agc",
        DspStage::Vad => "settings.recording.dsp.vad",
    }
}
fn slider(
    u: &Ui,
    key: &'static str,
    min: i32,
    max: i32,
    value: i32,
    set: fn(&mut DspSettings, i32),
) -> Control {
    u.live(
        ("slider", key),
        u.t(key),
        Kind::Slider { min, max, value },
        move |d, event| {
            if let Intent::Slide(_, value) = event {
                d.edit_preferences(move |p| set(&mut p.capture.dsp, value))
            }
        },
    )
}
impl Desktop {
    pub(super) fn dsp(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        let c = &p.capture;
        let v = &c.dsp;
        let model = |algorithm, label: &str| {
            let name = u.t(label);
            if u.env.resources.noise_filter_available(algorithm) {
                (Some(algorithm), name)
            } else {
                (
                    None,
                    format!("{name} ({})", u.t("settings.recording.dsp.unavailable")),
                )
            }
        };
        let echo = u.card(vec![
            u.toggle(
                "settings.recording.echoCancellationLabel",
                c.echo_cancellation,
                |d, v| d.edit_preferences(move |p| p.capture.echo_cancellation = v),
            ),
            u.picker(
                "settings.recording.dsp.aec",
                vec![
                    (AecMode::Off, u.t("settings.recording.dsp.aecOff")),
                    (AecMode::Light, u.t("settings.recording.dsp.aecLight")),
                    (AecMode::Model, u.t("settings.recording.dsp.aecModel")),
                ],
                &v.aec_mode,
                |d, v| {
                    d.edit_preferences(move |p| {
                        p.capture.echo_cancellation = v != AecMode::Off;
                        p.capture.dsp.aec_mode = v
                    })
                },
            ),
            u.hint("settings.recording.dsp.aecHint"),
            u.toggle(
                "settings.recording.audioEnhancementLabel",
                c.noise_reduction,
                |d, v| d.edit_preferences(move |p| p.capture.noise_reduction = v),
            ),
            {
                let choices = [
                    (NoiseAlgorithm::Off, "settings.recording.dsp.off"),
                    (NoiseAlgorithm::Spectral, "settings.recording.dsp.spectral"),
                    (NoiseAlgorithm::Rnnoise, "dsp.rnnoise"),
                    (NoiseAlgorithm::Purevox, "dsp.purevox"),
                ];
                let selected = choices
                    .iter()
                    .position(|(algorithm, _)| *algorithm == v.noise_reduction);
                u.choice(
                    "settings.recording.dsp.noise",
                    "settings.recording.dsp.noise",
                    choices
                        .into_iter()
                        .map(|(a, label)| model(a, label))
                        .collect(),
                    selected,
                    |d, choice| {
                        if let Some(algorithm) = choice {
                            d.edit_preferences(move |p| {
                                p.capture.noise_reduction = algorithm != NoiseAlgorithm::Off;
                                p.capture.dsp.noise_reduction = algorithm
                            })
                        }
                    },
                )
            },
            slider(
                u,
                "settings.recording.dsp.strength",
                0,
                100,
                v.noise_strength.into(),
                |d, v| d.noise_strength = v as u8,
            ),
            slider(
                u,
                "settings.recording.dsp.gain",
                -50,
                50,
                v.gain_db.into(),
                |d, v| d.gain_db = v as i16,
            ),
            slider(
                u,
                "settings.recording.dsp.dereverb",
                0,
                100,
                v.dereverb_level.into(),
                |d, v| d.dereverb_level = v as u8,
            ),
        ]);
        let mut auto = vec![
            u.toggle("settings.recording.dsp.agc", v.agc_enabled, |d, v| {
                d.edit_preferences(move |p| p.capture.dsp.agc_enabled = v)
            }),
        ];
        if v.agc_enabled {
            auto.extend([
                slider(
                    u,
                    "settings.recording.dsp.target",
                    0,
                    100,
                    v.agc_target.into(),
                    |d, v| d.agc_target = v as u8,
                ),
                slider(
                    u,
                    "settings.recording.dsp.attack",
                    1,
                    100,
                    v.agc_attack.into(),
                    |d, v| d.agc_attack = v as u8,
                ),
                slider(
                    u,
                    "settings.recording.dsp.decay",
                    1,
                    100,
                    v.agc_decay.into(),
                    |d, v| d.agc_decay = v as u8,
                ),
            ])
        }
        auto.push(
            u.toggle("settings.recording.dsp.vad", v.vad_enabled, |d, v| {
                d.edit_preferences(move |p| p.capture.dsp.vad_enabled = v)
            }),
        );
        if v.vad_enabled {
            auto.push(slider(
                u,
                "settings.recording.dsp.threshold",
                -100,
                0,
                v.vad_threshold_db.into(),
                |d, v| d.vad_threshold_db = v as i16,
            ))
        }
        let mut eq = vec![u.toggle(
            "settings.recording.dsp.equalizer",
            v.equalizer_enabled,
            |d, v| d.edit_preferences(move |p| p.capture.dsp.equalizer_enabled = v),
        )];
        if v.equalizer_enabled {
            let presets = EQUALIZER_PRESETS
                .iter()
                .map(|(name, bands)| {
                    (
                        *bands,
                        u.t(&format!("settings.recording.dsp.preset_{name}")),
                    )
                })
                .collect();
            eq.push(u.picker(
                "settings.recording.dsp.presets",
                presets,
                &v.bands_db,
                |d, bands| d.edit_preferences(move |p| p.capture.dsp.bands_db = bands),
            ));
            eq.push(slider(
                u,
                "settings.recording.dsp.preamp",
                -20,
                20,
                v.equalizer_preamp_db.into(),
                |d, v| d.equalizer_preamp_db = v as i8,
            ));
            for (index, &band) in v.bands_db.iter().enumerate() {
                eq.push(u.live(
                    ("band", index),
                    u.count("dsp.band", index + 1),
                    Kind::Slider {
                        min: -15,
                        max: 15,
                        value: band.into(),
                    },
                    move |d, event| {
                        if let Intent::Slide(_, gain) = event {
                            d.edit_preferences(move |p| p.capture.dsp.bands_db[index] = gain as i8)
                        }
                    },
                ));
            }
        }
        let mut order = vec![u.heading("settings.recording.dsp.order")];
        for (index, stage) in v.order.iter().copied().enumerate() {
            let key = stage_key(stage);
            let label = u
                .live(
                    ("stage", key),
                    u.t(key),
                    Kind::ActionGroup(Axis::Row, vec![u.label(key).grow()]),
                    move |d, event| {
                        if let Intent::Move(_, to) = event {
                            d.edit_preferences(move |p| {
                                let order = &mut p.capture.dsp.order;
                                if let Some(target) = order
                                    .iter()
                                    .position(|s| identity(("stage", stage_key(*s))) == to)
                                    && index < order.len()
                                {
                                    let value = order.remove(index);
                                    order.insert(target, value)
                                }
                            })
                        }
                    },
                )
                .grow()
                .style(|l| l.reorder = Some(identity("dsp-order")));
            order.push(u.row(vec![
                    label,
                    u.icon(
                        ("earlier", key),
                        "settings.recording.dsp.up",
                        "up",
                        move |d| {
                            d.edit_preferences(move |p| p.capture.dsp.order.swap(index, index - 1))
                        },
                    )
                    .active_if(index > 0),
                    u.icon(
                        ("later", key),
                        "settings.recording.dsp.down",
                        "down",
                        move |d| {
                            d.edit_preferences(move |p| p.capture.dsp.order.swap(index, index + 1))
                        },
                    )
                    .active_if(index + 1 < v.order.len()),
                ]));
        }
        order.push(
            u.button("settings.recording.dsp.reset", Button::Secondary, |d| {
                d.edit_preferences(move |p| p.capture.dsp = Default::default())
            }),
        );
        vec![echo, u.card(auto), u.card(eq), u.card(order)]
    }
}
