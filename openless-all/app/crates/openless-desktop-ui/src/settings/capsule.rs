
use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn capsule(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.recording.capsuleGroupTitle"), |ui| {
            self.toggle(
                ui,
                view,
                "/showCapsule",
                "settings.recording.capsuleLabel",
                Some("settings.recording.capsuleDesc"),
            );
            ui.add_enabled_ui(view.prefs()["showCapsule"] == true, |ui| {
                if cfg!(any(windows, target_os = "macos")) {
                    let mut choices = vec![(
                        "cursorScreen",
                        "settings.recording.capsuleDisplayCursorScreen",
                    )];
                    if cfg!(windows) {
                        choices.extend([
                            (
                                "primaryScreen",
                                "settings.recording.capsuleDisplayPrimaryScreen",
                            ),
                            (
                                "foregroundWindowScreen",
                                "settings.recording.capsuleDisplayForegroundWindowScreen",
                            ),
                        ]);
                    }
                    choices.push(("allScreens", "settings.recording.capsuleDisplayAllScreens"));
                    self.choice(
                        ui,
                        view,
                        "/capsuleDisplayMode",
                        "settings.recording.capsuleDisplayModeLabel",
                        &choices,
                    );
                }
                self.choice(
                    ui,
                    view,
                    "/capsuleStyle",
                    "settings.recording.capsuleStyleLabel",
                    &[
                        ("classic", "settings.recording.capsuleStyleClassic"),
                        ("siri", "settings.recording.capsuleStyleSiri"),
                    ],
                );
                self.toggle(
                    ui,
                    view,
                    "/capsuleTranscriptEnabled",
                    "settings.recording.capsuleTranscriptLabel",
                    Some("settings.recording.capsuleTranscriptDesc"),
                );
                if view.prefs()["capsuleTranscriptEnabled"] == true {
                    self.number(
                        ui,
                        view,
                        "/capsuleTranscriptFontSize",
                        "settings.recording.capsuleTranscriptFontSize",
                        12.0,
                        20.0,
                        true,
                    );
                }
            });
        });
    }
}
