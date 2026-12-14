use serde_json::json;

use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn about(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.about_resources(ui, view);
        view.read("get_platform_capabilities");
        if view.data("get_platform_capabilities")["supportsAutoUpdate"] == true {
            card(ui, view.t("settings.about.autoUpdateSectionTitle"), |ui| {
                self.toggle(
                    ui,
                    view,
                    "/autoUpdateCheck",
                    "settings.recording.autoUpdateCheckLabel",
                    Some("settings.recording.autoUpdateCheckDesc"),
                );
                view.read("get_update_channel");
                let mut beta = view.data("get_update_channel").as_str() == Some("beta");
                ui.add_enabled_ui(
                    view.data("get_update_channel").is_string() && !view.busy("set_update_channel"),
                    |ui| {
                        if ui
                            .checkbox(&mut beta, view.t("settings.about.betaChannelToggleLabel"))
                            .changed()
                        {
                            view.run(
                                "set_update_channel",
                                json!({"channel":if beta {"beta"} else {"stable"}}),
                                &["get_update_channel", "get_settings_snapshot"],
                            );
                        }
                    },
                );
            });
        }
    }
}
