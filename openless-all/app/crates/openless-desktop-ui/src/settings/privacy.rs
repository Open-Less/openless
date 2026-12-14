use crate::ui as design;
use egui::{vec2, Align, Layout, RichText, Sense, Stroke, Ui};
use serde_json::json;

use super::Settings;

fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(0.5, ui.visuals().window_stroke.color),
    );
}

impl Settings {
    pub(super) fn privacy(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        #[cfg(target_os = "linux")]
        self.linux_permissions
            .show(ui, view, &mut self.reopen_guide);
        #[cfg(not(target_os = "linux"))]
        {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(view.t("settings.permissions.title"))
                        .font(design::semibold(14.0)),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(view.t("desktopGuide.reopen"))
                                    .font(design::medium(12.5))
                                    .color(design::secondary(ui)),
                            )
                            .frame(false),
                        )
                        .on_hover_text(view.t("desktopGuide.reopenHint"))
                        .clicked()
                    {
                        self.reopen_guide = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
            ui.add_space(10.0);
            hairline(ui);

            Self::permission(
                ui,
                view,
                "settings.permissions.micLabel",
                "check_microphone_permission",
                "request_microphone_permission",
                "microphone",
            );
            hairline(ui);

            if cfg!(target_os = "macos") {
                Self::permission(
                    ui,
                    view,
                    "settings.permissions.accLabel",
                    "check_accessibility_permission",
                    "request_accessibility_permission",
                    "accessibility",
                );
                hairline(ui);
            }

            if view.data("get_platform_capabilities")["supportsDesktopHotkey"] == true {
                view.read("get_hotkey_status");
                let state = view.data("get_hotkey_status")["state"].as_str();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(view.t("settings.permissions.hotkeyLabel"))
                            .font(design::medium(13.5)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        match state {
                            Some("installed") => {
                                let label = format!(
                                    "✓ {}",
                                    view.t("settings.permissions.hotkeyInstalled")
                                );
                                design::pill_badge(ui, &label, design::BadgeTone::Success);
                            }
                            Some("failed") => {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(view.t("desktopGuide.recheck"))
                                                .size(12.0),
                                        )
                                        .corner_radius(14),
                                    )
                                    .clicked()
                                {
                                    view.actions.invalidate.push("get_hotkey_status");
                                }
                                design::pill_badge(
                                    ui,
                                    view.t("settings.permissions.hotkeyFailed"),
                                    design::BadgeTone::Danger,
                                );
                            }
                            Some("starting") => {
                                design::pill_badge(
                                    ui,
                                    view.t("settings.permissions.hotkeyStarting"),
                                    design::BadgeTone::Neutral,
                                );
                            }
                            _ => {
                                design::pill_badge(
                                    ui,
                                    view.t("settings.permissions.checking"),
                                    design::BadgeTone::Neutral,
                                );
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                hairline(ui);
            }
            ui.add_space(26.0);
        }

        // Data storage section (matching web-privacy.png clean flat layout)
        ui.label(
            RichText::new(view.t("settings.dataStorage.title"))
                .font(design::semibold(14.0))
                .weak(),
        );
        ui.add_space(10.0);
        hairline(ui);
        ui.add_space(12.0);
        self.number(
            ui,
            view,
            "/historyRetentionDays",
            "settings.recording.historyRetentionLabel",
            0.0,
            365.0,
            true,
        );
        ui.add_space(10.0);
        self.number(
            ui,
            view,
            "/historyMaxEntries",
            "settings.recording.historyMaxEntriesLabel",
            5.0,
            200.0,
            true,
        );
        ui.add_space(10.0);
        self.number(
            ui,
            view,
            "/polishContextWindowMinutes",
            "settings.recording.polishContextWindowLabel",
            0.0,
            60.0,
            true,
        );
        ui.add_space(14.0);
        if ui
            .add_enabled(
                !view.busy("clear_history"),
                egui::Button::new(view.t("common.clear")).corner_radius(12),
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
    }
}
