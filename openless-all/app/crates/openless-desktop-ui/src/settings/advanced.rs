use crate::{ui as design, View};
use serde_json::json;

const READ: &str = "get_search_settings";
const SAVE: &str = "save_search_settings";
const MODELS: &str = "experimental_asr_status";
const ENABLE: &str = "experimental_asr_set_enabled";
const REMOVE: &str = "experimental_asr_delete";
const REFRESH: &[&str] = &[MODELS, "list_channels", "get_credentials"];

pub(super) fn models(ui: &mut egui::Ui, view: &mut View<'_>) -> bool {
    view.read(MODELS);
    let Some(models) = view.data(MODELS).as_array() else {
        if view.loading(MODELS) {
            ui.spinner();
        } else if ui.button(view.t("common.retry")).clicked() {
            view.actions.invalidate.push(MODELS);
        }
        return false;
    };
    let mut jump = false;
    let mut active = false;
    let busy = view.busy(ENABLE) || view.busy(REMOVE);
    for model in models {
        let (name, description) = match model["model"].as_str() {
            Some("text-stream") => ("TextStream", "experimentalAsr.textStreamDescription"),
            Some("sense-voice") => ("SenseVoice Small", "experimentalAsr.senseVoiceDescription"),
            Some("embedding-gemma") => ("Embedding Gemma", "experimentalAsr.gemmaDescription"),
            _ => continue,
        };
        let phase = model["phase"].as_str().unwrap_or_default();
        active |= matches!(phase, "preparing" | "downloading" | "removing");
        let status = match phase {
            "preparing" => "experimentalAsr.phases.preparing",
            "downloading" => "experimentalAsr.phases.downloading",
            "ready" => "experimentalAsr.phases.ready",
            "removing" => "experimentalAsr.phases.removing",
            "failed" => "experimentalAsr.phases.failed",
            _ => "experimentalAsr.phases.disabled",
        };
        ui.push_id(name, |ui| {
            design::panel(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut enabled = model["enabled"] == true;
                let available = model["available"] == true;
                let changed = ui
                    .add_enabled_ui(
                        !busy && phase != "removing" && (available || enabled),
                        |ui| design::toggle(ui, name, Some(view.t(description)), &mut enabled),
                    )
                    .inner;
                if changed {
                    view.run(
                        ENABLE,
                        json!({"model":model["model"],"enabled":enabled}),
                        REFRESH,
                    );
                }
                if !available {
                    ui.weak(view.t(match model["unavailableReason"].as_str() {
                        Some("appleSiliconMac14Required") => {
                            "experimentalAsr.appleSiliconMac14Required"
                        }
                        Some("appleSiliconMac15Required") => {
                            "experimentalAsr.appleSiliconMac15Required"
                        }
                        _ => "experimentalAsr.desktopRuntimeRequired",
                    }));
                }
                let bytes = model["downloadedBytes"].as_u64().unwrap_or_default();
                let total = model["totalBytes"].as_u64().unwrap_or_default().max(1);
                if phase == "downloading" {
                    ui.add(
                        egui::ProgressBar::new((bytes as f32 / total as f32).min(1.0))
                            .show_percentage(),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    ui.weak(view.t(status));
                    if phase == "failed"
                        && ui
                            .add_enabled(
                                !busy && available,
                                egui::Button::new(view.t("experimentalAsr.retry")),
                            )
                            .clicked()
                    {
                        view.run(
                            ENABLE,
                            json!({"model":model["model"],"enabled":true}),
                            REFRESH,
                        );
                    }
                    if phase == "ready"
                        && ui.button(view.t("experimentalAsr.openChannels")).clicked()
                    {
                        view.run(
                            "experimental_asr_acknowledge",
                            json!({"model":model["model"]}),
                            &[MODELS],
                        );
                        jump = true;
                    }
                    if !enabled
                        && bytes > 0
                        && ui
                            .add_enabled(
                                !busy && phase != "removing",
                                egui::Button::new(view.t("common.delete")),
                            )
                            .clicked()
                    {
                        view.confirm(
                            format!("{} · {name}", view.t("common.delete")),
                            REMOVE,
                            json!({"model":model["model"]}),
                            REFRESH,
                        );
                    }
                });
            });
        });
    }
    ui.weak(view.t("experimentalAsr.memoryHint"));
    ui.weak(view.t("experimentalAsr.deleteHint"));
    if active && !view.loading(MODELS) {
        let timer = ui.scope_id().with("model-refresh");
        let now = ui.ctx().time();
        let next = ui
            .ctx()
            .data(|data| data.get_temp::<f64>(timer))
            .unwrap_or_default();
        if now >= next {
            ui.ctx().data_mut(|data| data.insert_temp(timer, now + 1.0));
            view.actions.invalidate.push(MODELS);
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after_secs((next - now) as f32);
        }
    }
    jump
}

