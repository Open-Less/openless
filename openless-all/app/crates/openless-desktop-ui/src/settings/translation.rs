use serde_json::{json, Value};

use super::{controls::card, Settings};

fn native_name(value: &str, catalog: &[Value]) -> String {
    let value = value.trim();
    catalog
        .iter()
        .find(|language| {
            language["nativeName"].as_str() == Some(value)
                || language["code"]
                    .as_str()
                    .is_some_and(|code| code.eq_ignore_ascii_case(value))
                || language["aliases"].as_array().is_some_and(|aliases| {
                    aliases.iter().any(|alias| {
                        alias
                            .as_str()
                            .is_some_and(|alias| alias.eq_ignore_ascii_case(value))
                    })
                })
        })
        .and_then(|language| language["nativeName"].as_str())
        .unwrap_or(value)
        .to_owned()
}

// Keep native names as preference values, even on systems missing a script.
fn language_label(ui: &egui::Ui, native: &str, code: &str, locale: &str) -> egui::RichText {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let label = ui.fonts_mut(|fonts| {
        if native.is_ascii() || fonts.has_glyphs(&font, native) {
            return native;
        }
        let (simplified, traditional, english) = match code {
            "ar" => ("阿拉伯语", "阿拉伯語", "Arabic"),
            "th" => ("泰语", "泰語", "Thai"),
            "hi" => ("印地语", "印地語", "Hindi"),
            "he" => ("希伯来语", "希伯來語", "Hebrew"),
            "bn" => ("孟加拉语", "孟加拉語", "Bengali"),
            "ta" => ("泰米尔语", "坦米爾語", "Tamil"),
            "te" => ("泰卢固语", "泰盧固語", "Telugu"),
            "ur" => ("乌尔都语", "烏爾都語", "Urdu"),
            "fa" => ("波斯语", "波斯語", "Persian"),
            _ => return code,
        };
        match locale {
            "zh-CN" if fonts.has_glyphs(&font, simplified) => simplified,
            "zh-TW" if fonts.has_glyphs(&font, traditional) => traditional,
            _ => english,
        }
    });
    egui::RichText::new(label).font(font)
}

