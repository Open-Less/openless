
use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn network(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.network.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/useSystemProxy",
                "settings.network.useSystemProxyLabel",
                Some("settings.network.useSystemProxyDesc"),
            );
        });
    }

    pub(super) fn debug(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.debug.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/recordAudioForDebug",
                "settings.recording.recordAudioForDebugLabel",
                Some("settings.recording.recordAudioForDebugDesc"),
            );
            if view.prefs()["recordAudioForDebug"] == true {
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveProcessed",
                    "settings.recording.debugArchiveProcessedLabel",
                    Some("settings.recording.debugArchiveProcessedDesc"),
                );
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveRaw",
                    "settings.recording.debugArchiveRawLabel",
                    Some("settings.recording.debugArchiveRawDesc"),
                );
            }
            self.number(
                ui,
                view,
                "/audioRecordingMaxEntries",
                "settings.recording.audioRecordingMaxEntriesLabel",
                1.0,
                10000.0,
                true,
            );
        });
    }
}