#[derive(Default)]
pub(super) struct Search {
    provider: String,
    value: String,
    revision: u64,
    saved: Option<u64>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Search {
    fn wipe(&mut self) {
        let mut bytes = std::mem::take(&mut self.value).into_bytes();
        bytes.fill(0);
        std::hint::black_box(bytes);
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, view: &mut View<'_>) {
        view.read(READ);
        let source = view.data(READ);
        if !source.is_object() {
            if view.loading(READ) {
                ui.spinner();
            } else if ui.button(view.t("common.retry")).clicked() {
                view.actions.invalidate.push(READ);
            }
            return;
        }
        let committed = self.saved.is_some_and(|before| view.success(SAVE) > before);
        if self.revision != view.revision(READ) && (committed || self.value.is_empty()) {
            self.provider = source["provider"].as_str().unwrap_or("free").to_owned();
            self.revision = view.revision(READ);
            self.wipe();
        }
        let chinese = view.locale.starts_with("zh");
        let names = [
            (
                "free",
                if chinese {
                    "免费聚合搜索"
                } else {
                    "Free Aggregated Search"
                },
            ),
            (
                "hybrid",
                if chinese {
                    "免费聚合搜索 + DeepSeek Web Search"
                } else {
                    "Free Aggregated Search + DeepSeek Web Search"
                },
            ),
            ("free_serp", "FreeSerp"),
            ("bing", "Bing (RSS)"),
            ("tavily", "Tavily"),
            ("brave", "Brave Search"),
            ("searxng", "SearXNG"),
            ("off", if chinese { "关闭" } else { "Off" }),
        ];
        design::panel(ui).show(ui, |ui| {
            if view.busy(SAVE) || view.loading(READ) {
                ui.disable();
            }
            ui.set_width(ui.available_width());
            ui.label(if chinese {
                "搜索服务"
            } else {
                "Search provider"
            });
            let chosen = names
                .iter()
                .find(|(key, _)| *key == self.provider)
                .map_or("—", |choice| choice.1);
            egui::ComboBox::from_id_salt("web-search")
                .selected_text(chosen)
                .show_ui(ui, |ui| {
                    for (key, label) in names {
                        if ui
                            .selectable_value(&mut self.provider, key.into(), label)
                            .changed()
                        {
                            self.wipe();
                            self.saved = None;
                        }
                    }
                });
            let key = matches!(self.provider.as_str(), "hybrid" | "brave" | "tavily");
            let url = self.provider == "searxng";
            let configured = source["configured"][self.provider.as_str()] == true;
            if key || url {
                ui.label(if url {
                    "SearXNG URL"
                } else {
                    view.t("settings.providers.apiKeyLabel")
                });
                let hint = if configured {
                    "••••••••"
                } else if url {
                    "https://search.example.com/search"
                } else {
                    ""
                };
                let mut field = egui::TextEdit::singleline(&mut self.value)
                    .password(key)
                    .hint_text(hint)
                    .desired_width(320.0)
                    .show(ui);
                field.state.clear_undoer();
                field.state.store(ui.ctx(), field.response.id);
                if field.response.changed() {
                    self.saved = None;
                }
            }
            let draft = self.value.trim();
            let valid = if draft.is_empty() {
                (!key && !url) || configured
            } else {
                !url || draft.starts_with("https://") || draft.starts_with("http://")
            };
            let changed = self.provider != source["provider"] || !draft.is_empty();
            if ui
                .add_enabled(
                    changed && valid && !view.busy(SAVE),
                    egui::Button::new(view.t("style.pack.save")),
                )
                .clicked()
            {
                let mut update = json!({"provider":self.provider});
                if !draft.is_empty() {
                    update[if url { "endpoint" } else { "apiKey" }] = json!(draft);
                }
                self.saved = Some(view.success(SAVE));
                view.run(SAVE, update, &[READ]);
            }
            if !changed
                && self
                    .saved
                    .is_some_and(|previous| view.success(SAVE) > previous)
            {
                ui.weak(view.t("common.saved"));
            }
        });
    }
}
