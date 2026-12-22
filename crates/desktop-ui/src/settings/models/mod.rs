mod catalog;
mod experimental;
mod library;
use super::*;
use openless_core::{
    BackendEventKind as Event, LocalAsrDownloadPhase as DownloadPhase, LocalAsrModel,
    LocalAsrModelCard, LocalAsrRemoteInfo, LocalAsrRuntime as Runtime, LocalAsrRuntimeStatus,
    LocalAsrSettings, LocalAsrStorageSettings, LocalAsrTarget, LocalAsrTestResult,
    experimental_asr::ExperimentalAsrStatus,
};
use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

#[derive(PartialEq, Eq)]
struct ModelPrefs {
    local_asr_mirror: String,
    local_asr_keep_loaded_secs: u32,
    local_asr_models_base_dir: String,
    foundry_local_asr_model: String,
    foundry_local_runtime_source: String,
    foundry_local_asr_language_hint: String,
    foundry_local_asr_keep_loaded_secs: u32,
    sherpa_onnx_model: String,
    sherpa_onnx_language_hint: String,
    sherpa_onnx_keep_loaded_secs: u32,
    local_asr_fallback_enabled: bool,
}

impl ModelPrefs {
    fn from_prefs(p: &openless_core::UserPreferences) -> Self {
        Self {
            local_asr_mirror: p.local_asr_mirror.clone(),
            local_asr_keep_loaded_secs: p.local_asr_keep_loaded_secs,
            local_asr_models_base_dir: p.local_asr_models_base_dir.clone(),
            foundry_local_asr_model: p.foundry_local_asr_model.clone(),
            foundry_local_runtime_source: p.foundry_local_runtime_source.clone(),
            foundry_local_asr_language_hint: p.foundry_local_asr_language_hint.clone(),
            foundry_local_asr_keep_loaded_secs: p.foundry_local_asr_keep_loaded_secs,
            sherpa_onnx_model: p.sherpa_onnx_model.clone(),
            sherpa_onnx_language_hint: p.sherpa_onnx_language_hint.clone(),
            sherpa_onnx_keep_loaded_secs: p.sherpa_onnx_keep_loaded_secs,
            local_asr_fallback_enabled: p.local_asr_fallback_enabled,
        }
    }
}

