use super::*;
use openless_facade::{dictation::DictationCommand, lifecycle::HotkeyAction};

#[derive(Default)]
pub(super) struct Capture {
    meter: Vec<u16>,
    monitor: Option<OperationId>,
    requested: Option<u64>,
    search: String,
    pub preview: bool,
}
impl Desktop {
    pub(crate) fn monitor_level(&mut self, id: OperationId, per_mille: u16) {
        let state = &mut self.settings.capture;
        if state.monitor != Some(id) {
            return;
        }
        if state.meter.len() == 32 {
            state.meter.remove(0);
        }
        state.meter.push(per_mille);
    }
    pub(crate) fn stop_monitor(&mut self) {
        self.settings.capture.requested = None;
        self.settings.capture.preview = false;
        self.settings.capture.meter.clear();
        if let Some(id) = self.settings.capture.monitor.take() {
            self.command(Command::Cancel(id))
        }
    }
    fn monitor(&mut self) {
        if self.settings.capture.requested.is_some() {
            self.stop_monitor();
            return;
        }
        let request = self.new_id();
        self.settings.capture.requested = Some(request);
        self.start_tracked(
            Command::Dictation(DictationCommand::MonitorMicrophone),
            move |d| {
                if d.settings.capture.requested == Some(request) {
                    d.stop_monitor()
                }
            },
            move |d, id| {
                if d.settings.capture.requested == Some(request)
                    && d.settings.capture.monitor.is_none()
                {
                    d.settings.capture.monitor = Some(id)
                } else {
                    d.command(Command::Cancel(id))
                }
            },
            |d, id, result| {
                if d.settings.capture.monitor == Some(id) {
                    d.settings.capture.monitor = None;
                    d.settings.capture.requested = None;
                    d.settings.capture.meter.clear();
                    if let Err(error) = result {
                        d.operation_error(error)
                    }
                }
            },
        );
    }
    pub(crate) fn choose_microphone(&mut self, id: Option<String>) {
        self.stop_monitor();
        self.edit_preferences(move |p| p.capture.microphone = id)
    }
    pub(super) fn recording(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        let mut devices = vec![(None, u.t("settings.recording.microphoneDefault"))];
        devices.extend(
            self.microphones
                .iter()
                .map(|v| (Some(v.id.clone()), v.name.clone())),
        );
        let monitor = &self.settings.capture;
        let selector = u
            .picker(
                "settings.recording.microphoneLabel",
                devices,
                &p.capture.microphone,
                Self::choose_microphone,
            )
            .width(220.)
            .style(|l| l.hide_label = true);
        let mut input = vec![
            selector.tooltip(u.t("settings.recording.microphoneDesc")),
            u.row(vec![
                u.button(
                    if monitor.requested.is_some() {
                        "desktop.pause"
                    } else {
                        "settings.recording.monitor"
                    },
                    Button::Secondary,
                    Self::monitor,
                ),
                u.passive(
                    u.t("settings.recording.microphoneLabel"),
                    Kind::Meter(monitor.meter.clone()),
                )
                .height(28.)
                .grow(),
            ]),
        ];
        if self.microphones.is_empty() {
            input.push(u.hint("emptyStates.noAccess.micMissingTitle"))
        }
        let mut silence = vec![(None, u.t("settings.channels.disabled"))];
        for seconds in [3, 5, 10, 15, 30, 60] {
            silence.push((
                Some(seconds * 1000),
                u.count("settings.recording.silenceAutoStopSecondsValue", seconds),
            ))
        }
        vec![
            self.settings_rows(u, input),
            self.capture_options(u, p),
            self.settings_rows(
                u,
                vec![
                    u.heading("settings.recording.captureGroupTitle"),
                    self.shortcut_button(u, HotkeyAction::Dictation),
                    u.picker(
                        "settings.recording.silenceAutoStopLabel",
                        silence,
                        &p.capture.silence_ms,
                        |d, v| d.edit_preferences(move |p| p.capture.silence_ms = v),
                    )
                    .tooltip(u.t("settings.recording.silenceAutoStopDesc")),
                    u.button("settings.recording.audioCuePreview", Button::Ghost, |d| {
                        d.effects.push(Effect::AudioCue)
                    }),
                ],
            ),
            self.standby_card(u, p),
        ]
    }
    pub(crate) fn preview_capsule(&self) -> bool {
        self.settings.capture.preview
    }
    pub(crate) fn toggle_capsule_preview(&mut self) {
        self.settings.capture.preview = !self.settings.capture.preview;
    }
    pub(super) fn capsule_settings(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        let v = &p.desktop;
        let mut rows = vec![
            u.toggle(
                "settings.recording.capsuleLabel",
                v.show_capsule,
                |d, on| d.edit_preferences(move |p| p.desktop.show_capsule = on),
            )
            .tooltip(u.t("settings.recording.capsuleDesc")),
            u.picker(
                "settings.recording.capsuleScale",
                [75, 90, 100, 110, 125, 150]
                    .into_iter()
                    .map(|v| (v, u.count("desktop.percent", v)))
                    .collect(),
                &v.capsule_scale_percent,
                |d, v| d.edit_preferences(move |p| p.desktop.capsule_scale_percent = v),
            ),
        ];
        if u.env.platform != Platform::Linux {
            rows.push(
                self.display_target(u, p)
                    .tooltip(u.t("settings.recording.capsuleDisplayModeDesc")),
            )
        }
        rows.push(self.setting_row(
            u,
            u.t("desktop.capsulePreviewTitle"),
            None,
            self.capsule_sample(u),
        ));
        rows.push(
            u.toggle(
                "settings.recording.capsuleTranscriptLabel",
                v.capsule_transcript_enabled,
                |d, on| d.edit_preferences(move |p| p.desktop.capsule_transcript_enabled = on),
            )
            .tooltip(u.t("settings.recording.capsuleTranscriptDesc")),
        );
        if v.capsule_transcript_enabled {
            let mut sizes = vec![12, 14, 16, 18, 20];
            if !sizes.contains(&v.capsule_transcript_font_size) {
                sizes.push(v.capsule_transcript_font_size);
                sizes.sort_unstable()
            }
            rows.push(u.picker(
                "settings.recording.capsuleTranscriptFontSize",
                sizes.into_iter().map(|n| (n, format!("{n}px"))).collect(),
                &v.capsule_transcript_font_size,
                |d, v| d.edit_preferences(move |p| p.desktop.capsule_transcript_font_size = v),
            ));
        }
        vec![self.settings_rows(u, rows)]
    }
    pub(super) fn shift_picker(&self, u: &Ui, p: &Preferences) -> Control {
        let mut taps = vec![(None, u.t("settings.channels.disabled"))];
        taps.extend((1..=3).map(|v| (Some(v), u.count("shiftTranslation.times", v))));
        self.settings_rows(
            u,
            vec![
                u.picker(
                    "shiftTranslation.count",
                    taps,
                    &p.capture.quick_translate_taps,
                    |d, v| d.edit_preferences(move |p| p.capture.quick_translate_taps = v),
                ),
                u.hint("shiftTranslation.scope"),
            ],
        )
    }
    pub(crate) fn translation(&self, u: &Ui) -> Control {
        let Some(p) = self.preferences().map(|s| &s.settings) else {
            return u.loading();
        };
        let search = &self.settings.capture.search;
        let mut choices = u.language_choices("translation.target.disabled");
        if let Some(current) = &p.translation_language
            && !u.env.languages.iter().any(|(tag, _)| tag == current)
        {
            choices.push((Some(current.clone()), current.0.clone()));
        }
        let filter = search.to_lowercase();
        choices.retain(|(tag, name)| {
            tag.is_none() || tag == &p.translation_language || name.to_lowercase().contains(&filter)
        });
        let mut tools = vec![
            u.field("translation.searchLanguages", search, |d, v| {
                d.settings.capture.search = v
            })
            .grow()
            .style(|l| l.max_width = Some(440.)),
            u.text(
                u.count(
                    "translation.selectedLanguages",
                    p.capture.working_languages.len(),
                ),
                12.,
                Weight::Regular,
                u.p.muted,
            ),
        ];
        if !search.is_empty() {
            tools.push(u.button("emptyStates.clearSearch", Button::Ghost, |d| {
                d.settings.capture.search.clear()
            }))
        }
        let status = if p.translation_language.is_some() {
            "translation.statusEnabled"
        } else {
            "translation.statusDisabled"
        };
        let active_style = self
            .library
            .as_ref()
            .and_then(|library| {
                library
                    .styles
                    .iter()
                    .find(|s| Some(s.id) == library.active_style)
            })
            .map(|s| s.document.name.clone())
            .unwrap_or_else(|| u.t("translation.style.unavailable"));
        let mut target = vec![
            u.row(vec![
                u.heading("translation.target.title").grow(),
                u.passive(u.t(status), Kind::Tag(Tone::Accent)),
            ]),
            u.picker(
                "translation.target.title",
                choices,
                &p.translation_language,
                |d, v| d.edit_preferences(move |p| p.translation_language = v),
            )
            .style(|l| l.hide_label = true),
            u.divider(),
            u.heading("translation.style.title"),
            u.hint("translation.style.desc"),
            u.row(vec![
                u.glyph("style", 16., u.p.blue),
                u.text(active_style, 13., Weight::Medium, u.p.blue).grow(),
            ])
            .pad(10., 12.)
            .round(12.)
            .fill(u.p.subtle),
        ];
        if let Some(language) = &p.translation_language
            && p.capture.working_languages.as_slice() == std::slice::from_ref(language)
        {
            target.push(u.hint("translation.target.sameAsWorking"))
        }
        let stacked = p.desktop.stacked_row_layout || u.env.width <= 880.;
        let width = u.env.width - 274.;
        let pane = if stacked {
            width
        } else {
            (width + 16.) * 7. / 12. - 16.
        };
        let min_tile = if matches!(
            p.language.0.as_str(),
            "zh" | "zh-CN" | "zh-TW" | "ja" | "ko"
        ) {
            128.
        } else {
            176.
        };
        let count = if p.desktop.stacked_row_layout {
            1.
        } else {
            ((pane - 22.) / (min_tile + 12.)).floor().max(1.)
        };
        let tile_width = (pane - 22.) / count - 12.;
        let mut languages = vec![];
        let missing = p
            .capture
            .working_languages
            .iter()
            .filter(|language| !u.env.languages.iter().any(|(tag, _)| tag == *language))
            .map(|language| (language, &language.0));
        for (tag, name) in u
            .env
            .languages
            .iter()
            .map(|(tag, name)| (tag, name))
            .chain(missing)
        {
            if !name.to_lowercase().contains(&filter) {
                continue;
            }
            let tag = tag.clone();
            let active = p.capture.working_languages.contains(&tag);
            languages.push(
                u.tap(
                    ("working", tag.0.clone()),
                    name,
                    Kind::ActionGroup(
                        Axis::Row,
                        vec![
                            u.col(vec![
                                u.text(name, 13.5, Weight::Medium, u.p.ink).lines(1),
                                u.text(tag.0.to_uppercase(), 11., Weight::Regular, u.p.muted),
                            ])
                            .gap(2.)
                            .grow(),
                            if active {
                                u.glyph("check", 16., u.p.blue)
                            } else {
                                u.col(vec![])
                                    .size(15., 15.)
                                    .round(8.)
                                    .style(|l| l.border = true)
                            },
                        ],
                    ),
                    move |d| {
                        let tag = tag.clone();
                        d.edit_preferences(move |p| {
                            let languages = &mut p.capture.working_languages;
                            if active {
                                languages.retain(|v| v != &tag)
                            } else {
                                languages.push(tag.clone())
                            }
                        })
                    },
                )
                .size(tile_width, 54.)
                .pad(0., 10.)
                .gap(8.)
                .align(Align::Center)
                .round(12.)
                .fill(if active { u.p.subtle } else { u.p.background })
                .style(|l| l.hover = Some(u.p.hover)),
            );
        }
        if languages.is_empty() {
            languages.push(u.no_results(
                "emptyStates.noResults.languagesTitle",
                "translation.working.desc",
                search,
            ))
        }
        let tiles = u.row(languages).gap(12.).wrap().align(Align::Start);
        let working = u.card(vec![
            u.heading("translation.working.title"),
            u.hint("translation.working.desc"),
            u.col(vec![tiles])
                .height(272.)
                .scroll("languages")
                .style(|l| l.grow = false),
            u.hint("translation.languageSupportHint"),
        ]);
        let pair = if stacked {
            u.col(vec![working, u.card(target)])
        } else {
            u.row(vec![working.width(pane), u.card(target).grow()])
                .align(Align::Stretch)
        }
        .gap(16.);
        let mut instructions = vec![u.heading("translation.howto.title")];
        if p.translation_language.is_none() {
            instructions.push(u.hint("desktop.translationTarget"))
        }
        let binding = p
            .capture
            .shortcuts
            .iter()
            .find(|(a, _)| *a == HotkeyAction::Dictation);
        let action = if let Some((_, shortcut)) = binding {
            let name = match shortcut.gesture {
                dictation::Gesture::Hold => "hotkey.usageHold",
                dictation::Gesture::Toggle => "hotkey.usageToggle",
                dictation::Gesture::DoubleTap => "hotkey.usageAuto",
            };
            u.fmt(
                name,
                &[("trigger", self.shortcut_label(u, HotkeyAction::Dictation))],
            )
        } else {
            u.t("desktop.configureShortcuts")
        };
        let steps = [
            u.t("translation.howto.step1"),
            action,
            u.t("translation.howto.step3"),
            u.t("translation.howto.step5"),
        ];
        for (i, text) in steps.into_iter().enumerate() {
            let point = u
                .text((i + 1).to_string(), 11., Weight::Medium, u.p.blue)
                .line(18.)
                .typography(|t| t.align = openless_desktop_ui_kit::TextAlign::Center)
                .size(18., 18.)
                .fill(u.p.subtle)
                .round(9.);
            let step = if i == 1 && binding.is_none() {
                u.button(
                    "desktop.configureShortcuts",
                    Button::Ghost,
                    Self::open_shortcuts,
                )
            } else {
                u.text(text, 13., Weight::Regular, u.p.text)
            };
            instructions.push(u.row(vec![point, step.grow()]).gap(8.));
        }
        u.col(vec![
            u.header("translation.title", "translation.desc", vec![]),
            u.row(tools).gap(14.).wrap(),
            pair,
            u.card(instructions),
        ])
        .gap(12.)
        .scroll("translation")
    }
}
