use super::*;
use crate::ui::ToastTone;
use gpui_component::input::{InputEvent, InputState};
use openless_core::llm_protocol;
use std::{collections::BTreeMap, time::Duration};

pub(super) const CONTEXT_WINDOW_PRESETS: &[u32] = &[1, 5, 15, 30, 60];

pub(super) fn custom_context_window(raw: &str) -> bool {
    match parse_context_window_limit(raw) {
        Ok(None | Some(0)) => false,
        Ok(Some(minutes)) => !CONTEXT_WINDOW_PRESETS.contains(&minutes),
        Err(_) => true,
    }
}

fn save_status_key(failed: bool, writing: bool, changed: bool) -> &'static str {
    if failed {
        "settings.channels.saveFailedRetry"
    } else if writing {
        "settings.channels.saving"
    } else if changed {
        "settings.channels.savePending"
    } else {
        "settings.channels.autoSaved"
    }
}

pub(super) fn parse_context_window_limit(raw: &str) -> Result<Option<u32>, &'static str> {
    llm_protocol::parse_context_limit(raw).map_err(|_| "settings.providers.contextWindowInvalid")
}

pub(super) fn format_context_window_limit(limit: Option<u32>) -> String {
    match limit {
        Some(minutes) => minutes.to_string(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Activity {
    Test,
    Models,
}

pub(super) fn advanced_failure(code: &str) -> bool {
    matches!(
        code.split(':').next().unwrap_or_default(),
        "endpoint_missing"
            | "endpoint_invalid"
            | "endpoint_not_found"
            | "errEndpoint"
            | "request_format_invalid"
            | "thinking_mode_invalid"
            | "token_limit_invalid"
            | "thinking_budget_invalid"
            | "protocol_header_conflict"
            | "temperature_invalid"
            | "invalid_headers"
            | "realtime_options_invalid"
            | "thinking_required"
    )
}

pub(super) struct Editor {
    pub draft: ProviderDraft,
    pub problem: Option<SharedString>,
    pub fields: BTreeMap<&'static str, Entity<InputState>>,
    pub models: Vec<String>,
    pub pending: bool,
    pub advanced: bool,
    pub endpoint_in_form: bool,
    pub activity: Option<Activity>,
    pub test_result: Option<(SharedString, bool)>,
    pub siwc_auth: super::account::SiwcAuthState,
    pub notice: Option<(SharedString, bool)>,
    pub json_reset: Option<&'static str>,
    pub custom_window: bool,

    next: Option<Next>,
    debounce: Option<Task<()>>,
}
impl Editor {
    fn new(draft: ProviderDraft) -> Self {
        let scope = draft.scope();
        let endpoint_in_form = scope.primary_endpoint(draft.saved_value(scope.endpoint_key()));
        let custom_window =
            custom_context_window(draft.saved_value(llm_protocol::CONTEXT_WINDOW_ACCOUNT));
        Self {
            draft,
            endpoint_in_form,
            advanced: false,
            activity: None,
            test_result: None,
            siwc_auth: Default::default(),
            problem: None,
            fields: Default::default(),
            models: vec![],
            pending: false,
            notice: None,
            json_reset: None,
            custom_window,
            next: None,
            debounce: None,
        }
    }

    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|state| state.read(cx).value().to_string())
            .unwrap_or_else(|| self.draft.saved_value(key).to_owned())
    }

    fn values(&self, cx: &App) -> ProviderFields {
        self.fields
            .iter()
            .map(|(&key, state)| (key, SecretValue::new(state.read(cx).value().to_string())))
            .collect()
    }

    pub fn volcengine_auth(
        &self,
        cx: &App,
    ) -> (
        provider_settings::VolcengineService,
        provider_settings::VolcengineAuthMode,
    ) {
        provider_settings::volcengine_auth(
            &self.value("volcengine.service", cx),
            &self.value("volcengine.auth_mode", cx),
        )
    }

    fn validate(&self, cx: &App) -> Result<(), &'static str> {
        self.draft
            .validate(&self.values(cx))
            .map_err(view_model::field_error)
    }

    pub fn blocked(&self) -> bool {
        self.pending || self.next.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.draft.saving() || self.draft.has_changes()
    }
    pub fn save_status(&self) -> &'static str {
        save_status_key(
            self.problem.is_some(),
            self.draft.saving(),
            self.draft.has_changes(),
        )
    }
}

