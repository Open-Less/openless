use crate::{ui as design, View};
use serde_json::json;

const READ: &str = "get_search_settings";
const SAVE: &str = "save_search_settings";

#[derive(Default)]
pub(super) struct Search {
    provider: String,
    value: String,
    revision: u64,
    saved: Option<u64>,
}

impl Search {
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
        if self.revision != view.revision(READ) {
            self.provider = source["provider"].as_str().unwrap_or("free").to_owned();
            self.revision = view.revision(READ);
            self.value.clear();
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
                            self.value.clear();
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
                ui.add(
                    egui::TextEdit::singleline(&mut self.value)
                        .password(key)
                        .hint_text(hint)
                        .desired_width(320.0),
                );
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
                self.value.clear();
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
