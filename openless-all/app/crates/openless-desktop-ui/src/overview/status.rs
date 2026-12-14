use super::*;

impl Overview {
    pub(super) fn service_status(ui: &mut egui::Ui, view: &mut View<'_>) {
        let credentials = view.data("get_credentials");
        if !credentials.is_object() {
            if view.loading("get_credentials") {
                ui.label(
                    RichText::new(Self::text(view, "overview.statusLoading"))
                        .size(13.0)
                        .weak(),
                );
            } else if ui
                .button(Self::text(view, "emptyStates.tryAgain"))
                .on_hover_text(Self::text(view, "overview.credentialsLoadError"))
                .clicked()
            {
                view.actions.invalidate.push("get_credentials");
                ui.ctx().request_repaint();
            }
            return;
        }
        let multimodal = Self::field(credentials, "pipelineMode", "pipeline_mode")
            .and_then(Value::as_str)
            == Some("multimodal");
        let providers = if multimodal {
            vec![(
                "sparkle",
                "overview.omniKind",
                "overview.serviceHint.omni",
                "omniConfigured",
                "omni_configured",
                "omniConfigured",
            )]
        } else {
            vec![
                (
                    "mic",
                    "overview.asrKind",
                    "overview.serviceHint.asr",
                    "asrConfigured",
                    "asr_configured",
                    "volcengineConfigured",
                ),
                (
                    "text",
                    "overview.llmKind",
                    "overview.serviceHint.llm",
                    "llmConfigured",
                    "llm_configured",
                    "arkConfigured",
                ),
            ]
        };
        for (icon, label, hint, camel, snake, fallback) in providers.into_iter().rev() {
            let configured = Self::field(credentials, camel, snake)
                .or_else(|| credentials.get(fallback))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let color = if configured {
                if ui.visuals().dark_mode {
                    egui::Color32::from_rgb(74, 222, 128)
                } else {
                    egui::Color32::from_rgb(22, 163, 74)
                }
            } else {
                ui.visuals().warn_fg_color
            };
            let response = ui.add(
                egui::Button::new("")
                    .min_size(Vec2::splat(28.0))
                    .frame(false),
            );
            crate::icons::paint(ui, icon, response.rect.center(), 16.0, color);
            ui.painter()
                .circle_filled(response.rect.center() + egui::vec2(8.0, -8.0), 3.0, color);
            let tooltip = format!(
                "{} · {}\n{}",
                Self::text(view, label),
                Self::text(
                    view,
                    if configured {
                        "overview.statusConfigured"
                    } else {
                        "overview.statusNotConfigured"
                    }
                ),
                Self::text(view, hint)
            );
            if response.on_hover_text(tooltip).clicked() {
                view.actions.service = Some(match icon {
                    "mic" => 0,
                    "text" => 1,
                    _ => 2,
                });
                view.navigate(Page::Settings);
            }
        }
    }
}
