use serde_json::json;

use super::{
    controls::{card, group, row, switch},
    Settings,
};

impl Settings {
    pub(super) fn text_input(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let caps = view.data("get_platform_capabilities");
        if caps["supportsVoiceEdit"] == true {
            group(
                ui,
                view.t("settings.selectionWorkspace.title"),
                true,
                |ui| {
                    row(
                        ui,
                        view.t("voiceEdit.title"),
                        Some(view.t("voiceEdit.description")),
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let mut enabled = view.prefs()["voiceEditEnabled"] == true;
                                if switch(ui, view.t("voiceEdit.title"), &mut enabled) {
                                    view.edit("/voiceEditEnabled", json!(enabled));
                                }
                                #[cfg(target_os = "linux")]
                                self.linux_voice_edit.action(ui, view, enabled);
                                #[cfg(not(target_os = "linux"))]
                                {
                                    let can_open = view.prefs()["voiceEditEnabled"] == true
                                        && enabled
                                        && !view.busy("voice_edit_window_open");
                                    let open = ui.add_enabled(
                                        can_open,
                                        egui::Button::new(view.t("voiceEdit.openPanel")).wrap(),
                                    );
                                    #[cfg(feature = "desktop-qa")]
                                    crate::qa::button(
                                        ui.ctx(),
                                        view.t("voiceEdit.openPanel"),
                                        &open,
                                    );
                                    if open.clicked() {
                                        view.run("voice_edit_window_open", json!({}), &[]);
                                    }
                                }
                            });
                            #[cfg(target_os = "linux")]
                            self.linux_voice_edit.notice(ui, view);
                        },
                    );
                    self.toggle(
                        ui,
                        view,
                        "/selectionVoiceEnabled",
                        "settings.selectionWorkspace.voiceEnable",
                        Some("settings.selectionWorkspace.hint"),
                    );
                    if view.prefs()["selectionVoiceEnabled"] == true {
                        row(
                            ui,
                            view.t("settings.selectionWorkspace.extraControls"),
                            Some(view.t("settings.selectionWorkspace.extraControlsDesc")),
                            |ui| {
                                if ui
                                    .button(view.t("settings.selectionWorkspace.openExtraControls"))
                                    .clicked()
                                {
                                    self.open_selection_controls();
                                }
                            },
                        );
                    } else {
                        self.navigation.selection_open = false;
                    }
                },
            );
            if self.navigation.selection_open {
                self.selection_controls(ui, view);
            }
        } else {
            self.navigation.selection_open = false;
        }
        if caps["supportsDesktopHotkey"] == false {
            return;
        }
        card(ui, view.t("settings.recording.insertGroupTitle"), |ui| {
            self.insertion(ui, view)
        });
        card(ui, view.t("settings.recording.startupGroupTitle"), |ui| {
            view.read("plugin:autostart|is_enabled");
            let autostart = view.data("plugin:autostart|is_enabled").as_bool();
            ui.add_enabled_ui(
                autostart.is_some()
                    && !view.busy("plugin:autostart|enable")
                    && !view.busy("plugin:autostart|disable"),
                |ui| {
                    let mut enabled = autostart.unwrap_or(false);
                    if ui
                        .checkbox(&mut enabled, view.t("settings.recording.startupAtBoot"))
                        .changed()
                    {
                        view.run(
                            if enabled {
                                "plugin:autostart|enable"
                            } else {
                                "plugin:autostart|disable"
                            },
                            json!({}),
                            &["plugin:autostart|is_enabled"],
                        );
                    }
                },
            );
            self.toggle(
                ui,
                view,
                "/startMinimized",
                "settings.recording.startMinimizedLabel",
                Some(if cfg!(target_os = "linux") {
                    "settings.recording.startMinimizedDescLinux"
                } else {
                    "settings.recording.startMinimizedDesc"
                }),
            );
            self.toggle(
                ui,
                view,
                "/autoUpdateCheck",
                "settings.recording.autoUpdateCheckLabel",
                Some("settings.recording.autoUpdateCheckDesc"),
            );
        });
    }

    fn insertion(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.toggle(
            ui,
            view,
            "/insertAtCurrentCursor",
            "settings.recording.insertAtCurrentCursorLabel",
            Some("settings.recording.insertAtCurrentCursorDesc"),
        );
        let clipboard =
            view.data("get_platform_capabilities")["supportsClipboardPasteInsertion"] != false;
        ui.add_enabled_ui(clipboard, |ui| {
            self.toggle(
                ui,
                view,
                "/restoreClipboardAfterPaste",
                "settings.recording.restoreClipboardLabel",
                Some("settings.recording.restoreClipboardDesc"),
            );
            if !cfg!(target_os = "macos") {
                let mut plain = cfg!(windows) && view.prefs()["pasteShortcut"] == "shiftInsert";
                ui.add_enabled_ui(!plain, |ui| {
                    let normal = [
                        ("ctrlV", "settings.recording.pasteShortcutCtrlV"),
                        ("ctrlShiftV", "settings.recording.pasteShortcutCtrlShiftV"),
                    ];
                    self.choice(
                        ui,
                        view,
                        "/pasteShortcut",
                        "settings.recording.pasteShortcutLabel",
                        if plain {
                            &[("shiftInsert", "settings.recording.pasteShortcutShiftInsert")]
                        } else {
                            &normal
                        },
                    );
                });
                if cfg!(windows)
                    && row(
                        ui,
                        view.t("settings.recording.plainTextInsertionLabel"),
                        Some(view.t("settings.recording.plainTextInsertionDesc")),
                        |ui| {
                            switch(
                                ui,
                                view.t("settings.recording.plainTextInsertionLabel"),
                                &mut plain,
                            )
                        },
                    )
                {
                    view.edit(
                        "/pasteShortcut",
                        json!(if plain { "shiftInsert" } else { "ctrlV" }),
                    );
                }
            }
        });
        if !clipboard {
            ui.weak(view.t("common.comingSoon"));
        }
        if cfg!(target_os = "windows") {
            self.choice(
                ui,
                view,
                "/windowsInsertionMode",
                "settings.recording.windowsInsertionModeLabel",
                &[
                    ("tsf", "settings.recording.windowsInsertionModeTsf"),
                    (
                        "sendInput",
                        "settings.recording.windowsInsertionModeSendInput",
                    ),
                    ("paste", "settings.recording.windowsInsertionModePaste"),
                ],
            );
            if view.prefs()["windowsInsertionMode"] == "sendInput"
                || (view.prefs()["windowsInsertionMode"].is_null()
                    && view.prefs()["windowsSendInputInsertionOnly"] == true)
            {
                self.choice(
                    ui,
                    view,
                    "/windowsSendInputNewlineMode",
                    "settings.recording.windowsSendInputNewlineModeLabel",
                    &[
                        (
                            "enter",
                            "settings.recording.windowsSendInputNewlineModeEnter",
                        ),
                        (
                            "shiftEnter",
                            "settings.recording.windowsSendInputNewlineModeShiftEnter",
                        ),
                        ("crLf", "settings.recording.windowsSendInputNewlineModeCrLf"),
                    ],
                );
            }
            self.toggle(
                ui,
                view,
                "/allowNonTsfInsertionFallback",
                "settings.recording.allowNonTsfFallbackLabel",
                Some("settings.recording.allowNonTsfFallbackDesc"),
            );
        }
        if cfg!(target_os = "macos") && view.prefs()["streamingInsert"] == true {
            self.choice(
                ui,
                view,
                "/macosNewlineMode",
                "settings.recording.macosNewlineModeLabel",
                &[
                    ("auto", "settings.recording.macosNewlineModeAuto"),
                    (
                        "shiftReturn",
                        "settings.recording.macosNewlineModeShiftReturn",
                    ),
                    ("lineFeed", "settings.recording.macosNewlineModeLineFeed"),
                    ("return", "settings.recording.macosNewlineModeReturn"),
                ],
            );
        }
        self.toggle(
            ui,
            view,
            "/streamingInsert",
            "settings.advanced.streamingInsertLabel",
            Some("settings.advanced.streamingInsertDesc"),
        );
        ui.add_enabled_ui(view.prefs()["streamingInsert"] == true, |ui| {
            self.toggle(
                ui,
                view,
                "/streamingInsertSaveClipboard",
                "settings.advanced.streamingInsertSaveClipboardLabel",
                Some("settings.advanced.streamingInsertSaveClipboardHint"),
            );
        });
    }
}
