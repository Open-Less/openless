mod diagnostics;
mod dsp;
mod search;
mod smart_mic;
use crate::{actions::Field, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::Disableable;
use openless_core::{
    expression_observation::StableExpressionDirection, shared_types::VocabularyLearningSettings,
};
use serde_json::json;

#[derive(Default)]
pub(super) struct Advanced {
    debug: diagnostics::Diagnostics,
    directions: Option<Vec<StableExpressionDirection>>,
    directions_loading: bool,
    directions_error: Option<SharedString>,
    directions_generation: u64,
    directions_at: Option<std::time::Instant>,
    pub(super) detailed_dsp: bool,
    sliders: std::collections::HashMap<String, Entity<gpui_component::slider::SliderState>>,
    search: search::Search,
}
impl Workspace {
    pub(super) fn advanced_on_focus(&mut self, cx: &mut Context<Self>) {
        let state = &self.settings.advanced;
        match self.settings.sub {
            "cursorContext" if !state.directions_loading
                && state.directions_at.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(2)) =>
            {
                self.read_expression(cx)
            }
            "webSearch" => self.sync_search_settings(cx),
            _ => {}
        }
    }

    pub(super) fn open_advanced(&mut self, id: &str, cx: &mut Context<Self>) {
        self.settings.advanced.detailed_dsp = false;
        match id {
            "cursorContext" => self.read_expression(cx),
            "webSearch" => self.fetch_search_settings(cx),
            "smartMicrophone" => self.load_devices(cx),
            _ => {}
        }
    }
    pub(super) fn advanced_page(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        match id {
            "cursorContext"
                if self.settings.advanced.directions.is_none()
                    && !self.settings.advanced.directions_loading
                    && self.settings.advanced.directions_error.is_none() =>
            {
                let view = cx.weak_entity();
                w.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |s, cx| {
                        if s.page == crate::shell::Page::Settings
                            && s.settings.section == "advanced"
                            && s.settings.sub == "cursorContext"
                            && s.settings.advanced.directions.is_none()
                            && !s.settings.advanced.directions_loading
                            && s.settings.advanced.directions_error.is_none()
                        {
                            s.read_expression(cx);
                        }
                    });
                });
            }
            "webSearch" if self.needs_search_initial_load() => {
                let view = cx.weak_entity();
                w.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |s, cx| {
                        if s.page == crate::shell::Page::Settings
                            && s.settings.section == "advanced"
                            && s.settings.sub == "webSearch"
                            && s.needs_search_initial_load()
                        {
                            s.fetch_search_settings(cx);
                        }
                    });
                });
            }
            _ => {}
        }
        let v = &self.prefs;
        match id {
            "customSyncServer" => self.custom_sync_page(w, cx),
            "dictationReferences" => self
                .group_card("settings.advancedPages.dictationReferencesTitle")
                .child(self.switch_row(
                    "/dictationReferencesEnabled",
                    "settings.dictationReferences.enabledLabel",
                    "settings.dictationReferences.enabledDesc",
                    v.dictation_references_enabled,
                    cx,
                )),
            "cursorContext" => self.context_settings(cx),
            "startupDiagnostics" => self.startup_report(cx),
            "debug" => self.diagnostics_page(cx),
            "polishStrategy" => self.strategy_settings(cx),
            "voiceEnhancement" => self.audio_settings(w, cx),
            "smartMicrophone" => self.smart_mic_settings(cx),
            "webSearch" => self.search_settings(w, cx),
            "liveInput" => self
                .group_card("settings.advancedPages.liveInputTitle")
                .child(
                    self.setting(
                        "settings.advanced.windowsCompositionInputLabel",
                        "settings.advanced.windowsCompositionInputDesc",
                        self.switch_control(
                            "composition",
                            self.t("settings.advanced.windowsCompositionInputLabel"),
                            v.windows_composition_input,
                            cx,
                            |s, next, _, cx| s.edit("/windowsCompositionInput", next, cx),
                        )
                        .disabled(
                            cfg!(windows)
                                && v.windows_insertion_mode
                                    != openless_core::shared_types::WindowsInsertionMode::Tsf,
                        ),
                    ),
                ),
            "localModels" => self.model_content(cx),
            _ => col().flex_1().child(self.empty_failed(
                "advanced-route-failed",
                EmptySize::Page,
                ErrorScope::Settings,
                "",
                false,
                self.click(cx, |s, _, cx| s.route_settings("advanced", "", cx)),
            )),
        }
    }
    fn read_expression(&mut self, cx: &mut Context<Self>) {
        let adv = &mut self.settings.advanced;
        adv.directions_generation = adv.directions_generation.wrapping_add(1);
        let generation = adv.directions_generation;
        adv.directions_loading = true;
        adv.directions_at = Some(std::time::Instant::now());
        if adv.directions.is_none() {
            adv.directions_error = None;
        }
        cx.notify();
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                Ok(
                    tokio::task::spawn_blocking(move || core.expression_profile_directions())
                        .await??,
                )
            },
            move |s, result, _| {
                if s.settings.advanced.directions_generation != generation {
                    return;
                }
                s.settings.advanced.directions_loading = false;
                match result {
                    Ok(directions) => {
                        s.settings.advanced.directions = Some(directions);
                        s.settings.advanced.directions_error = None;
                    }
                    Err(_) if s.settings.advanced.directions.is_none() => {
                        s.settings.advanced.directions_error =
                            Some(s.t("settings.expressionLearning.error"));
                    }
                    Err(_) => {}
                }
            },
        );
    }
    fn context_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let cursor = self
            .group_card("settings.advancedPages.cursorContextTitle")
            .child(self.switch_row(
                "/cursorContextEnabled",
                "settings.dataStorage.cursorContextLabel",
                "settings.dataStorage.cursorContextDesc",
                v.cursor_context_enabled,
                cx,
            ))
            .child(paragraph(
                self.t("settings.advancedPages.cursorContextHint"),
                12.,
                p.muted,
            ))
            .child(self.number_row(
                "/polishSkipMaxChars",
                "settings.recording.polishSkipMaxCharsLabel",
                "settings.recording.polishSkipMaxCharsDesc",
                v.polish_skip_max_chars,
                0..=50,
                cx,
            ));
        let settings = &v.vocabulary_learning_settings;
        let mut vocabulary = self
            .group_card("settings.vocabularyLearning.title")
            .child(paragraph(
                self.t("settings.vocabularyLearning.description"),
                12.,
                p.muted,
            ))
            .child(self.switch_row(
                "/vocabularyLearningEnabled",
                "settings.vocabularyLearning.enabled",
                "",
                v.vocabulary_learning_enabled,
                cx,
            ))
            .when(cfg!(windows), |d| {
                d.child(self.option_row(
                    "/vocabularyLearningSettings/suggestionPosition",
                    "settings.vocabularyLearning.suggestionPosition",
                    "settings.vocabularyLearning.suggestionPositionHint",
                    settings.suggestion_position,
                    &[
                        ("nearInput", "settings.vocabularyLearning.positionNearInput"),
                        (
                            "bottomRight",
                            "settings.vocabularyLearning.positionBottomRight",
                        ),
                    ],
                    cx,
                ))
            });
        for (field, min, max, value, unit) in [
            (
                "observationSeconds",
                10,
                60,
                settings.observation_seconds,
                "settings.vocabularyLearning.seconds",
            ),
            (
                "suggestionSeconds",
                5,
                60,
                settings.suggestion_seconds,
                "settings.vocabularyLearning.seconds",
            ),
            (
                "maxPhraseChars",
                2,
                32,
                settings.max_phrase_chars,
                "settings.vocabularyLearning.characters",
            ),
        ] {
            let key = format!("/vocabularyLearningSettings/{field}");
            let options = (min..=max)
                .map(|n| (self.lang.count(unit, n), n == value))
                .collect();
            let picker = self.picker(
                field,
                self.lang.count(unit, value),
                options,
                cx,
                move |s, index, _, cx| s.edit(&key, min + index as u32, cx),
            );
            vocabulary = vocabulary.child(self.setting(
                &format!("settings.vocabularyLearning.{field}"),
                &format!("settings.vocabularyLearning.{field}Hint"),
                picker,
            ))
        }
        vocabulary = vocabulary.child(
            row().justify_end().child(
                p.button(
                    "reset-learning",
                    self.t("settings.vocabularyLearning.reset"),
                )
                .on_press(self.click(cx, |s, _, cx| {
                    let previous = s.prefs.vocabulary_learning_settings;
                    s.edit(
                        "/vocabularyLearningSettings",
                        json!(VocabularyLearningSettings::default()),
                        cx,
                    );
                    s.toast_undo(
                        s.t("desktop.vocabLearningReset"),
                        std::rc::Rc::new(move |s, _, cx| {
                            s.edit("/vocabularyLearningSettings", json!(previous), cx);
                        }),
                        cx,
                    );
                })),
            ),
        );
        let mut expression =
            self.group_card("settings.expressionLearning.title")
                .child(self.switch_row(
                    "/expressionLearningEnabled",
                    "settings.expressionLearning.enabled",
                    "settings.expressionLearning.description",
                    v.expression_learning_enabled,
                    cx,
                ));
        let expr_body = if let Some(directions) = &self.settings.advanced.directions {
            Some(
                col()
                    .w_full()
                    .gap(dp(10.))
                    .child(paragraph(
                        self.lang
                            .count("settings.expressionLearning.status", directions.len()),
                        13.,
                        p.secondary,
                    ))
                    .child(
                        row()
                            .gap(dp(6.))
                            .flex_wrap()
                            .children(directions.iter().map(|item| {
                                let feature = json!(item.feature);
                                let key = format!(
                                    "settings.expressionLearning.{}{}",
                                    feature.as_str().unwrap_or_default(),
                                    if item.direction > 0 { "More" } else { "Less" }
                                );
                                p.badge(self.t(&key))
                            })),
                    )
                    .child(
                        row().justify_end().child(
                            p.button(
                                "clear-expressions",
                                self.t("settings.expressionLearning.clear"),
                            )
                            .text_color(p.red)
                            .on_press(self.click(cx, |s, w, cx| {
                                s.destructive(
                                    s.t("settings.expressionLearning.clear"),
                                    s.t("settings.expressionLearning.clearScope"),
                                    s.t("common.clear"),
                                    w,
                                    cx,
                                    |s, _, cx| {
                                        let core = s.desktop.core.clone();
                                        s.save_dialog(
                                            cx,
                                            async move {
                                                tokio::task::spawn_blocking(move || {
                                                    core.clear_expression_profile()
                                                })
                                                .await??;
                                                Ok(())
                                            },
                                            |s, _, cx| {
                                                s.read_expression(cx);
                                                s.toast(s.t("common.deleted"), false, cx)
                                            },
                                        );
                                    },
                                );
                            })),
                        ),
                    ),
            )
        } else if self.settings.advanced.directions_loading {
            Some(
                col()
                    .w_full()
                    .min_h(dp(54.))
                    .child(crate::skeleton::document_lines(
                        "expression-learning-skel",
                        p,
                        2,
                    )),
            )
        } else {
            self.settings
                .advanced
                .directions_error
                .clone()
                .map(|err| {
                    row()
                        .w_full()
                        .p(dp(12.))
                        .gap(dp(10.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.red.opacity(0.08))
                        .child(paragraph(err, 13., p.red).flex_1())
                        .child(
                            p.button("retry-expression", self.t("emptyStates.tryAgain"))
                                .on_press(self.click(cx, |s, _, cx| s.read_expression(cx))),
                        )
                })
        };
        expression = expression.child(crate::motion::Disclosure {
            id: "expression-learning-body".into(),
            body: expr_body,
        });
        col()
            .gap(dp(14.))
            .child(cursor)
            .child(vocabulary)
            .child(expression)
    }
    fn strategy_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        self.group_card("settings.advancedPages.polishStrategyTitle")
            .child(self.switch_row(
                "/polishStrategyEnabled",
                "settings.recording.polishStrategyEnabledLabel",
                "settings.recording.polishStrategyEnabledDesc",
                self.prefs.polish_strategy_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "polish-strategy-script-row".into(),
                body: self.prefs.polish_strategy_enabled.then(|| {
                    self.setting(
                        "settings.recording.polishStrategyScriptLabel",
                        "",
                        p.button("script", self.t("settings.recording.polishStrategyEdit"))
                            .on_press(self.click(cx, |s, w, cx| {
                                let field = Field::new(
                                    s.t("settings.recording.polishStrategyScriptLabel"),
                                    s.prefs.polish_strategy_script.clone(),
                                )
                                .lines(16);
                                s.dialog(
                                    crate::actions::DialogSpec::new(
                                        s.t("settings.recording.polishStrategyEditorTitle"),
                                        "",
                                        s.t("channelEditor.save"),
                                    )
                                    .fields(vec![field]),
                                    w,
                                    cx,
                                    |s, values, _, cx| {
                                        if values[0].len()
                                            > openless_core::polish_strategy::MAX_SCRIPT_BYTES
                                        {
                                            return s.problem(
                                                s.lang.fmt(
                                                    "desktop.scriptTooLarge",
                                                    &[("max", "32,768".into())],
                                                ),
                                                cx,
                                            );
                                        }
                                        s.confirmed(cx);
                                        s.edit("/polishStrategyScript", values[0].clone(), cx)
                                    },
                                );
                                s.dialog_content(|s, cx| {
                                    let copied = s.is_copied("advanced-strategy");
                                    col().items_start().child(
                                        s.p.copy_button(
                                            "copy-strategy",
                                            s.t("settings.recording.polishStrategySkillCopy"),
                                            copied,
                                        )
                                        .on_press(s.click(
                                            cx,
                                            |s, _, cx| {
                                                let text = s.form_text(0, cx);
                                                let draft = if text.trim().is_empty() {
                                                    "(empty — write the strategy from scratch)"
                                                } else {
                                                    &text
                                                };
                                                let longest = draft
                                                    .split(|c| c != '~')
                                                    .map(str::len)
                                                    .max()
                                                    .unwrap_or(0);
                                                let fence = "~".repeat((longest + 1).max(3));
                                                let skill =
                                                    include_str!("../../../assets/strategy.txt")
                                                        .replace("~~~", &fence)
                                                        .replace(
                                                            "__OPENLESS_EDITOR_DRAFT__",
                                                            draft,
                                                        );
                                                s.copy_for("advanced-strategy", skill, cx)
                                            },
                                        )),
                                    )
                                });
                                s.dialog_options(735., false, true);
                                s.protect_draft(s.t("desktop.discardHint"), cx)
                            })),
                    )
                }),
            })
    }
}
