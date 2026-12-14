use serde_json::json;

use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn cursor_context(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(
            ui,
            view.t("settings.advancedPages.cursorContextTitle"),
            |ui| {
                self.toggle(
                    ui,
                    view,
                    "/cursorContextEnabled",
                    "settings.dataStorage.cursorContextLabel",
                    Some("settings.dataStorage.cursorContextDesc"),
                );
                self.number(
                    ui,
                    view,
                    "/polishSkipMaxChars",
                    "settings.recording.polishSkipMaxCharsLabel",
                    0.0,
                    50.0,
                    true,
                );
                self.toggle(
                    ui,
                    view,
                    "/vocabularyLearningEnabled",
                    "settings.vocabularyLearning.enabled",
                    Some("settings.vocabularyLearning.description"),
                );
                if cfg!(windows) {
                    self.choice(
                        ui,
                        view,
                        "/vocabularyLearningSettings/suggestionPosition",
                        "settings.vocabularyLearning.suggestionPosition",
                        &[
                            ("nearInput", "settings.vocabularyLearning.positionNearInput"),
                            (
                                "bottomRight",
                                "settings.vocabularyLearning.positionBottomRight",
                            ),
                        ],
                    );
                }
                if view.prefs()["vocabularyLearningEnabled"] == true {
                    if ui
                        .add_enabled(
                            !view.busy("update_setting_fields"),
                            egui::Button::new(view.t("settings.vocabularyLearning.reset")),
                        )
                        .clicked()
                    {
                        view.edit("/vocabularyLearningSettings",json!({"observationSeconds":60,"suggestionSeconds":10,"maxPhraseChars":12,"suggestionPosition":"nearInput"}));
                    }
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/observationSeconds",
                        "settings.vocabularyLearning.observationSeconds",
                        10.0,
                        60.0,
                        true,
                    );
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/suggestionSeconds",
                        "settings.vocabularyLearning.suggestionSeconds",
                        5.0,
                        60.0,
                        true,
                    );
                    self.number(
                        ui,
                        view,
                        "/vocabularyLearningSettings/maxPhraseChars",
                        "settings.vocabularyLearning.maxPhraseChars",
                        2.0,
                        32.0,
                        true,
                    );
                }
                self.toggle(
                    ui,
                    view,
                    "/expressionLearningEnabled",
                    "settings.expressionLearning.enabled",
                    Some("settings.expressionLearning.description"),
                );
                if view.prefs()["expressionLearningEnabled"] == true {
                    view.query(
                        "settings_expression_profile",
                        "get_expression_profile",
                        json!({}),
                    );
                    let profile = view.data("settings_expression_profile");
                    let directions = profile["directions"]
                        .as_array()
                        .map(|arr| arr.len())
                        .unwrap_or(0);
                    if directions > 0 {
                        if ui
                            .add_enabled(
                                !view.busy("clear_expression_profile"),
                                egui::Button::new(view.t("settings.expressionLearning.clear")),
                            )
                            .clicked()
                        {
                            view.run(
                                "clear_expression_profile",
                                json!({}),
                                &["settings_expression_profile"],
                            );
                        }
                    }
                }
            },
        );
    }

    pub(super) fn polish_strategy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(
            ui,
            view.t("settings.advancedPages.polishStrategyTitle"),
            |ui| {
                self.toggle(
                    ui,
                    view,
                    "/polishStrategyEnabled",
                    "settings.recording.polishStrategyEnabledLabel",
                    Some("settings.recording.polishStrategyEnabledDesc"),
                );
                if view.prefs()["polishStrategyEnabled"] == true {
                    ui.small(view.t("settings.recording.polishStrategyScriptDesc"));
                    let script_len = view.prefs()["polishStrategyScript"]
                        .as_str()
                        .map(|s| s.chars().count())
                        .unwrap_or(0);
                    if script_len > 0 {
                        ui.small(format!("{script_len} / 32768"));
                    }
                    self.text(
                        ui,
                        view,
                        "/polishStrategyScript",
                        "settings.recording.polishStrategyScriptLabel",
                        true,
                    );
                }
            },
        );
    }
}
