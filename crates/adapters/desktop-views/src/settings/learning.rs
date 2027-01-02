use super::*;
use openless_facade::{
    knowledge::{ExpressionDirection, ExpressionFeature, KnowledgeCommand},
    lifecycle::{
        MAX_STRATEGY_BYTES, SuggestionPosition, VocabularyLearningSettings as Options,
        strategy_prompt,
    },
};

#[derive(Default)]
pub(super) struct LearningPanel {
    directions: Option<Vec<ExpressionDirection>>,
    loading: Option<u64>,
    script: String,
    original: Option<String>,
    reset: Option<(Options, MonotonicTick)>,
}

fn caption(u: &Ui, direction: &ExpressionDirection) -> String {
    let feature = match direction.feature {
        ExpressionFeature::LineBreaks => "lineBreaks",
        ExpressionFeature::Exclamations => "exclamations",
        ExpressionFeature::TerminalPunctuation => "terminalPunctuation",
        ExpressionFeature::ListUsage => "listUsage",
        ExpressionFeature::CourteousTone => "courteousTone",
        ExpressionFeature::ConciseWording => "conciseWording",
    };
    let amount = if direction.more { "More" } else { "Less" };
    u.t(&format!("settings.expressionLearning.{feature}{amount}"))
}
impl Desktop {
    pub(crate) fn read_expression(&mut self) {
        if self.nav.page == Page::Settings && self.settings.section == Learning {
            let request = self.new_id();
            self.settings.learning.loading = Some(request);
            self.receipt_snapshot(SnapshotRequest::Expression, move |d, p| {
                if d.settings.learning.loading == Some(request) {
                    d.settings.learning.loading = None;
                    if let Some(Projection::Expression(v)) = p {
                        d.settings.learning.directions = Some(v.clone())
                    }
                }
            })
        }
    }
    pub(super) fn learning(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        let c = &p.capture;
        let options = c.vocabulary_learning_settings;
        let context = self.settings_rows(
            u,
            vec![
                u.toggle(
                    "settings.dataStorage.cursorContextLabel",
                    c.insertion.cursor_context,
                    |d, v| d.edit_preferences(move |p| p.capture.insertion.cursor_context = v),
                )
                .tooltip(u.t("settings.dataStorage.cursorContextDesc")),
                u.hint("settings.advancedPages.cursorContextHint"),
                self.preference_input(
                    u,
                    "settings.recording.polishSkipMaxCharsLabel",
                    c.polish_skip_chars.to_string(),
                    |p, v| p.capture.polish_skip_chars = v,
                ),
            ],
        );
        let mut rows = vec![
            u.hint("settings.vocabularyLearning.description"),
            u.toggle(
                "settings.vocabularyLearning.enabled",
                c.vocabulary_learning,
                |d, v| d.edit_preferences(move |p| p.capture.vocabulary_learning = v),
            ),
        ];
        if u.env.platform == Platform::Windows {
            rows.push(
                u.picker(
                    "settings.vocabularyLearning.suggestionPosition",
                    vec![
                        (
                            SuggestionPosition::NearInput,
                            u.t("settings.vocabularyLearning.positionNearInput"),
                        ),
                        (
                            SuggestionPosition::BottomRight,
                            u.t("settings.vocabularyLearning.positionBottomRight"),
                        ),
                    ],
                    &options.suggestion_position,
                    |d, pos| d.update_learning(move |o| o.suggestion_position = pos),
                )
                .tooltip(u.t("settings.vocabularyLearning.suggestionPositionHint")),
            );
        }
        let seconds = |n| (n, u.count("settings.vocabularyLearning.seconds", n));
        rows.extend([
            u.picker(
                "settings.vocabularyLearning.observationSeconds",
                Options::OBSERVATION_SECONDS.map(seconds).collect(),
                &options.observation_seconds,
                |d, n| d.update_learning(move |o| o.observation_seconds = n),
            )
            .tooltip(u.t("settings.vocabularyLearning.observationSecondsHint")),
            u.picker(
                "settings.vocabularyLearning.suggestionSeconds",
                Options::SUGGESTION_SECONDS.map(seconds).collect(),
                &options.suggestion_seconds,
                |d, n| d.update_learning(move |o| o.suggestion_seconds = n),
            )
            .tooltip(u.t("settings.vocabularyLearning.suggestionSecondsHint")),
            u.picker(
                "settings.vocabularyLearning.maxPhraseChars",
                Options::MAX_PHRASE_CHARS
                    .map(|n| (n, u.count("settings.vocabularyLearning.characters", n)))
                    .collect(),
                &options.max_phrase_chars,
                |d, n| d.update_learning(move |o| o.max_phrase_chars = n),
            )
            .tooltip(u.t("settings.vocabularyLearning.maxPhraseCharsHint")),
            u.row(vec![
                u.button(
                    "settings.vocabularyLearning.reset",
                    Button::Secondary,
                    move |d| {
                        d.update_learning(|o| *o = Options::default());
                        d.settings.learning.reset = Some((
                            options,
                            MonotonicTick(d.env.uptime.0.saturating_add(4_000_000_000)),
                        ));
                    },
                )
                .active_if(options != Options::default()),
            ])
            .wrap()
            .justify(Justify::End),
        ]);
        if let Some((previous, until)) = self.settings.learning.reset
            && self.env.uptime < until
        {
            rows.push(u.row(vec![
                u.hint("desktop.vocabLearningReset").grow(),
                u.button("desktop.undo", Button::Ghost, move |d| {
                    d.update_learning(move |o| *o = previous)
                }),
            ]));
        }
        let mut expression = vec![
            u.toggle(
                "settings.expressionLearning.enabled",
                c.expression_learning_enabled,
                |d, v| d.edit_preferences(move |p| p.capture.expression_learning_enabled = v),
            )
            .tooltip(u.t("settings.expressionLearning.description")),
        ];
        if let Some(items) = &self.settings.learning.directions {
            expression.push(u.text(
                u.count("settings.expressionLearning.status", items.len()),
                13.,
                Weight::Regular,
                u.p.muted,
            ));
            if !items.is_empty() {
                expression.push(
                    u.row(
                        items
                            .iter()
                            .map(|v| {
                                u.text(caption(u, v), 12., Weight::Medium, u.p.text)
                                    .pad(4., 9.)
                                    .fill(u.p.subtle)
                                    .round(10.)
                            })
                            .collect(),
                    )
                    .wrap()
                    .gap(6.)
                    .pad(8., 0.),
                );
            }
            expression.push(u.button(
                "settings.expressionLearning.clear",
                Button::Destructive,
                |d| {
                    d.confirm_action(
                        "settings.expressionLearning.clear",
                        "settings.expressionLearning.clearScope",
                        vec![],
                        "common.clear",
                        |d| {
                            d.submit(
                                Command::Knowledge(KnowledgeCommand::ClearExpression),
                                |d, _, _| {
                                    d.notice("common.deleted");
                                    d.read_expression()
                                },
                            )
                        },
                    )
                },
            ));
        } else if self.settings.learning.loading.is_some() {
            expression.push(u.loading())
        } else {
            expression.push(u.row(vec![
                u.hint("settings.expressionLearning.error").grow(),
                u.button("common.retry", Button::Secondary, Self::read_expression),
            ]));
        }
        vec![
            context,
            u.heading("settings.vocabularyLearning.title"),
            self.settings_rows(u, rows),
            u.heading("settings.expressionLearning.title"),
            self.settings_rows(u, expression),
        ]
    }
    fn update_learning(&mut self, change: impl Fn(&mut Options) + Clone + 'static) {
        self.settings.learning.reset = None;
        self.edit_preferences(move |p| change(&mut p.capture.vocabulary_learning_settings))
    }