pub(super) fn masked(key: &str) -> bool {
    matches!(
        key,
        "suite.key"
            | "volcengine.app_key"
            | "volcengine.access_key"
            | "tencent_cloud.secret_id"
            | "tencent_cloud.secret_key"
    ) || key.ends_with(".api_key")
        || key.ends_with(".extra_headers")
}
impl Workspace {
    pub(crate) fn channel_dirty(&self) -> bool {
        self.settings
            .services
            .editor
            .as_ref()
            .is_some_and(Editor::dirty)
    }
    pub(super) fn new_channel(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let services = &mut self.settings.services;
        if services.mutating || services.opening || services.collapsing.is_some() {
            return;
        }
        let core = self.desktop.core.clone();
        services.opening = true;
        services.opening_channel = Some(true);
        services.generation += 1;
        let epoch = services.generation;
        self.changed = std::time::Instant::now();
        self.work(
            cx,
            async move { Ok(core.create_provider_draft(kind, DESKTOP).await?) },
            move |s, result, cx| s.accept_editor(epoch, result, cx),
        );
        cx.notify();
    }
    pub(super) fn open_channel(
        &mut self,
        kind: Kind,
        value: ChannelSummary,
        cx: &mut Context<Self>,
    ) {
        self.open_scope(ProviderTarget::existing(Scope::Channel(kind, value)), cx)
    }
    pub(super) fn open_omni(&mut self, cx: &mut Context<Self>) {
        let scope = Scope::omni(&self.prefs.active_omni_provider);
        self.open_scope(ProviderTarget::existing(scope), cx)
    }
    pub(super) fn open_suite(&mut self, cx: &mut Context<Self>) {
        self.open_scope(ProviderTarget::existing(Scope::Suite), cx)
    }
    fn open_scope(&mut self, target: ProviderTarget, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let opening_channel = target.channel_is_new();
        let state = &mut self.settings.services;
        state.generation += 1;
        let epoch = state.generation;
        state.opening = true;
        state.opening_channel = opening_channel;
        if opening_channel.is_some() {
            self.changed = std::time::Instant::now();
        }
        self.work(
            cx,
            async move { Ok(core.load_provider_draft(target).await?) },
            move |s, result, cx| s.accept_editor(epoch, result, cx),
        );
        cx.notify()
    }
    fn accept_editor(
        &mut self,
        epoch: u64,
        result: anyhow::Result<ProviderDraft>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.services;
        if state.generation != epoch {
            if let Ok(draft) = result
                && let Some((kind, id)) = draft.target().created_channel()
            {
                let core = self.desktop.core.clone();
                tokio::spawn(async move {
                    let _ = core.delete_channel_if_blank(kind, id).await;
                });
            }
            return;
        }
        let was_channel = state.opening_channel.take().is_some();
        state.opening = false;
        match result {
            Ok(draft) => {
                let watch = draft.siwc.as_ref().is_some_and(|s| s.is_authorizing());
                let local = DESKTOP.manages_models(draft.scope().provider_id());
                state.editor = Some(Editor::new(draft));
                if local {
                    self.fetch_models(cx)
                }
                if !was_channel {
                    self.changed = std::time::Instant::now();
                }
                self.ui.refocus = true;
                if watch {
                    self.watch_sign_in(cx)
                }
            }
            Err(_) => self.toast_status(
                self.t("settings.providers.readFailed"),
                ToastTone::Error,
                cx,
            ),
        }
    }
    pub(super) fn context_window_inherit_label(&self) -> SharedString {
        let global = self.prefs.polish_context_window_minutes;
        if global == 0 {
            self.t("settings.providers.contextWindowInheritOff")
        } else {
            self.lang.fmt(
                "settings.providers.contextWindowInherit",
                &[("minutes", global.to_string())],
            )
        }
    }
    pub(super) fn bind_channel_inputs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let generation = state.generation;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        if !editor.fields.is_empty() {
            return;
        }
        let untouched = editor.draft.untouched_channel().is_some();
        let scope = editor.draft.scope();
        for (key, initial_value) in editor.draft.inputs() {
            let hint = match key {
                "name" => self.lang.t("settings.channels.namePlaceholder"),
                "ark.extra_headers" | "omni.extra_headers" => {
                    self.lang.t("settings.providers.extraHeadersPlaceholder")
                }
                "ark.temperature" | "omni.temperature" => {
                    self.lang.t("settings.providers.temperaturePlaceholder")
                }
                "ark.max_tokens" => "8192".into(),
                "ark.thinking_budget" => "1024".into(),
                k if k == llm_protocol::CONTEXT_WINDOW_ACCOUNT => "1–60".into(),
                _ => scope.default_value(key).unwrap_or_default().into(),
            };
            let focus_key = untouched
                && initial_value.is_empty()
                && matches!(
                    key,
                    "ark.api_key" | "asr.api_key" | "xfyun.app_id" | "tencent_cloud.app_id"
                )
                && !editor.endpoint_in_form;
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(initial_value.to_owned())
                    .placeholder(hint)
                    .masked(masked(key))
            });
            cx.subscribe(&input, move |s, _, ev: &InputEvent, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match ev {
                    InputEvent::Change => s.mark_channel_edit(key, cx),
                    InputEvent::Blur | InputEvent::PressEnter { .. } => s.flush_channel(cx),
                    _ => {}
                }
            })
            .detach();
            if focus_key {
                input.update(cx, |state, cx| state.focus(w, cx))
            }
            editor.fields.insert(key, input);
        }
        if let Err(message) = editor.validate(cx) {
            editor.problem = Some(self.lang.t(message));
            editor.advanced = true;
        }
    }
    pub(super) fn set_context_window_choice(
        &mut self,
        value: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        if editor.blocked() {
            return;
        }
        let Some(field) = editor
            .fields
            .get(llm_protocol::CONTEXT_WINDOW_ACCOUNT)
            .cloned()
        else {
            return;
        };
        editor.custom_window = value.is_none();
        let Some(value) = value else {
            // Opening the custom input must not write a value or change draft ownership.
            field.update(cx, |state, cx| state.focus(w, cx));
            cx.notify();
            return;
        };
        let same = field.read(cx).value().as_ref() == value.as_str();
        if !same {
            field.update(cx, |state, cx| state.set_value(value, w, cx));
        }
        self.mark_channel_edit(llm_protocol::CONTEXT_WINDOW_ACCOUNT, cx);
    }
    pub(super) fn set_channel_field(
        &mut self,
        key: &'static str,
        value: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &self.settings.services.editor
            && !editor.blocked()
            && let Some(field) = editor.fields.get(key)
        {
            field.update(cx, |state, cx| state.set_value(value, w, cx));
        }
    }
    fn mark_channel_edit(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let Some(editor) = &mut state.editor else {
            return;
        };
        if !editor.fields.contains_key(key) {
            return;
        }
        editor.draft.mark_change(key);
        editor.problem = None;
        editor.test_result = None;
        editor.notice = None;
        let generation = state.generation;
        editor.debounce = Some(cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(300)).await;
            let _ = view.update(cx, |s, cx| {
                if s.settings.services.generation == generation {
                    s.flush_channel(cx)
                }
            });
        }));
        cx.notify()
    }

    pub(crate) fn before_channel_change(&mut self, next: Next, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            if self.settings.services.opening_channel.is_some() {
                if matches!(next, Next::List) {
                    self.continue_after_channel(Next::List, cx);
                    return true;
                }
                self.services_left();
            }
            return false;
        };
        if editor.pending {
            return true;
        }
        editor.next = Some(next);
        self.flush_channel(cx);
        true
    }
    pub(super) fn flush_channel(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        if editor.draft.saving() || editor.pending {
            return;
        }
        if !editor.draft.has_changes() {
            if matches!(editor.next, Some(Next::Test | Next::Models))
                && let Err(key) = editor.validate(cx)
            {
                editor.problem = Some(self.lang.t(key));
                editor.advanced = true;
                editor.next = None;
                cx.notify();
                return;
            }
            if let Some(action) = editor.next.take() {
                self.after_channel(action, cx)
            }
            return;
        }
        editor.debounce = None;
        let values = editor.values(cx);
        let edit = match editor.draft.prepare_save(&values) {
            Ok(Some(edit)) => edit,
            Ok(None) => {
                editor.problem = None;
                if let Some(action) = editor.next.take() {
                    self.after_channel(action, cx)
                }
                cx.notify();
                return;
            }
            Err(error) => {
                editor.advanced = true;
                editor.problem = Some(self.lang.t(view_model::field_error(error)));
                editor.next = None;
                cx.notify();
                return;
            }
        };
        editor.problem = None;
        let generation = state.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.save_provider_edit(edit).await?) },
            move |s, result, cx| {
                let state = &mut s.settings.services;
                if state.generation != generation {
                    return;
                }
                let Some(editor) = state.editor.as_mut() else {
                    return;
                };
                match result {
                    Ok(values) => {
                        editor.draft.accept_save(values);
                        s.flush_channel(cx);
                    }
                    Err(_) => {
                        editor.draft.retry_save();
                        editor.debounce = None;
                        editor.next = None;
                        editor.problem = Some(s.lang.t("channelEditor.saveFailed"));
                    }
                }
            },
        );
        cx.notify();
    }
    pub(super) fn discard_channel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.destructive(
            self.t("desktop.discard"),
            self.t("desktop.discardHint"),
            self.t("desktop.discard"),
            w,
            cx,
            |s, _, cx| {
                s.confirmed(cx);
                if let Some(editor) = &mut s.settings.services.editor {
                    editor.draft.discard_changes();
                    editor.next = None;
                    editor.debounce = None;
                }
                s.after_channel(Next::List, cx)
            },
        )
    }
    fn after_channel(&mut self, action: Next, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        match action {
            Next::Test => {
                let scope = editor.draft.scope().clone();
                if let Scope::Channel(k, item) = scope {
                    self.check_channel(k, item, cx)
                } else {
                    self.provider_request(false, cx)
                }
                return;
            }
            Next::Account(action) => {
                self.siwc_action(action, cx);
                return;
            }
            Next::Models => {
                self.provider_request(true, cx);
                return;
            }
            Next::Provider(ref id) => {
                self.change_provider(id.clone(), cx);
                return;
            }
            _ => {}
        }
        if let Some((kind, id)) = editor.draft.untouched_channel() {
            editor.pending = true;
            let core = self.desktop.core.clone();
            self.work(
                cx,
                async move { Ok(core.delete_channel_if_blank(kind, id).await?) },
                move |s, result, cx| {
                    if result.is_err() {
                        s.toast_status(s.t("channelEditor.deleteFailed"), ToastTone::Error, cx)
                    }
                    s.continue_after_channel(action, cx);
                },
            );
        } else {
            self.continue_after_channel(action, cx)
        }
    }
    pub(super) fn continue_after_channel(&mut self, action: Next, cx: &mut Context<Self>) {
        self.services_left();
        match action {
            Next::List => {
                self.ui.refocus = true;
                self.changed = std::time::Instant::now();
                self.services_enter(cx);
            }
            Next::Page(page) => self.go(page, cx),
            Next::Section(section, id) => self.route_settings(section, id, cx),
            Next::Quit => self.request_quit(cx),
            Next::Pipeline(mode) => self.set_pipeline(mode, cx),
            _ => {}
        }
        cx.notify()
    }
    fn change_provider(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.settings.services.editor else {
            return;
        };
        if editor.draft.scope().provider_id() == id {
            return;
        }
        let kind = editor.draft.scope().provider_kind();
        let target = editor.draft.target().clone();
        let core = self.desktop.core.clone();
        editor.pending = true;
        let generation = self.settings.services.generation;
        let default_name = self.provider_label(kind, &id).to_string();
        self.work(
            cx,
            async move { Ok(core.switch_provider(target, id, default_name).await) },
            move |s, result, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match result {
                    Ok(ProviderSwitch::Reopen { target, failed }) => {
                        if let Some((key, value)) = target.omni_preference() {
                            s.edit(key, value, cx);
                        }
                        s.settings.services.editor = None;
                        s.open_scope(target, cx);
                        if failed {
                            s.toast_status(s.t("channelEditor.saveFailed"), ToastTone::Error, cx)
                        }
                    }
                    Ok(ProviderSwitch::Failed { wrote_before }) => {
                        if let Some(editor) = s.settings.services.editor.as_mut() {
                            editor.pending = false;
                            if let Some(minutes) = wrote_before {
                                editor.draft.record_written_limit(minutes);
                                editor.fields.clear();
                            }
                        }
                        s.toast_status(s.t("common.operationFailed"), ToastTone::Error, cx)
                    }
                    Err(_) => {
                        if let Some(editor) = s.settings.services.editor.as_mut() {
                            editor.pending = false;
                        }
                        s.toast_status(s.t("common.operationFailed"), ToastTone::Error, cx)
                    }
                }
            },
        );
    }
    fn provider_request(&mut self, models: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        if editor.pending {
            return;
        }
        editor.pending = true;
        editor.activity = Some(if models {
            Activity::Models
        } else {
            Activity::Test
        });
        if !models {
            editor.test_result = None;
        }
        editor.notice = None;
        let scope = editor.draft.scope().clone();
        let thinking_enabled = self.prefs.llm_thinking_enabled;
        let generation = self.settings.services.generation;
        let core = self.desktop.core.clone();
        let success = if provider_rules::is_realtime_omni_provider(scope.provider_id()) {
            "settings.providers.validateSuccessRealtime"
        } else {
            "settings.providers.validateSuccessOmni"
        };
        self.work(
            cx,
            async move {
                if models {
                    return Ok(core.provider_models(&scope, thinking_enabled).await?);
                }
                core.validate_provider_settings(&scope, thinking_enabled)
                    .await?;
                Ok(Vec::new())
            },
            move |s, result, _| {
                if s.settings.services.generation != generation {
                    return;
                }
                let Some(editor) = &mut s.settings.services.editor else {
                    return;
                };
                editor.pending = false;
                editor.activity = None;
                let notice = match result {
                    Ok(items) if models => {
                        editor.models = items;
                        if editor.models.is_empty() {
                            (s.lang.t("settings.providers.modelsEmpty"), true)
                        } else {
                            (
                                s.lang
                                    .count("settings.providers.modelsLoaded", editor.models.len()),
                                false,
                            )
                        }
                    }
                    Ok(_) => (s.lang.t(success), false),
                    Err(error) => {
                        let message = if let Some(err) =
                            error.downcast_ref::<openless_core::BackendError>()
                        {
                            editor.advanced |=
                                advanced_failure(&provider_settings::channel_test_error_code(err));
                            let detail = crate::error_map::format_provider_error(&s.lang, err);
                            if models {
                                format!("{} · {detail}", s.lang.t("desktop.fetchModelsFailed"))
                                    .into()
                            } else {
                                detail
                            }
                        } else {
                            log::warn!(
                                "[openless:provider_request] {}",
                                openless_core::BackendError::sanitize_detail(&error.to_string())
                            );
                            s.lang.t(if models {
                                "desktop.fetchModelsFailed"
                            } else {
                                "settings.providers.validateFailed"
                            })
                        };
                        (message, true)
                    }
                };
                if models {
                    editor.notice = Some(notice);
                } else {
                    editor.test_result = Some(notice);
                }
            },
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn failed_saves_win_over_pending_edits_and_writes() {
        for writing in [false, true] {
            for changed in [false, true] {
                assert_eq!(
                    save_status_key(true, writing, changed),
                    "settings.channels.saveFailedRetry"
                );
            }
        }
        assert_eq!(
            save_status_key(false, true, true),
            "settings.channels.saving"
        );
        assert_eq!(
            save_status_key(false, true, false),
            "settings.channels.saving"
        );
        assert_eq!(
            save_status_key(false, false, true),
            "settings.channels.savePending"
        );
        assert_eq!(
            save_status_key(false, false, false),
            "settings.channels.autoSaved"
        );
    }

    #[::core::prelude::v1::test]
    fn custom_input_opens_only_for_non_presets_or_invalid_stored_values() {
        for raw in ["", " ", "0", "1", "05", "15", "30", "60"] {
            assert!(!custom_context_window(raw), "{raw}");
        }
        for raw in ["2", "13", "59", "61", "bad"] {
            assert!(custom_context_window(raw), "{raw}");
        }
    }

    #[::core::prelude::v1::test]
    fn parse_context_window_limit_accepts_empty_zero_and_1_to_60_only() {
        assert_eq!(parse_context_window_limit(""), Ok(None));
        assert_eq!(parse_context_window_limit("   "), Ok(None));
        assert_eq!(parse_context_window_limit("0"), Ok(Some(0)));
        assert_eq!(parse_context_window_limit(" 0 "), Ok(Some(0)));
        assert_eq!(parse_context_window_limit("1"), Ok(Some(1)));
        assert_eq!(parse_context_window_limit("05"), Ok(Some(5)));
        assert_eq!(parse_context_window_limit("60"), Ok(Some(60)));
        assert_eq!(format_context_window_limit(None), "");
        assert_eq!(format_context_window_limit(Some(0)), "0");
        assert_eq!(format_context_window_limit(Some(15)), "15");

        for invalid in [
            "-1",
            "+5",
            "61",
            "100",
            "1.5",
            "10m",
            "abc",
            "٥",
            "999999999999",
        ] {
            assert_eq!(
                parse_context_window_limit(invalid),
                Err("settings.providers.contextWindowInvalid"),
                "expected invalid for {invalid:?}"
            );
        }
    }

    #[::core::prelude::v1::test]
    fn authentication_is_masked_and_advanced_errors_reveal_their_controls() {
        for id in [
            "volcengine.api_key",
            "asr.api_key",
            "ark.api_key",
            "omni.api_key",
            "suite.key",
            "xfyun.api_key",
            "tencent_cloud.secret_key",
            "ark.extra_headers",
        ] {
            assert!(masked(id), "{id}");
        }
        for id in [
            "endpoint_invalid",
            "endpoint_not_found:404",
            "request_format_invalid",
            "thinking_budget_invalid",
            "protocol_header_conflict",
            "realtime_options_invalid",
        ] {
            assert!(advanced_failure(id), "{id}");
        }
        assert!(!advanced_failure("auth_failed:401"));
        assert!(!advanced_failure("model_invalid"));
        assert!(!masked(llm_protocol::CONTEXT_WINDOW_ACCOUNT));
    }
}
