use crate::{settings::Settings, View};
use egui::{Align, Layout, RichText, ScrollArea, Ui};
use serde_json::{json, Value};

const PROGRESS: &str = "get_desktop_onboarding_state";
const FINISH: &str = "set_desktop_onboarding_finished";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Step {
    #[default]
    Loading,
    Welcome,
    Microphone,
    Accessibility,
    Services,
    Shortcut,
    Tutorial,
    Finish,
    Done,
}

#[derive(Default)]
pub(crate) struct Guide {
    step: Step,
    deferred: bool,
    name: String,
}

fn shortcut(binding: &Value) -> String {
    binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" + ")
}

pub(crate) fn configured(status: &Value) -> bool {
    if status["pipelineMode"] == "multimodal" {
        status["omniConfigured"] == true
    } else {
        status["asrConfigured"]
            .as_bool()
            .unwrap_or(status["volcengineConfigured"] == true)
            && status["llmConfigured"]
                .as_bool()
                .unwrap_or(status["arkConfigured"] == true)
    }
}

impl Guide {
    pub(crate) fn active(&mut self, view: &mut View<'_>) -> bool {
        if view.success(FINISH) > 0 {
            self.step = Step::Done;
        }
        if self.step == Step::Loading {
            view.read(PROGRESS);
            view.read("get_credentials");
            if cfg!(target_os = "macos") {
                view.read("check_accessibility_permission");
                view.read("check_microphone_permission");
            } else if cfg!(windows) {
                view.read("get_hotkey_status");
            }
            if [
                PROGRESS,
                "get_credentials",
                "check_accessibility_permission",
                "check_microphone_permission",
                "get_hotkey_status",
            ]
            .iter()
            .any(|key| view.loading(key))
            {
                return true;
            }
            let finished = view.data(PROGRESS)["finished"] == true;
            let microphone = view.data("check_microphone_permission").as_str();
            self.step = if !finished && !configured(view.data("get_credentials")) {
                Step::Welcome
            } else if cfg!(windows) && view.data("get_hotkey_status")["state"] == "failed" {
                Step::Shortcut
            } else if cfg!(target_os = "macos")
                && !matches!(
                    view.data("check_accessibility_permission").as_str(),
                    Some("granted" | "notApplicable")
                )
            {
                Step::Accessibility
            } else if cfg!(target_os = "macos")
                && (matches!(microphone, Some("denied" | "restricted"))
                    || (!finished && microphone == Some("notDetermined")))
            {
                Step::Microphone
            } else {
                Step::Done
            };
        }
        self.step != Step::Done
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, settings: &mut Settings) {
        if self.step == Step::Loading {
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
            return;
        }
        let step = self.step;
        let steps = [
            Step::Welcome,
            Step::Microphone,
            Step::Accessibility,
            Step::Services,
            Step::Shortcut,
            Step::Tutorial,
            Step::Finish,
        ];
        let visible = |step: &Step| *step != Step::Accessibility || cfg!(target_os = "macos");
        let index = steps
            .iter()
            .position(|candidate| *candidate == step)
            .unwrap_or(0);
        let mut finish = None;
        ui.horizontal(|ui| {
            ui.strong("OpenLess");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !view.busy(FINISH),
                        egui::Button::new(view.t("desktopGuide.skipAll")).frame(false),
                    )
                    .clicked()
                {
                    finish = Some(true);
                }
            });
        });
        let (title, body) = match step {
            Step::Welcome => ("desktopGuide.title", "desktopGuide.intro"),
            Step::Microphone => (
                "desktopGuide.microphoneTitle",
                "desktopGuide.microphoneBody",
            ),
            Step::Accessibility => (
                "desktopGuide.accessibilityTitle",
                "desktopGuide.accessibilityBody",
            ),
            Step::Services => ("desktopGuide.modeTitle", "desktopGuide.modeBody"),
            Step::Shortcut => ("desktopGuide.shortcutTitle", "desktopGuide.shortcutBody"),
            Step::Tutorial => (
                "desktopGuide.tutorialShortcutTitle",
                "desktopGuide.tutorialShortcutBody",
            ),
            Step::Finish => (
                "desktopGuide.finishTitle",
                if self.deferred {
                    "desktopGuide.finishPending"
                } else {
                    "desktopGuide.finishBody"
                },
            ),
            Step::Loading | Step::Done => return,
        };
        let key = shortcut(&view.prefs()["dictationHotkey"]);
        let name = if self.name.trim().is_empty() {
            String::new()
        } else {
            format!(" {}", self.name.trim())
        };
        let heading = view
            .t(title)
            .replace("{{name}}", &name)
            .replace("{{key}}", &key);
        let height = (ui.available_height() - 64.0).max(100.0);
        ScrollArea::vertical()
            .id_salt(("onboarding", index))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(680.0_f32.min(ui.available_width()));
                    ui.add_space(18.0);
                    ui.label(RichText::new(heading).size(26.0).strong());
                    ui.weak(view.t(body));
                    ui.add_space(20.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| match step {
                        Step::Welcome => {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.name)
                                    .char_limit(80)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(view.t("desktopGuide.name")),
                            );
                            settings.interface(ui, view);
                        }
                        Step::Microphone => Settings::permission(
                            ui,
                            view,
                            "onboarding.micTitle",
                            "check_microphone_permission",
                            "request_microphone_permission",
                            "microphone",
                        ),
                        Step::Accessibility => Settings::permission(
                            ui,
                            view,
                            "onboarding.accessibilityTitle",
                            "check_accessibility_permission",
                            "request_accessibility_permission",
                            "accessibility",
                        ),
                        Step::Services => settings.services.show(ui, view),
                        Step::Shortcut => settings.shortcuts(ui, view),
                        Step::Tutorial => {
                            ui.heading(view.t("desktopGuide.tutorialAdvancedTitle"));
                            let selection = shortcut(&view.prefs()["selectionPolishHotkey"]);
                            if !selection.is_empty() {
                                ui.label(
                                    view.t("desktopGuide.tutorialAdvancedSelection")
                                        .replace("{{key}}", &selection),
                                );
                            }
                            ui.label(
                                view.t("desktopGuide.tutorialAdvancedAutoStyle")
                                    .replace("{{path}}", view.t("appStyles.title")),
                            );
                            ui.add_space(16.0);
                            ui.heading(view.t("desktopGuide.tutorialMaterialsTitle"));
                            ui.label(view.t("desktopGuide.tutorialMaterialsBody"));
                            ui.label(
                                view.t("desktopGuide.tutorialMaterialsContinuous")
                                    .replace("{{key}}", &key),
                            );
                        }
                        _ => {}
                    });
                });
            });
        ui.horizontal_wrapped(|ui| {
            if let Some(previous) = steps[..index].iter().rev().copied().find(visible) {
                if ui.button(view.t("desktopGuide.back")).clicked() {
                    self.step = previous;
                }
            }
            let ready = match step {
                Step::Microphone => matches!(
                    view.data("check_microphone_permission").as_str(),
                    Some("granted" | "notApplicable")
                ),
                Step::Accessibility => matches!(
                    view.data("check_accessibility_permission").as_str(),
                    Some("granted" | "notApplicable")
                ),
                Step::Services => configured(view.data("get_credentials")),
                _ => true,
            };
            let next_label = match step {
                Step::Welcome => "desktopGuide.start",
                Step::Finish => "desktopGuide.enter",
                _ if !ready => "desktopGuide.later",
                _ => "desktopGuide.next",
            };
            let busy = view.busy(FINISH)
                || view.busy("set_credential")
                || view.busy("update_setting_fields")
                || view.busy("set_dictation_hotkey");
            if ui
                .add_enabled(!busy, egui::Button::new(view.t(next_label)).selected(true))
                .clicked()
            {
                self.deferred |= !ready;
                if let Some(next) = steps[index + 1..].iter().copied().find(visible) {
                    self.step = next;
                } else {
                    finish = Some(false);
                }
            }
        });
        if let Some(skipped) = finish {
            view.run(
                FINISH,
                json!({"finished":true, "skipped":skipped}),
                &[PROGRESS],
            );
        }
        if self.step != step || finish.is_some() {
            settings.close();
            ui.ctx().request_repaint();
        }
    }
}