#[derive(Default)]
pub(super) struct Models {
    scan: u64,
    loading: bool,
    again: bool,
    error: Option<SharedString>,
    error_from_scan: bool,
    last_prefs: Option<ModelPrefs>,
    last_scan_at: Option<Instant>,
    experimental: Vec<ExperimentalAsrStatus>,
    watch: Option<Task<()>>,
    storage: Option<LocalAsrStorageSettings>,
    engines: Vec<Engine>,
    busy: HashSet<String>,
    download: BTreeMap<String, (u64, u64)>,
    preparing: Option<String>,
    pub(super) apple_speech: Option<openless_core::LocalAsrPrepareProgress>,
    detail_seq: u64,
    detail: Option<Detail>,
    test: Option<LocalAsrTestResult>,
    filter: Option<Runtime>,
    library: bool,
    pub(super) support: Option<library::Support>,
}
struct Engine {
    settings: LocalAsrSettings,
    status: Option<LocalAsrRuntimeStatus>,
    models: Vec<LocalAsrModel>,
}
struct Detail {
    target: LocalAsrTarget,
    request: u64,
    card: Option<LocalAsrModelCard>,
    info: Option<LocalAsrRemoteInfo>,
    loading: bool,
}
fn bytes(n: u64) -> String {
    if n >= 1024 * 1024 * 1024 {
        format!("{:.2}\u{00A0}GB", n as f64 / 1073741824.)
    } else if n >= 1024 * 1024 {
        format!("{:.1}\u{00A0}MB", n as f64 / 1048576.)
    } else {
        format!("{}\u{00A0}KB", n.div_ceil(1024))
    }
}
fn progress_bar(now: u64, total: u64, p: Palette) -> Div {
    let percent = (now as f64 / total.max(1) as f64).clamp(0., 1.) as f32;
    row()
        .gap(dp(10.))
        .child(
            div().h(dp(6.)).flex_1().rounded_full().bg(p.line).child(
                div()
                    .w(relative(percent))
                    .h_full()
                    .bg(p.blue)
                    .rounded_full(),
            ),
        )
        .child(
            p.numeric(
                if total > 0 {
                    format!(
                        "{} / {}  ·  {:.0}%",
                        bytes(now),
                        bytes(total),
                        percent * 100.
                    )
                } else {
                    bytes(now)
                },
                12.,
                p.muted,
            )
            .min_w(dp(188.))
            .justify_end()
            .flex_shrink_0(),
        )
}
impl Workspace {
    pub(super) fn on_models(&self) -> bool {
        self.page == Page::Settings && matches!(self.settings.sub, "models" | "localModels")
    }
    pub(in crate::settings) fn refresh_models_on_focus(&mut self, cx: &mut Context<Self>) {
        if !self.on_models() || self.has_dialog() || self.settings.models.loading {
            return;
        }
        let cooldown = if self.settings.models.error_from_scan {
            15
        } else {
            2
        };
        if self
            .settings
            .models
            .last_scan_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(cooldown))
        {
            return;
        }
        self.fetch_models(cx);
        self.inspect_library(cx);
    }
    pub(super) fn model_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let visible = self.on_models();
        match event {
            Event::LocalAsrDownloadProgress(update) => {
                let models = &mut self.settings.models;
                let key = &update.model_id;
                if matches!(
                    update.phase,
                    DownloadPhase::Progress | DownloadPhase::Started
                ) {
                    models
                        .download
                        .insert(key.clone(), (update.bytes_downloaded, update.bytes_total));
                } else {
                    models.download.remove(key);
                    if let Some(error) = &update.error {
                        models.error = Some(error.clone().into());
                        models.error_from_scan = false;
                    }
                    let model_name = models
                        .engines
                        .iter()
                        .flat_map(|e| e.models.iter())
                        .find(|m| m.target.model_id() == key)
                        .map(|m| m.display_name.clone())
                        .unwrap_or_else(|| key.clone());
                    if visible {
                        self.fetch_models(cx)
                    } else if update.phase == DownloadPhase::Finished {
                        let spec = crate::notifications::NotificationSpec::new(
                            self.t("desktop.modelDownloadedTitle"),
                            self.lang.fmt("desktop.modelReadyBody", &[("name", model_name)]),
                            crate::notifications::NotifKind::Success,
                        )
                        .action(crate::notifications::NotifAction::primary(
                            self.t("desktop.openModels"),
                            std::rc::Rc::new(|s, _, cx| {
                                s.open_settings("advanced", "localModels", cx)
                            }),
                        ));
                        self.notify(spec, cx);
                    } else if update.phase == DownloadPhase::Failed {
                        let body = update
                            .error
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| self.t("common.operationFailed"));
                        let spec = crate::notifications::NotificationSpec::new(
                            self.t("desktop.modelDownloadFailedTitle"),
                            body,
                            crate::notifications::NotifKind::Error,
                        )
                        .action(crate::notifications::NotifAction::primary(
                            self.t("desktop.openModels"),
                            std::rc::Rc::new(|s, _, cx| {
                                s.open_settings("advanced", "localModels", cx)
                            }),
                        ));
                        self.notify(spec, cx);
                    }
                }
                if visible {
                    cx.notify()
                }
            }
            Event::LocalAsrPrepareProgress(update) if update.model_alias == "apple-speech" => {
                self.settings.models.apple_speech = Some(update.clone());
                cx.notify()
            }
            Event::LocalAsrPrepareProgress(update) => {
                let finished = matches!(
                    update.phase,
                    openless_core::LocalAsrPreparePhase::Finished
                        | openless_core::LocalAsrPreparePhase::Failed
                );
                self.settings.models.preparing = if finished {
                    None
                } else {
                    Some(update.label.clone())
                };
                if visible {
                    if finished {
                        self.fetch_models(cx);
                    }
                    cx.notify()
                }
            }
            Event::LocalAsrEngineChanged(state) => {
                let mut found = false;
                if let Some(engine) = self
                    .settings
                    .models
                    .engines
                    .iter_mut()
                    .find(|e| e.settings.runtime == state.runtime)
                {
                    engine.status = Some(state.clone());
                    found = true;
                }
                if visible {
                    if !found && !cfg!(target_os = "macos") {
                        self.fetch_models(cx);
                    }
                    cx.notify()
                }
            }
            Event::PreferencesChanged(_) if visible => {
                let current = ModelPrefs::from_prefs(&self.prefs);
                if self.settings.models.last_prefs.as_ref() != Some(&current) {
                    self.fetch_models(cx);
                }
            }
            Event::CloudSyncRestoreCompleted(_) if visible => {
                self.fetch_models(cx);
            }
            _ => {}
        }
    }
    pub(crate) fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if self.on_models() && self.settings.models.support.is_none() {
            self.watch_library(cx);
        }
        let core = self.desktop.core.clone();
        let current_prefs = ModelPrefs::from_prefs(&self.prefs);
        let models = &mut self.settings.models;
        if models.loading {
            models.again = true;
            return;
        }
        models.loading = true;
        models.last_prefs = Some(current_prefs);
        models.last_scan_at = Some(Instant::now());
        models.scan += 1;
        let generation = models.scan;
        self.work(
            cx,
            async move {
                let mut engines = Vec::new();
                let mut experimental = Vec::new();
                let mut storage = None;
                if cfg!(target_os = "macos") {
                    if let Some(api) = core.services().experimental_asr.clone() {
                        experimental = tokio::task::spawn_blocking(move || api.status()).await??;
                    }
                } else {
                    let api = &core.services().local_asr;
                    storage = api.storage_settings().await.ok();
                    for runtime in [Runtime::SherpaOnnx, Runtime::Foundry, Runtime::Generic] {
                        if runtime == Runtime::Foundry && !cfg!(windows) {
                            continue;
                        }
                        let (settings, models, status) = tokio::join!(
                            api.settings(runtime),
                            api.list_models(runtime),
                            api.runtime_status(runtime)
                        );
                        if let (Ok(settings), Ok(models)) = (settings, models)
                            && !models.is_empty()
                        {
                            engines.push(Engine {
                                settings,
                                models,
                                status: status.ok(),
                            })
                        }
                    }
                }
                Ok((engines, experimental, storage))
            },
            move |s, result, cx| {
                let state = &mut s.settings.models;
                if generation != state.scan {
                    return;
                }
                state.loading = false;
                let ok = result.is_ok();
                match result {
                    Ok((engines, experimental, storage)) => {
                        state.engines = engines;
                        state.experimental = experimental;
                        state.storage = storage;
                        if state.error_from_scan {
                            state.error = None;
                            state.error_from_scan = false;
                        }
                    }
                    Err(e) => {
                        state.error = Some(e.to_string().into());
                        state.error_from_scan = true;
                    }
                }
                if std::mem::take(&mut state.again) {
                    s.fetch_models(cx)
                } else if ok && s.on_models() {
                    s.watch_model_progress(cx)
                } else {
                    s.settings.models.watch = None;
                }
            },
        );
    }
    fn watch_model_progress(&mut self, cx: &mut Context<Self>) {
        use openless_core::experimental_asr::ExperimentalAsrPhase::*;
        let m = &mut self.settings.models;
        m.watch = None;
        if !m
            .experimental
            .iter()
            .any(|v| matches!(v.phase, Downloading | Preparing | Removing))
        {
            return;
        }
        m.watch = Some(cx.spawn(async move |weak, cx| {
            Timer::after(Duration::from_millis(650)).await;
            let _ = weak.update(cx, |s, cx| {
                if s.on_models() {
                    s.fetch_models(cx)
                }
            });
        }));
    }
    fn model_op<T: Send + 'static>(
        &mut self,
        key: String,
        op: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.models.busy.insert(key.clone()) {
            return;
        }
        self.settings.models.error = None;
        self.settings.models.error_from_scan = false;
        self.work(cx, op, move |s, result, cx| {
            s.settings.models.busy.remove(&key);
            match result {
                Ok(value) => done(s, value, cx),
                Err(e) => {
                    let msg: SharedString = e.to_string().into();
                    s.settings.models.error = Some(msg.clone());
                    s.settings.models.error_from_scan = false;
                    if !s.on_models() {
                        s.toast(msg, true, cx);
                    }
                }
            }
            s.fetch_models(cx);
            s.refresh_channels(cx);
        });
        cx.notify();
    }
    pub(crate) fn model_content(&self, cx: &Context<Self>) -> Div {
        let state = &self.settings.models;
        let p = self.p;
        if let Some(text) = &state.error
            && state.engines.is_empty()
            && state.experimental.is_empty()
        {
            return col().child(self.empty_failed(
                "models-failed",
                EmptySize::Page,
                ErrorScope::Models,
                text,
                state.loading,
                self.click(cx, |s, _, cx| {
                    s.settings.models.error = None;
                    s.settings.models.error_from_scan = false;
                    s.fetch_models(cx)
                }),
            ));
        }
        let inline_error = state.error.as_ref().map(|text| {
            div().pb(dp(12.)).child(self.empty_failed(
                "models-failed",
                EmptySize::Card,
                ErrorScope::Models,
                text,
                state.loading,
                self.click(cx, |s, _, cx| {
                    s.settings.models.error = None;
                    s.settings.models.error_from_scan = false;
                    s.fetch_models(cx)
                }),
            ))
        });
        let support_card = state
            .support
            .as_ref()
            .map(|support| div().pb(dp(12.)).child(self.library_controls(support, cx)));
        let body = col()
            .child(crate::motion::Disclosure {
                id: "models-inline-error".into(),
                body: inline_error,
            })
            .child(crate::motion::Disclosure {
                id: "models-support-slot".into(),
                body: support_card,
            });
        if state.loading && state.engines.is_empty() && state.experimental.is_empty() {
            let skel_rows = crate::skeleton::fill_rows(
                (self.size.height - 260.).clamp(260., 540.),
                56.,
                5,
                9,
            );
            return body.child(
                self.group_card("")
                    .child(crate::skeleton::settings_rows("models-skel", p, skel_rows)),
            );
        }
        if cfg!(target_os = "macos") {
            body.child(self.experimental_models(cx))
        } else {
            body.child(self.model_library(cx))
        }
    }
    pub(crate) fn local_model_choice(&self, provider: &str, cx: &Context<Self>) -> Div {
        let Some(engine) = self.settings.models.engines.iter().find(|v| {
            v.settings.provider_id == provider || v.settings.runtime.provider_id() == provider
        }) else {
            return div();
        };
        let mut options = Vec::new();
        let mut targets = Vec::new();
        for item in engine.models.iter().filter(|v| v.installed) {
            options.push((
                SharedString::from(item.display_name.clone()),
                engine.settings.active_model == item.target.model_id(),
            ));
            targets.push(item.target.clone())
        }
        if options.is_empty() {
            return col().child(
                self.empty_state(
                    "local-picker-empty",
                    EmptySize::Row,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.localPickerTitle"),
                )
                .primary(EmptyAction::new(
                    "manage-local-models",
                    self.t("emptyStates.firstUse.localPickerManage"),
                    self.click(cx, |s, _, cx| {
                        if cfg!(target_os = "macos") {
                            s.route_settings("advanced", "localModels", cx)
                        } else {
                            s.route_settings("services", "models", cx)
                        }
                    }),
                )),
            );
        }
        let name = options
            .iter()
            .find(|v| v.1)
            .map(|v| v.0.clone())
            .unwrap_or_else(|| self.t("localAsr.modelSelectPlaceholder"));
        self.setting(
            "settings.providers.localModelLabel",
            "",
            self.picker(
                "local-model-choice",
                name,
                options,
                cx,
                move |s, index, _, cx| s.use_local_model(targets[index].clone(), false, cx),
            ),
        )
    }
}
