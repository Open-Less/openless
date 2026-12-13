use super::{items, string, ASR, STATUS};
use crate::{ui as design, View};
use egui::Ui;
use serde_json::{json, Value};

const CATALOG: &str = "desktop_model_catalog";
const SHERPA: &str = "models.sherpa";
const FOUNDRY: &str = "models.foundry";
const REFRESH: &[&str] = &[SHERPA, FOUNDRY, ASR, STATUS, "get_settings_snapshot"];
const DOWNLOAD: &str = "desktop_model_download";
const CANCEL: &str = "desktop_model_cancel";
const ACTION: &str = "desktop_model_action";

pub(super) fn supported(view: &View<'_>) -> bool {
    !cfg!(target_os = "macos") && view.data("get_platform_capabilities")["supportsLocalAsr"] == true
}

#[derive(Default)]
pub(super) struct Models {
    foundry: bool,
    downloading: Option<(bool, String)>,
    refresh_at: f64,
    sequence: u64,
    progress: Value,
    progress_revision: u64,
    poll: u64,
}

fn runtime(foundry: bool) -> &'static str {
    if foundry {
        "foundry"
    } else {
        "sherpa_onnx"
    }
}
fn key(foundry: bool) -> &'static str {
    if foundry {
        FOUNDRY
    } else {
        SHERPA
    }
}

struct Catalog<'a> {
    rows: &'a Value,
    status: &'a Value,
    mirror: &'a str,
    root: &'a str,
}

fn catalog<'a>(view: &mut View<'a>, foundry: bool) -> Catalog<'a> {
    view.query(key(foundry), CATALOG, json!({"runtime":runtime(foundry)}));
    let data = view.data(key(foundry));
    Catalog {
        rows: &data["models"],
        status: &data["status"],
        mirror: string(data, "mirror"),
        root: string(data, "root"),
    }
}

fn action_args(foundry: bool, action: &str, alias: &str) -> Value {
    json!({"runtime":runtime(foundry),"action":action,"modelAlias":alias})
}

impl Models {
    fn busy(&self, view: &View<'_>) -> bool {
        view.busy(DOWNLOAD) || view.busy(CANCEL) || view.busy(ACTION)
    }

    fn run(&mut self, view: &mut View<'_>, action: &str, alias: &str, options: Value) {
        let mut args = action_args(self.foundry, action, alias);
        if let (Some(target), Value::Object(fields)) = (args.as_object_mut(), options) {
            target.extend(fields);
        }
        view.run(ACTION, args, REFRESH);
    }

