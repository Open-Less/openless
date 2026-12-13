use super::*;
use crate::{ui as design, View};
use egui::{Button, Ui};

pub(crate) fn models_available(view: &View<'_>) -> bool {
    models::supported(view)
        && match pipeline(view.prefs()) {
            "traditional" => true,
            "multimodal" => cfg!(windows) && view.prefs()["voiceActivationEnabled"] == true,
            _ => false,
        }
}

fn enabled(kind: usize, view: &View<'_>) -> bool {
    let mode = pipeline(view.prefs());
    match kind {
        0 | 1 => mode == "traditional",
        2 => mode == "multimodal",
        3 => mode == "deepseek",
        MODELS => models_available(view),
        CONNECTIONS => mode != "deepseek",
        _ => false,
    }
}

impl Services {
    pub(super) fn navigation(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let current = pipeline(view.prefs());
        if let Some(previous) = self.preparing_suite {
            if !view.busy("desktop_deepseek_save") {
                self.preparing_suite = None;
                if view.success("desktop_deepseek_save") > previous {
                    self.mode_save = Some(view.success("update_setting_fields"));
                    activate(view, "deepseek");
                }
            }
        }
        if !self.initialized || (!enabled(self.kind, view) && !self.pending()) {
            self.select(match current {
                "multimodal" => 2,
                "deepseek" => 3,
                _ => 1,
            });
        }
        let unlocked = !self.pending()
            && !view.busy("update_setting_fields")
            && !view.busy("create_channel")
            && !view.busy("desktop_deepseek_save");
        ui.add_space(12.0);
        ui.add_enabled_ui(unlocked, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(view.t("settings.providers.pipelineModeLabel"))
                    .on_hover_text(view.t("settings.providers.pipelineModeHint"));
                if ui.available_width() > 465.0 {
                    ui.add_space((ui.available_width() * 0.3).min(185.0));
                }
                design::segments(ui, |ui| {
                    for (mode, label) in [
                        ("traditional", "settings.providers.pipelineModeTraditional"),
                        ("multimodal", "settings.providers.pipelineModeMultimodal"),
                        ("deepseek", "settings.providers.pipelineModeDeepseek"),
                    ] {
                        let response = ui.selectable_label(
                            mode == current,
                            RichText::new(view.t(label)).size(13.0),
                        );
                        #[cfg(feature = "desktop-qa")]
                        crate::qa::button(ui.ctx(), view.t(label), &response);
                        if response.clicked() && current != mode {
                            if mode == "deepseek" {
                                self.preparing_suite = Some(view.success("desktop_deepseek_save"));
                                view.run(
                                    "desktop_deepseek_save",
                                    json!({"reuse":true}),
                                    &["desktop_deepseek_status", STATUS],
                                );
                            } else {
                                self.mode_save = Some(view.success("update_setting_fields"));
                                activate(view, mode);
                            }
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(view.t("settings.providers.pipelineIsolationNotice"))
                    .size(12.0)
                    .color(design::dim(ui)),
            );
            if current == "deepseek" {
                return;
            }
            if current == "traditional" {
                view.query(LLM, "list_channels", json!({"kind":"llm"}));
                view.query(ASR, "list_channels", json!({"kind":"asr"}));
            }
            ui.add_space(15.0);
            let tabs = [
                (1, "modal.serviceViews.llm"),
                (0, "modal.serviceViews.asr"),
                (2, "modal.serviceViews.omni"),
                (MODELS, "modal.serviceViews.models"),
                (CONNECTIONS, "modal.serviceViews.connections"),
            ];
            let tabs: Vec<_> = tabs
                .into_iter()
                .filter(|(kind, _)| {
                    *kind != MODELS || cfg!(target_os = "macos") || models::supported(view)
                })
                .collect();
            let columns = if ui.available_width() < 500.0 {
                3
            } else {
                tabs.len()
            };
            for row in tabs.chunks(columns) {
                ui.columns(columns, |cells| {
                    for (cell, &(kind, label)) in cells.iter_mut().zip(row) {
                        let active = enabled(kind, view);
                        let source = if kind == 0 { ASR } else { LLM };
                        let missing = active
                            && kind < 2
                            && view.data(source).is_array()
                            && !items(view.data(source)).iter().any(|channel| {
                                channel["enabled"] == true
                                    && !(kind == 0
                                        && cfg!(target_os = "macos")
                                        && matches!(
                                            string(channel, "providerType"),
                                            "local-qwen3-mlx"
                                                | "local-qwen3-c"
                                                | "local-whisper"
                                                | "apple-whisper"
                                        ))
                            });
                        let ink = if kind == self.kind {
                            cell.visuals().text_color()
                        } else {
                            design::secondary(cell)
                        };
                        let text = RichText::new(view.t(label))
                            .font(if kind == self.kind {
                                design::semibold(14.0)
                            } else {
                                design::medium(14.0)
                            })
                            .color(ink);
                        let width = cell.available_width();
                        let response = cell.add_enabled(
                            active,
                            Button::new(text)
                                .frame(false)
                                .wrap()
                                .min_size(egui::vec2(width, 40.0)),
                        );
                        #[cfg(feature = "desktop-qa")]
                        crate::qa::button(cell.ctx(), view.t(label), &response);
                        if response.clicked() && self.kind != kind {
                            self.select(kind);
                        }
                        if !active {
                            response
                                .on_disabled_hover_text(view.t("modal.serviceViews.unavailable"));
                        } else if missing {
                            let dot = response.rect.center_top()
                                + egui::vec2((width * 0.36).min(50.0), 2.0);
                            cell.painter().circle_filled(
                                dot,
                                3.5,
                                egui::Color32::from_rgb(248, 105, 112),
                            );
                            response.on_hover_text(view.t("modal.serviceViews.statusMissing"));
                        }
                    }
                });
            }
        });
    }
}