    pub(super) fn strategy(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        let mut rows = vec![
            u.toggle(
                "settings.recording.polishStrategyEnabledLabel",
                p.capture.polish_strategy_enabled,
                |d, v| d.edit_preferences(move |p| p.capture.polish_strategy_enabled = v),
            )
            .tooltip(u.t("settings.recording.polishStrategyEnabledDesc")),
        ];
        if p.capture.polish_strategy_enabled {
            rows.push(self.setting_row(
                u,
                u.t("settings.recording.polishStrategyScriptLabel"),
                None,
                u.button(
                    "settings.recording.polishStrategyEdit",
                    Button::Secondary,
                    Self::edit_strategy,
                ),
            ));
        }
        vec![self.settings_rows(u, rows)]
    }
    fn edit_strategy(&mut self) {
        let Some(p) = self.preferences() else { return };
        self.settings.learning.script = p.settings.capture.polish_strategy_script.clone();
        self.settings.learning.original = Some(self.settings.learning.script.clone());
        self.show_strategy_editor()
    }
    pub(crate) fn strategy_dirty(&self) -> Option<bool> {
        self.settings
            .learning
            .original
            .as_ref()
            .map(|old| old != &self.settings.learning.script)
    }
    pub(crate) fn clear_strategy_editor(&mut self) {
        self.modal = None;
        self.settings.learning.original = None;
        self.settings.learning.script.clear();
    }
    pub(crate) fn show_strategy_editor(&mut self) {
        self.dialog_with_cancel(
            "settings.recording.polishStrategyEditorTitle",
            |d, u| {
                let draft = &d.settings.learning.script;
                let mut controls = vec![u.live(
                    "strategy-script",
                    u.t("settings.recording.polishStrategyScriptLabel"),
                    u.input_kind(
                        "settings.recording.polishStrategyScriptPlaceholder",
                        draft,
                        Field::Multi(16),
                    ),
                    |d, event| {
                        if let Intent::Edit(_, value) = event {
                            d.settings.learning.script = value
                        }
                    },
                )];
                if draft.len() > MAX_STRATEGY_BYTES {
                    controls.push(u.text(
                        u.fmt(
                            "desktop.scriptTooLarge",
                            &[("max", MAX_STRATEGY_BYTES.to_string())],
                        ),
                        13.,
                        Weight::Medium,
                        u.p.danger,
                    ));
                }
                controls.push(
                    u.row(vec![
                        u.button(
                            "settings.recording.polishStrategySkillCopy",
                            Button::Secondary,
                            |d| {
                                d.effects.push(Effect::Copy(strategy_prompt(
                                    &d.settings.learning.script,
                                )))
                            },
                        ),
                        u.col(vec![]).grow(),
                        u.button("common.cancel", Button::Ghost, Self::cancel_dialog),
                        u.button("channelEditor.save", Button::Primary, |d| {
                            if d.settings.learning.script.len() > MAX_STRATEGY_BYTES {
                                return;
                            }
                            let script = std::mem::take(&mut d.settings.learning.script);
                            d.clear_strategy_editor();
                            d.edit_preferences(move |p| {
                                p.capture.polish_strategy_script = script.clone()
                            });
                        }),
                    ])
                    .wrap(),
                );
                controls
            },
            Self::request_editor_close,
        );
        self.present_as(DialogStyle::Form { width: 735. });
    }
}
