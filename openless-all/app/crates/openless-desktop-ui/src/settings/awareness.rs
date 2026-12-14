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
            },
        );
    }

    pub(super) fn polish_strategy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(
            ui,
            view.t("settings.advancedPages.polishStrategyTitle"),
            |ui| {
                self.number(
                    ui,
                    view,
                    "/polishSkipMaxChars",
                    "settings.recording.polishSkipMaxCharsLabel",
                    0.0,
                    10000.0,
                    true,
                );
                self.toggle(
                    ui,
                    view,
                    "/polishStrategyEnabled",
                    "settings.recording.polishStrategyEnabledLabel",
                    Some("settings.recording.polishStrategyEnabledDesc"),
                );
                if view.prefs()["polishStrategyEnabled"] == true {
                    ui.small(view.t("settings.recording.polishStrategyScriptDesc"));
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