fn shortcut(binding: &Value) -> String {
    let mut parts: Vec<&str> = binding["modifiers"]
        .as_array()
        .map(|modifiers| modifiers.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if let Some(primary) = binding["primary"].as_str() {
        parts.push(primary);
    }
    parts.join("+")
}

impl Settings {
    pub(crate) fn translation(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        egui::ScrollArea::vertical()
            .id_salt("translation-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading(view.t("translation.title"));
                ui.label(view.t("translation.desc"));
                ui.add_space(12.0);
                if !view.prefs().is_object() {
                    ui.spinner();
                    ui.label(view.t("common.loading"));
                    return;
                }
                static CATALOG: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
                let catalog = CATALOG.get_or_init(|| {
                    serde_json::from_str(include_str!("../../../../contract/language-catalog.json"))
                        .expect("bundled language catalog")
                });
                let working: Vec<String> = view.prefs()["workingLanguages"]
                    .as_array()
                    .map(|languages| {
                        languages
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let target = view.prefs()["translationTargetLanguage"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let translation_shortcut = shortcut(&view.prefs()["translationHotkey"]);
                let recording_shortcut = shortcut(&view.prefs()["dictationHotkey"]);
                let mut languages: Vec<_> = catalog
                    .iter()
                    .filter_map(|language| {
                        let name = language["nativeName"].as_str()?;
                        Some((name, Some(language)))
                    })
                    .collect();
                for existing in working.iter().chain(std::iter::once(&target)) {
                    let name = existing.trim();
                    if !name.is_empty()
                        && name == native_name(name, catalog)
                        && !languages.iter().any(|(known, _)| *known == name)
                    {
                        languages.push((name, None));
                    }
                }
                let selected_name = native_name(&target, catalog);
                let working_names: Vec<_> = working
                    .iter()
                    .map(|value| native_name(value, catalog))
                    .collect();
                let languages: Vec<_> = languages.into_iter().map(|(name, definition)| {
                    let code = definition.and_then(|entry| entry["code"].as_str()).unwrap_or(name);
                    (name, definition, language_label(ui, name, code, view.locale))
                }).collect();
                ui.add(
                    egui::TextEdit::singleline(&mut self.language_query)
                        .desired_width(ui.available_width().min(360.0))
                        .hint_text(view.t("translation.searchLanguages")),
                );
                ui.small(
                    view.t("translation.selectedLanguages")
                        .replace("{{count}}", &working.len().to_string()),
                );
                ui.add_space(8.0);
                card(ui, view.t("translation.working.title"), |ui| {
                    ui.small(view.t("translation.working.desc"));
                    let query = self.language_query.trim().to_lowercase();
                    let mut matches = 0;
                    ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for &(language, definition, ref label) in &languages {
                                if !query.is_empty()
                                    && !label.text().to_lowercase().contains(&query)
                                    && !language.to_lowercase().contains(&query)
                                    && !definition.is_some_and(|entry| {
                                        entry.to_string().to_lowercase().contains(&query)
                                    })
                                {
                                    continue;
                                }
                                matches += 1;
                                let checked = working_names.iter().any(|name| name == language);
                                if ui.selectable_label(checked, label.clone()).clicked() {
                                    let mut next = working.clone();
                                    if checked {
                                        next.retain(|value| {
                                            native_name(value, catalog) != language
                                        });
                                    } else {
                                        next.push(language.to_owned());
                                    }
                                    view.edit("/workingLanguages", json!(next));
                                }
                            }
                        });
                    });
                    if matches == 0 {
                        ui.label(view.t("translation.noMatchingLanguages"));
                    }
                    ui.small(view.t("translation.languageSupportHint"));
                });
                card(ui, view.t("translation.target.title"), |ui| {
                    let redundant = working.len() == 1 && working[0].trim() == target.trim();
                    let enabled = !target.trim().is_empty() && !redundant;
                    ui.small(view.t(if enabled {
                        "translation.statusEnabled"
                    } else {
                        "translation.statusDisabled"
                    }));
                    let disabled = view
                        .t("translation.target.disabled")
                        .replace("{{shortcut}}", &translation_shortcut);
                    let mut selected = target.clone();
                    ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                        let selected_label = languages.iter()
                            .find(|(name, _, _)| *name == selected_name)
                            .map(|(_, _, label)| label.clone())
                            .unwrap_or_else(|| egui::RichText::new(&disabled));
                        egui::ComboBox::from_id_salt("translation-target")
                            .width(ui.available_width().min(360.0))
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selected, String::new(), &disabled);
                                for &(language, _, ref label) in &languages {
                                    ui.selectable_value(&mut selected, language.to_owned(), label.clone());
                                }
                            });
                    });
                    if selected != target {
                        view.edit("/translationTargetLanguage", selected.into());
                    }
                    if redundant && !target.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                view.t("translation.target.sameAsWorking")
                                    .replace("{{shortcut}}", &translation_shortcut),
                            )
                            .color(ui.visuals().warn_fg_color),
                        );
                    }
                    ui.separator();
                    ui.label(view.t("translation.style.title"));
                    ui.small(view.t("translation.style.desc"));
                    view.read("list_style_packs");
                    let packs = view.data("list_style_packs");
                    let active_id = view.prefs()["activeStylePackId"].as_str();
                    let active = packs.as_array().and_then(|packs| {
                        packs
                            .iter()
                            .find(|pack| pack["active"] == true && pack["enabled"] == true)
                            .or_else(|| {
                                packs.iter().find(|pack| {
                                    pack["id"].as_str() == active_id && pack["enabled"] == true
                                })
                            })
                    });
                    if let Some(name) = active.and_then(|pack| pack["name"].as_str()) {
                        ui.label(name);
                    } else {
                        ui.label(view.t(if view.loading("list_style_packs") {
                            "common.loading"
                        } else {
                            "translation.style.unavailable"
                        }));
                    }
                });
                card(ui, view.t("translation.howto.title"), |ui| {
                    for (index, key) in [
                        "translation.howto.step1",
                        "translation.howto.step2",
                        "translation.howto.step3",
                        "translation.howto.step4",
                        "translation.howto.step5",
                    ]
                    .iter()
                    .enumerate()
                    {
                        let text = view
                            .t(key)
                            .replace("{{trigger}}", &recording_shortcut)
                            .replace("{{shortcut}}", &translation_shortcut);
                        ui.label(format!("{}. {}", index + 1, text));
                    }
                });
            });
    }
}