    pub(super) fn picker(&mut self, ui: &mut Ui, view: &mut View<'_>, foundry: bool) -> bool {
        self.foundry = foundry;
        let data = catalog(view, foundry);
        let active = string(data.status, "activeModel");
        let installed: Vec<_> = items(data.rows)
            .iter()
            .filter(|row| row["cached"] == true)
            .collect();
        design::panel(ui)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(view.t("localAsr.modelSelectTitle"));
                if view.loading(key(foundry)) {
                    ui.spinner();
                } else if installed.is_empty() {
                    ui.weak(view.t("localAsr.modelSelectEmpty"));
                } else {
                    let selected = installed
                        .iter()
                        .find(|row| row["alias"] == active)
                        .map_or(view.t("localAsr.modelSelectPlaceholder"), |row| {
                            string(row, "displayName")
                        });
                    ui.add_enabled_ui(!self.busy(view) && data.status["available"] == true, |ui| {
                        egui::ComboBox::from_id_salt("installed-asr-model")
                            .width(ui.available_width())
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for row in installed {
                                    let alias = string(row, "alias");
                                    if ui
                                        .selectable_label(
                                            alias == active,
                                            string(row, "displayName"),
                                        )
                                        .clicked()
                                        && alias != active
                                    {
                                        self.run(view, "select", alias, Value::Null);
                                    }
                                }
                            });
                    });
                }
                ui.button(view.t("settings.providers.localAsrManage"))
                    .clicked()
            })
            .inner
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        ui.add_space(10.0);
        ui.strong(view.t("settings.advanced.localAsrTitle"));
        ui.weak(view.t("settings.advanced.localAsrWarningShort"));
        let mut fallback = view.prefs()["localAsrFallbackEnabled"] == true;
        if ui
            .add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                design::toggle(
                    ui,
                    view.t("settings.advanced.localAsrFallbackLabel"),
                    Some(view.t("settings.advanced.localAsrFallbackDesc")),
                    &mut fallback,
                )
            })
            .inner
        {
            view.edit("/localAsrFallbackEnabled", json!(fallback));
        }
        if cfg!(windows) {
            design::segments(ui, |ui| {
                design::segment_value(ui, &mut self.foundry, false, "sherpa-onnx");
                design::segment_value(ui, &mut self.foundry, true, "Foundry Local Whisper");
            });
        }
        if !view.busy(DOWNLOAD) && self.downloading.take().is_some() {
            view.actions.invalidate.extend([SHERPA, FOUNDRY]);
            ui.ctx().request_repaint();
        }
        if let Some((foundry, alias)) = &self.downloading {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(format!("{} · {alias}", view.t("localAsr.downloading")));
                if ui
                    .add_enabled(
                        !view.busy(CANCEL),
                        egui::Button::new(view.t("localAsr.cancelDownload")),
                    )
                    .clicked()
                {
                    view.run(
                        CANCEL,
                        json!({"runtime":runtime(*foundry),"modelAlias":alias}),
                        REFRESH,
                    );
                }
            });
            if cfg!(windows) {
                const PROGRESS: &str = "models.progress";
                if view.revision(PROGRESS) != self.progress_revision {
                    self.progress_revision = view.revision(PROGRESS);
                    let result = view.data(PROGRESS);
                    if result["alias"] == alias.as_str() && result["runtime"] == runtime(*foundry) {
                        self.sequence = result["sequence"].as_u64().unwrap_or(self.sequence);
                        if result["progress"].is_object() {
                            self.progress = result["progress"].clone();
                        }
                    }
                }
                if ui.ctx().time() >= self.refresh_at && !view.loading(PROGRESS) {
                    self.poll += 1;
                    self.refresh_at = ui.ctx().time() + 0.45;
                    view.query(
                        PROGRESS,
                        CATALOG,
                        json!({
                            "runtime":runtime(*foundry),
                            "modelAlias":alias,
                            "progressOnly":true,
                            "after":self.sequence,
                            "poll":self.poll
                        }),
                    );
                }
                let total = self.progress["total"].as_u64().unwrap_or_default();
                let fraction = if total > 0 {
                    self.progress["bytes"]
                        .as_u64()
                        .map(|bytes| bytes as f64 / total as f64)
                } else {
                    self.progress["percent"].as_f64().map(|value| value / 100.0)
                };
                if let Some(fraction) = fraction {
                    ui.add(
                        egui::ProgressBar::new(fraction.clamp(0.0, 1.0) as f32).show_percentage(),
                    );
                }
            } else if ui.ctx().time() >= self.refresh_at && !view.loading(key(*foundry)) {
                self.refresh_at = ui.ctx().time() + 1.0;
                view.actions.invalidate.push(key(*foundry));
                ui.ctx().request_repaint();
            }
            ui.ctx().request_repaint_after_secs(0.5);
        }
        let data = catalog(view, self.foundry);
        let loading = view.loading(key(self.foundry));
        ui.horizontal_wrapped(|ui| {
            if loading || view.busy(ACTION) {
                ui.spinner();
            }
            if ui
                .add_enabled(!loading, egui::Button::new(view.t("desktopGuide.recheck")))
                .clicked()
            {
                view.actions.invalidate.extend([SHERPA, FOUNDRY]);
                ui.ctx().request_repaint();
            }
            if let Some(error) = data.status["error"].as_str() {
                ui.weak(error);
            }
        });
        if !data.rows.is_array() || !data.status.is_object() {
            return;
        }
        if items(data.rows).is_empty() || data.status["available"] == false {
            ui.weak(view.t("modal.serviceViews.unavailable"));
        }
        ui.add_enabled_ui(!self.busy(view) && !loading, |ui| {
            self.options(ui, view, &data);
            let loaded = string(data.status, "loadedModelId");
            ui.horizontal_wrapped(|ui| {
                if loaded.is_empty() {
                    ui.weak(view.t("localAsr.engineUnloaded"));
                } else {
                    ui.label(view.t("localAsr.engineLoaded").replace("{{model}}", loaded));
                    if ui.button(view.t("localAsr.releaseNow")).clicked() {
                        self.run(view, "release", loaded, Value::Null);
                    }
                }
            });
            ui.add_space(8.0);
            for row in items(data.rows) {
                ui.push_id(string(row, "alias"), |ui| {
                    design::panel(ui).show(ui, |ui| self.model_card(ui, view, &data, row));
                });
                ui.add_space(8.0);
            }
        });
    }

    fn model_card(&mut self, ui: &mut Ui, view: &mut View<'_>, data: &Catalog<'_>, row: &Value) {
        ui.set_width(ui.available_width());
        let id = string(row, "alias");
        let cached = row["cached"] == true;
        let bytes = row["downloadedBytes"].as_u64().unwrap_or_default();
        let size = row["fileSizeMb"].as_u64().unwrap_or_default();
        let name = string(row, "displayName");
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            if cfg!(windows)
                && id == "zipformer-bilingual-zh-en-streaming"
                && view.prefs()["voiceActivationEnabled"] == true
            {
                ui.label(view.t("settings.recording.voiceActivationLabel"));
            }
            if cached && data.status["activeModel"] == id {
                ui.label(view.t("localAsr.activeBadge"));
            }
            ui.weak(view.t(if cached {
                "localAsr.downloadedBadge"
            } else {
                "localAsr.notDownloadedBadge"
            }));
            if size > 0 {
                ui.weak(
                    view.t("localAsr.foundryApproxSizeMb")
                        .replace("{{mb}}", &size.to_string()),
                );
            }
        });
        let languages = items(&row["languages"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        if !languages.is_empty() {
            ui.weak(languages.join(" · "));
        }
        if !cached
            && bytes > 0
            && !(cfg!(windows)
                && self
                    .downloading
                    .as_ref()
                    .is_some_and(|(foundry, alias)| *foundry == self.foundry && alias == id))
        {
            let mb = bytes as f32 / 1048576.0;
            if size > 0 {
                ui.add(
                    egui::ProgressBar::new((mb / size as f32).min(1.0))
                        .text(format!("{mb:.1} / {size} MiB")),
                );
            } else {
                ui.weak(format!("{mb:.1} MiB"));
            }
        }
        let available = data.status["available"] == true;
        let loaded = data.status["loadedModelId"] == id;
        ui.horizontal_wrapped(|ui| {
            if cached {
                if ui
                    .add_enabled(available, egui::Button::new(view.t("localAsr.setActive")))
                    .clicked()
                {
                    self.run(view, "activate", id, Value::Null);
                }
                if !loaded
                    && ui
                        .add_enabled(available, egui::Button::new(view.t("localAsr.loadNow")))
                        .clicked()
                {
                    self.run(view, "load", id, Value::Null);
                }
            } else if ui
                .add_enabled(
                    available,
                    egui::Button::new(view.t(if bytes > 0 {
                        "localAsr.resume"
                    } else {
                        "localAsr.download"
                    })),
                )
                .clicked()
            {
                let mirror = if data.mirror == "hf-mirror" {
                    "hf-mirror"
                } else {
                    "huggingface"
                };
                self.downloading = Some((self.foundry, id.to_owned()));
                self.progress = Value::Null;
                self.sequence = view.data(key(self.foundry))["sequence"]
                    .as_u64()
                    .unwrap_or_default();
                self.progress_revision = view.revision("models.progress");
                self.refresh_at = 0.0;
                view.run(
                    DOWNLOAD,
                    json!({"runtime":runtime(self.foundry),"modelAlias":id,"mirror":mirror}),
                    REFRESH,
                );
            }
            if cached || bytes > 0 {
                if ui.button(view.t("localAsr.revealDir")).clicked() {
                    self.run(view, "reveal", id, Value::Null);
                }
                if ui
                    .add_enabled(!loaded, egui::Button::new(view.t("localAsr.delete")))
                    .clicked()
                {
                    view.confirm(
                        view.t("localAsr.deleteConfirm").replace("{{name}}", name),
                        ACTION,
                        action_args(self.foundry, "delete", id),
                        REFRESH,
                    );
                }
            }
        });
    }

    fn options(&mut self, ui: &mut Ui, view: &mut View<'_>, data: &Catalog<'_>) {
        let mut language = string(
            view.prefs(),
            if self.foundry {
                "foundryLocalAsrLanguageHint"
            } else {
                "sherpaOnnxLanguageHint"
            },
        );
        let initial = language;
        ui.horizontal_wrapped(|ui| {
            ui.label(view.t("localAsr.foundryLanguageLabel"));
            for (value, label) in [
                ("", "localAsr.foundryLanguageAuto"),
                ("zh", "localAsr.foundryLanguageZh"),
                ("en", "localAsr.foundryLanguageEn"),
                ("ja", "localAsr.sherpaLanguageJa"),
                ("ko", "localAsr.sherpaLanguageKo"),
                ("yue", "localAsr.sherpaLanguageYue"),
            ] {
                if self.foundry && matches!(value, "ja" | "ko" | "yue") {
                    continue;
                }
                ui.selectable_value(&mut language, value, view.t(label));
            }
        });
        if initial != language {
            self.run(view, "language", "", json!({"languageHint":language}));
        }
        if self.foundry {
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.foundryRuntimeSourceLabel"));
                for (value, label) in [
                    ("auto", "localAsr.foundryRuntimeSourceAuto"),
                    ("nuget", "localAsr.foundryRuntimeSourceNuget"),
                    ("ort-nightly", "localAsr.foundryRuntimeSourceOrtNightly"),
                ] {
                    if ui
                        .selectable_label(data.status["runtimeSource"] == value, view.t(label))
                        .clicked()
                    {
                        self.run(view, "source", "", json!({"source":value}));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.keepLoadedLabel"));
                for (seconds, label) in [
                    (0, "localAsr.keepImmediate"),
                    (60, "localAsr.keep1min"),
                    (300, "localAsr.keep5min"),
                    (1800, "localAsr.keep30min"),
                    (86400, "localAsr.keepForever"),
                ] {
                    if ui
                        .selectable_label(data.status["keepLoadedSecs"] == seconds, view.t(label))
                        .clicked()
                    {
                        self.run(view, "keep", "", json!({"seconds":seconds}));
                    }
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t("localAsr.mirrorLabel"));
                for (value, label) in [
                    ("huggingface", "localAsr.mirrorHuggingface"),
                    ("hf-mirror", "localAsr.mirrorHfMirror"),
                ] {
                    if ui
                        .selectable_label(data.mirror == value, view.t(label))
                        .clicked()
                    {
                        self.run(view, "mirror", "", json!({"mirror":value}));
                    }
                }
            });
        }
        if !data.root.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(data.root);
                if ui.button(view.t("localAsr.storageReveal")).clicked() {
                    self.run(view, "root", "", Value::Null);
                }
            });
        }
    }
}
