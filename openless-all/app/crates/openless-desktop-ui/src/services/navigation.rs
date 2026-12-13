use super::*;
use crate::{ui as design, View};
use egui::{vec2, Color32, Sense, Ui};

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
        let transition_id = ui.make_persistent_id("service-subpage");
        let now = ui.ctx().time();
        let mut transition = ui
            .ctx()
            .data(|data| data.get_temp::<(usize, f64)>(transition_id));
        if transition.is_some_and(|(target, _)| !enabled(target, view) || self.pending()) {
            transition = None;
        }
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
        ui.add_space(4.0);
        ui.add_enabled_ui(unlocked, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let modes = [
                ("traditional", "settings.providers.pipelineModeTraditional"),
                ("multimodal", "settings.providers.pipelineModeMultimodal"),
                ("deepseek", "settings.providers.pipelineModeDeepseek"),
            ];
            let width = ui.available_width();
            let label_width = (width * 0.34).clamp(190.0, 280.0);
            let labels_width = modes
                .iter()
                .map(|(_, key)| {
                    ui.painter()
                        .layout_no_wrap(
                            view.t(key).to_owned(),
                            design::medium(12.0),
                            Color32::WHITE,
                        )
                        .size()
                        .x
                })
                .sum::<f32>();
            let compact = width - label_width - 16.0 < labels_width + 64.0;
            let available = if compact {
                width
            } else {
                width - label_width - 16.0
            };
            let line = ui.available_rect_before_wrap().left_top();
            ui.painter()
                .line_segment([line, line + vec2(width, 0.0)], ui.visuals().window_stroke);
            ui.add_space(5.0);
            let layout = if compact {
                egui::Layout::top_down(egui::Align::Min)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            ui.allocate_ui_with_layout(vec2(width, 34.0), layout, |ui| {
                ui.spacing_mut().item_spacing = vec2(16.0, 4.0);
                let column = if compact { width } else { label_width };
                ui.allocate_ui_with_layout(
                    vec2(column, 34.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(column);
                        let label = ui.add(
                            egui::Label::new(
                                RichText::new(view.t("settings.providers.pipelineModeLabel"))
                                    .font(design::medium(13.0)),
                            )
                            .wrap(),
                        );
                        let mut x = label.rect.left();
                        while x + 1.5 < label.rect.right() {
                            ui.painter().hline(
                                x..=x + 1.5,
                                label.rect.bottom() + 2.0,
                                egui::Stroke::new(0.8, design::dim(ui)),
                            );
                            x += 3.5;
                        }
                        label.on_hover_text(view.t("settings.providers.pipelineModeHint"));
                    },
                );
                design::segments(ui, |ui| {
                    if !compact && available >= labels_width + 88.0 {
                        ui.spacing_mut().button_padding.x = 12.0;
                    }
                    for (mode, label) in modes {
                        let response = design::segment(ui, mode == current, view.t(label));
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
            ui.add_space(11.0);
            ui.label(
                RichText::new(view.t("settings.providers.pipelineIsolationNotice"))
                    .size(11.0)
                    .line_height(Some(16.5))
                    .color(Color32::from_rgb(113, 113, 122)),
            );
            if current == "deepseek" {
                return;
            }
            if current == "traditional" {
                view.query(LLM, "list_channels", json!({"kind":"llm"}));
                view.query(ASR, "list_channels", json!({"kind":"asr"}));
            }
            ui.add_space(14.0);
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
            let columns = if width < 380.0 {
                2
            } else if width < 500.0 {
                3
            } else {
                tabs.len()
            };
            let selected = transition.map_or(self.kind, |(kind, _)| kind);
            ui.spacing_mut().item_spacing.x = 4.0;
            let cell_width = ((width - 4.0 * (columns - 1) as f32) / columns as f32).max(1.0);
            for row in tabs.chunks(columns) {
                let labels: Vec<_> = row
                    .iter()
                    .map(|&(kind, key)| {
                        let font = if kind == selected {
                            design::semibold(13.0)
                        } else {
                            design::medium(13.0)
                        };
                        ui.painter().layout(
                            view.t(key).to_owned(),
                            font,
                            Color32::PLACEHOLDER,
                            (cell_width - 16.0).max(1.0),
                        )
                    })
                    .collect();
                let height = labels
                    .iter()
                    .map(|label| label.size().y + 24.0)
                    .fold(48.0, f32::max);
                ui.horizontal(|ui| {
                    for (&(kind, key), galley) in row.iter().zip(labels) {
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
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(cell_width, height),
                            if active {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                active && unlocked,
                                kind == selected,
                                view.t(key),
                            )
                        });
                        #[cfg(feature = "desktop-qa")]
                        if active {
                            crate::qa::button(ui.ctx(), view.t(key), &response);
                        }
                        let ink = if !active {
                            let disabled = if ui.visuals().dark_mode {
                                Color32::from_rgb(74, 74, 82)
                            } else {
                                Color32::from_rgb(180, 180, 187)
                            };
                            ui.visuals().panel_fill.lerp_to_gamma(disabled, 0.42)
                        } else if kind == selected || response.hovered() {
                            ui.visuals().text_color()
                        } else {
                            design::dim(ui)
                        };
                        let pos = rect.center_bottom()
                            - vec2(galley.size().x * 0.5, galley.size().y + 8.0);
                        ui.painter().galley(pos, galley, ink);
                        if response.has_focus() && !response.hovered() {
                            ui.painter().rect_stroke(
                                rect.shrink(2.0),
                                10,
                                egui::Stroke::new(1.0, ui.visuals().hyperlink_color),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.clicked() && active && kind != selected {
                            transition = (self.kind != kind).then_some((kind, now));
                        }
                        if !active {
                            response.on_hover_text(view.t("modal.serviceViews.unavailable"));
                        } else if missing {
                            let color = if ui.visuals().dark_mode {
                                Color32::from_rgb(248, 113, 113)
                            } else {
                                Color32::from_rgb(220, 38, 38)
                            };
                            ui.painter().circle_filled(
                                rect.right_top() + vec2(-13.0, 9.0),
                                3.0,
                                color,
                            );
                            response.on_hover_text(view.t("modal.serviceViews.statusMissing"));
                        }
                    }
                });
            }
        });
        if let Some((target, start)) = transition {
            let elapsed = ((now - start) / 0.035) as f32;
            if elapsed >= 1.0 || ui.style().animation_time == 0.0 {
                if self.kind != target {
                    self.select(target);
                }
            }
            if elapsed >= 2.0 || ui.style().animation_time == 0.0 {
                transition = None;
            } else {
                ui.ctx().request_repaint();
                let alpha = if elapsed < 1.0 {
                    ui.disable();
                    1.0 - crate::motion::bezier(elapsed, [0.32, 0.0, 0.67, 0.0])
                } else {
                    crate::motion::bezier(elapsed - 1.0, [0.2, 1.32, 0.36, 1.0])
                };
                ui.multiply_opacity(alpha.clamp(0.0, 1.0));
            }
        }
        ui.ctx().data_mut(|data| {
            if let Some(value) = transition {
                data.insert_temp(transition_id, value);
            } else {
                data.remove::<(usize, f64)>(transition_id);
            }
        });
    }
}
