use serde_json::json;

use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn privacy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        #[cfg(target_os = "linux")]
        self.linux_permissions
            .show(ui, view, &mut self.reopen_guide);
        #[cfg(not(target_os = "linux"))]
        card(ui, view.t("settings.permissions.title"), |ui| {
            if ui
                .button(view.t("desktopGuide.reopen"))
                .on_hover_text(view.t("desktopGuide.reopenHint"))
                .clicked()
            {
                self.reopen_guide = true;
                ui.ctx().request_repaint();
            }
            if view.data("get_platform_capabilities")["supportsDesktopHotkey"] == true {
                view.read("get_hotkey_status");
                ui.horizontal_wrapped(|ui| {
                    ui.label(view.t("settings.permissions.hotkeyLabel"));
                    ui.strong(
                        view.t(match view.data("get_hotkey_status")["state"].as_str() {
                            Some("installed") => "settings.permissions.hotkeyInstalled",
                            Some("starting") => "settings.permissions.hotkeyStarting",
                            Some("failed") => "settings.permissions.hotkeyFailed",
                            _ => "settings.permissions.checking",
                        }),
                    );
                    if ui.small_button(view.t("desktopGuide.recheck")).clicked() {
                        view.actions.invalidate.push("get_hotkey_status");
                    }
                });
            }
            Self::permission(
                ui,
                view,
                "settings.permissions.micLabel",
                "check_microphone_permission",
                "request_microphone_permission",
                "microphone",
            );
            if cfg!(target_os = "macos") {
                Self::permission(
                    ui,
                    view,
                    "settings.permissions.accLabel",
                    "check_accessibility_permission",
                    "request_accessibility_permission",
                    "accessibility",
                );
            }
        });
        card(ui, view.t("settings.dataStorage.title"), |ui| {
            self.number(
                ui,
                view,
                "/historyRetentionDays",
                "settings.recording.historyRetentionLabel",
                0.0,
                365.0,
                true,
            );
            self.number(
                ui,
                view,
                "/historyMaxEntries",
                "settings.recording.historyMaxEntriesLabel",
                5.0,
                200.0,
                true,
            );
            self.number(
                ui,
                view,
                "/polishContextWindowMinutes",
                "settings.recording.polishContextWindowLabel",
                0.0,
                60.0,
                true,
            );
            if ui
                .add_enabled(
                    !view.busy("clear_history"),
                    egui::Button::new(view.t("common.clear")),
                )
                .clicked()
            {
                view.confirm(
                    view.t("history.confirmClearLocal").to_owned(),
                    "clear_history",
                    json!({}),
                    &["list_history", "history", "get_activity_stats"],
                );
            }
        });
    }
}
