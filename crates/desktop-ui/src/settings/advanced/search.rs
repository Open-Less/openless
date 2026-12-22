use super::*;
use gpui_component::input::{Input, InputState};
use openless_core::{
    SecretValue,
    credential_accounts::credential_key,
    web_search::{CONFIG_ACCOUNT, WebSearchConfig},
};
use serde_json::Value;
use std::time::{Duration, Instant};

const PROVIDERS: &[&str] = &[
    "free",
    "hybrid",
    "free_serp",
    "bing",
    "tavily",
    "brave",
    "searxng",
    "off",
];

struct SearchSnapshot {
    data: Value,
    raw: Option<SecretValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchError {
    MissingApiKey,
    InvalidEndpoint,
    SaveFailed,
    Conflict,
    ConflictUnreadable,
}

impl SearchError {
    fn key(self) -> &'static str {
        match self {
            Self::MissingApiKey => "settings.providers.apiKeyMissing",
            Self::InvalidEndpoint => "settings.providers.endpointInvalid",
            Self::SaveFailed => "channelEditor.saveFailed",
            Self::Conflict => "desktop.searchConflict",
            Self::ConflictUnreadable => "desktop.searchConflictUnreadable",
        }
    }

    fn is_conflict(self) -> bool {
        matches!(self, Self::Conflict | Self::ConflictUnreadable)
    }
}

enum SaveSearchOutcome {
    Saved(SecretValue),
    Conflict(Option<SearchSnapshot>),
}

#[derive(Default)]
pub(super) struct Search {
    generation: u64,
    data: Option<Value>,
    baseline: Option<Value>,
    original: Option<SecretValue>,
    pending_remote: Option<SearchSnapshot>,
    input: Option<Entity<InputState>>,
    loading: bool,
    last_fetch_at: Option<Instant>,
    saving: bool,
    failed: bool,
    form_error: Option<SearchError>,
}
fn parse_search_config(raw: Option<&SecretValue>) -> anyhow::Result<Value> {
    let mut data = match raw {
        Some(token) if !token.expose_secret().trim().is_empty() => {
            serde_json::from_str::<Value>(token.expose_secret())?
        }
        _ => json!({}),
    };
    let _: WebSearchConfig = serde_json::from_value(data.clone())?;
    anyhow::ensure!(
        data.is_object()
            && (data["providerConfigs"].is_null() || data["providerConfigs"].is_object()),
        "Invalid search settings"
    );
    if data["provider"].is_null() {
        data["provider"] = "free".into()
    }
    for key in ["apiKey", "endpoint"] {
        if data[key].is_null() {
            data[key] = "".into()
        }
    }
    Ok(data)
}
impl Search {
    fn bump_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }
    fn apply_snapshot(&mut self, snapshot: SearchSnapshot) {
        self.baseline = Some(snapshot.data.clone());
        self.data = Some(snapshot.data);
        self.original = snapshot.raw;
        self.pending_remote = None;
        self.input = None;
        self.failed = false;
        self.form_error = None;
    }
    fn apply_sync_result(
        &mut self,
        generation: u64,
        dirty: bool,
        result: anyhow::Result<(Option<Value>, Option<SecretValue>)>,
    ) {
        if self.generation != generation || self.saving {
            return;
        }
        self.loading = false;
        let Ok((parsed, raw)) = result else {
            return;
        };
        if raw.as_ref().map(SecretValue::expose_secret)
            == self.original.as_ref().map(SecretValue::expose_secret)
        {
            self.pending_remote = None;
            if self.form_error.is_some_and(SearchError::is_conflict) {
                self.form_error = None;
            }
            return;
        }
        match parsed {
            Some(data) if dirty => {
                self.pending_remote = Some(SearchSnapshot { data, raw });
                self.form_error = Some(SearchError::Conflict);
            }
            Some(data) => self.apply_snapshot(SearchSnapshot { data, raw }),
            None => {
                self.pending_remote = None;
                self.form_error = Some(SearchError::ConflictUnreadable);
            }
        }
    }
    fn discard_cached_remote(&mut self) -> bool {
        if self.saving {
            return false;
        }
        let Some(latest) = self.pending_remote.take() else {
            return false;
        };
        self.bump_generation();
        self.loading = false;
        self.apply_snapshot(latest);
        true
    }
    fn dirty(&self, cx: &App) -> bool {
        let (Some(data), Some(baseline)) = (&self.data, &self.baseline) else {
            return false;
        };
        let mut candidate = data.clone();
        if let Some(key) = self.field()
            && let Some(input) = &self.input
        {
            candidate[key] = input.read(cx).value().trim().into();
        }
        &candidate != baseline
    }
    fn provider(&self) -> &str {
        let value = self
            .data
            .as_ref()
            .and_then(|v| v["provider"].as_str())
            .unwrap_or("free");
        if value == "auto" { "free" } else { value }
    }
    fn field(&self) -> Option<&'static str> {
        match self.provider() {
            "tavily" | "brave" | "hybrid" => Some("apiKey"),
            "searxng" => Some("endpoint"),
            _ => None,
        }
    }
    fn take_input(&mut self, cx: &App) {
        if let Some(key) = self.field()
            && let Some(input) = &self.input
            && let Some(config) = self.data.as_mut()
        {
            config[key] = input.read(cx).value().trim().into();
        }
    }
    fn switch(&mut self, id: &str, cx: &App) {
        if self.saving || id == self.provider() {
            return;
        }
        self.take_input(cx);
        let old = self.provider().to_owned();
        if let Some(config) = self.data.as_mut() {
            let before = json!({"apiKey":config["apiKey"],"endpoint":config["endpoint"]});
            if !config["providerConfigs"].is_object() {
                config["providerConfigs"] = json!({})
            }
            config["providerConfigs"][&old] = before;
            let target = config["providerConfigs"][id].clone();
            config["provider"] = id.into();
            for key in ["apiKey", "endpoint"] {
                config[key] = target[key].as_str().unwrap_or("").into();
            }
        }
        self.input = None;
        if self.form_error.is_some_and(|err| !err.is_conflict()) {
            self.form_error = None;
        }
    }
}
impl Workspace {
    pub(super) fn needs_search_initial_load(&self) -> bool {
        let state = &self.settings.advanced.search;
        state.data.is_none() && !state.loading && !state.failed
    }
    pub(crate) fn clear_search_settings(&mut self) {
        let generation = self.settings.advanced.search.generation.wrapping_add(1);
        self.settings.advanced.search = Search {
            generation,
            ..Default::default()
        };
    }
    pub(super) fn sync_search_settings(&mut self, cx: &mut Context<Self>) {
        let state = &self.settings.advanced.search;
        if state.saving || state.loading {
            return;
        }
        if state.data.is_none() {
            if !state.failed
                || state
                    .last_fetch_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
            {
                self.fetch_search_settings(cx);
            }
            return;
        }
        if state
            .last_fetch_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        let dirty_before = state.dirty(cx);
        let generation = state.generation;
        let state = &mut self.settings.advanced.search;
        state.loading = true;
        state.last_fetch_at = Some(Instant::now());
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let raw = core
                    .read_credential(credential_key(CONFIG_ACCOUNT, None)?)
                    .await?;
                let parsed = parse_search_config(raw.as_ref()).ok();
                Ok((parsed, raw))
            },
            move |s, result, cx| {
                let dirty = dirty_before || s.settings.advanced.search.dirty(cx);
                s.settings
                    .advanced
                    .search
                    .apply_sync_result(generation, dirty, result);
            },
        )
    }
    pub(super) fn fetch_search_settings(&mut self, cx: &mut Context<Self>) {
        self.clear_search_settings();
        let state = &mut self.settings.advanced.search;
        state.loading = true;
        state.last_fetch_at = Some(Instant::now());
        let generation = state.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let raw = core
                    .read_credential(credential_key(CONFIG_ACCOUNT, None)?)
                    .await?;
                let data = parse_search_config(raw.as_ref())?;
                Ok((data, raw))
            },
            move |s, result, _| {
                let state = &mut s.settings.advanced.search;
                if state.generation != generation {
                    return;
                }
                state.loading = false;
                match result {
                    Ok((data, raw)) => state.apply_snapshot(SearchSnapshot { data, raw }),
                    Err(_) => state.failed = true,
                }
            },
        )
    }
    fn discard_search_changes(&mut self, cx: &mut Context<Self>) {
        if self.settings.advanced.search.discard_cached_remote() {
            cx.notify();
        }
    }
    fn save_search(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.advanced.search;
        if state.saving {
            return;
        }
        state.take_input(cx);
        let Some(data) = &state.data else { return };
        if state.field() == Some("apiKey")
            && data["apiKey"].as_str().is_none_or(|v| v.trim().is_empty())
        {
            self.settings.advanced.search.form_error = Some(SearchError::MissingApiKey);
            cx.notify();
            return;
        }
        if state.field() == Some("endpoint")
            && !url::Url::parse(data["endpoint"].as_str().unwrap_or("")).is_ok_and(|url| {
                matches!(url.scheme(), "https" | "http")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            })
        {
            self.settings.advanced.search.form_error = Some(SearchError::InvalidEndpoint);
            cx.notify();
            return;
        }
        state.form_error = None;
        let saved_data = data.clone();
        let next = SecretValue::new(data.to_string());
        let before = state.original.clone();
        let generation = state.bump_generation();
        state.loading = false;
        state.saving = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let key = credential_key(CONFIG_ACCOUNT, None)?;
                let current = core.read_credential(key.clone()).await?;
                if current.as_ref().map(SecretValue::expose_secret)
                    != before.as_ref().map(SecretValue::expose_secret)
                {
                    let latest = parse_search_config(current.as_ref())
                        .ok()
                        .map(|data| SearchSnapshot { data, raw: current });
                    return Ok(SaveSearchOutcome::Conflict(latest));
                }
                core.set_credential(key, SecretValue::new(next.expose_secret()))
                    .await?;
                Ok(SaveSearchOutcome::Saved(next))
            },
            move |s, result, cx| {
                let state = &mut s.settings.advanced.search;
                if generation != state.generation {
                    return;
                }
                state.saving = false;
                match result {
                    Ok(SaveSearchOutcome::Saved(value)) => {
                        state.original = Some(value);
                        state.baseline = Some(saved_data);
                        state.pending_remote = None;
                        state.form_error = None;
                        s.toast(s.t("common.saved"), false, cx)
                    }
                    Ok(SaveSearchOutcome::Conflict(latest)) => {
                        state.form_error = Some(if latest.is_some() {
                            SearchError::Conflict
                        } else {
                            SearchError::ConflictUnreadable
                        });
                        state.pending_remote = latest;
                    }
                    Err(_) => {
                        state.form_error = Some(SearchError::SaveFailed);
                    }
                }
            },
        );
        cx.notify()
    }
    pub(super) fn search_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let state = &mut self.settings.advanced.search;
        if state.failed {
            return self.group_card("").child(self.empty_failed(
                "search-settings-failed",
                EmptySize::Card,
                ErrorScope::Settings,
                "",
                false,
                self.click(cx, |s, _, cx| s.fetch_search_settings(cx)),
            ));
        }
        let Some(data) = &state.data else {
            return self
                .group_card("settings.advancedPages.webSearchTitle")
                .child(crate::skeleton::settings_rows_sized(
                    "search-settings-skel",
                    p,
                    2,
                    42.,
                    12.,
                    4.,
                ));
        };
        if state.input.is_none()
            && let Some(field) = state.field()
        {
            let value = data[field].as_str().unwrap_or("").to_owned();
            state.input = Some(cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(value)
                    .masked(field == "apiKey")
            }));
        }
        let state = &self.settings.advanced.search;
        let current = state.provider();
        let options: Vec<_> = PROVIDERS
            .iter()
            .map(|id| {
                let title = match *id {
                    "free" => self.t("desktop.searchFree"),
                    "hybrid" => self.t("desktop.searchHybrid"),
                    "off" => self.t("desktop.searchOff"),
                    "free_serp" => "FreeSerp".into(),
                    "bing" => "Bing (RSS)".into(),
                    "searxng" => "SearXNG".into(),
                    "brave" => "Brave Search".into(),
                    _ => "Tavily".into(),
                };
                (title, *id == current)
            })
            .collect();
        let selected = options
            .iter()
            .find(|v| v.1)
            .unwrap_or(&options[0])
            .0
            .clone();
        let picker = self.picker("search-provider", selected, options, cx, |s, i, _, cx| {
            s.settings.advanced.search.switch(PROVIDERS[i], cx);
            cx.notify()
        });
        let save_label = self.t("channelEditor.save");
        let save_name = self.t(if state.saving {
            "common.saving"
        } else {
            "channelEditor.save"
        });
        let hybrid_block = (current == "hybrid").then(|| {
            col()
                .pt(dp(10.))
                .gap(dp(10.))
                .child(paragraph(self.t("desktop.searchCaution"), 13., p.muted))
                .child(
                    row().child(
                        p.button("details", self.t("desktop.details"))
                            .child(icon("external", 12., p.muted))
                            .on_press(self.click(cx, |_, _, cx| {
                                cx.open_url("https://api-docs.deepseek.com/guides/search/")
                            })),
                    ),
                )
        });
        let input_block = state.input.as_ref().map(|input| {
            let secret = state.field() == Some("apiKey");
            let title = if !secret {
                "SearXNG URL"
            } else if current == "hybrid" {
                "DeepSeek API Key"
            } else {
                "API Key"
            };
            col()
                .pt(dp(10.))
                .gap(dp(10.))
                .child(label(title, 13., p.text))
                .child(
                    Input::new(input)
                        .disabled(state.saving)
                        .rounded(radius::inner(radius::CARD, 16.))
                        .h(dp(37.))
                        .when(secret, |i| i.mask_toggle()),
                )
                .when(!secret, |d| {
                    d.child(paragraph(self.t("desktop.searchEndpoint"), 12., p.muted))
                })
        });
        self.group_card("settings.advancedPages.webSearchTitle")
            .child(self.setting("desktop.searchProvider", "", picker))
            .child(crate::motion::Disclosure {
                id: "search-hybrid-caution".into(),
                body: hybrid_block,
            })
            .child(crate::motion::Disclosure {
                id: "search-provider-input".into(),
                body: input_block,
            })
            .child(crate::motion::Disclosure {
                id: "search-form-error".into(),
                body: (state.form_error.is_some() || state.pending_remote.is_some()).then(|| {
                    let message = state.form_error.map(|err| self.t(err.key()));
                    let has_cached_latest = state.pending_remote.is_some();
                    row()
                        .w_full()
                        .pt(dp(8.))
                        .gap(dp(10.))
                        .when_some(message, |d, err| {
                            d.child(paragraph(err, 12.5, p.red).flex_1())
                        })
                        .when(has_cached_latest, |d| {
                            d.child(
                                p.button("discard-search-changes", self.t("desktop.discard"))
                                    .when_else(
                                        state.saving,
                                        |d| d.opacity(0.6).cursor_default(),
                                        |d| {
                                            d.on_press(self.click(cx, |s, _, cx| {
                                                s.discard_search_changes(cx);
                                            }))
                                        },
                                    ),
                            )
                        })
                }),
            })
            .child(
                row().pt(dp(10.)).justify_end().child(
                    p.morph(
                        "save-search-morph",
                        p.solid("save-search", p.ink)
                            .named(save_name)
                            .when_else(
                                state.saving,
                                |d| d.opacity(0.6).cursor_default(),
                                |d| d.on_press(self.click(cx, |s, _, cx| s.save_search(cx))),
                            ),
                        save_label,
                        p.bg,
                    )
                    .pad_x(16.)
                    .busy(state.saving),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Search,SearchError,SearchSnapshot,SecretValue};
    use serde_json::{json,Value};

    fn snapshot(provider: &str, api_key: &str) -> (Value, SecretValue) {
        let data = json!({
            "provider": provider,
            "apiKey": api_key,
            "endpoint": "",
        });
        let raw = SecretValue::new(data.to_string());
        (data, raw)
    }

    #[test]
    fn sync_conflict_caches_latest_preserves_local_and_discards_without_refetch() {
        let (local_data, local_raw) = snapshot("tavily", "sk-old");
        let mut state = Search::default();
        state.apply_snapshot(SearchSnapshot {
            data: local_data.clone(),
            raw: Some(local_raw.clone()),
        });
        let generation = state.generation;

        // Simulate unsaved local edit
        state.data = Some(json!({
            "provider": "tavily",
            "apiKey": "sk-local-draft",
            "endpoint": "",
        }));

        // External update arrives while dirty: local draft stays, latest is cached
        let (remote_data, remote_raw) = snapshot("brave", "sk-remote");
        state.loading = true;
        state.apply_sync_result(
            generation,
            true,
            Ok((Some(remote_data.clone()), Some(remote_raw.clone()))),
        );
        assert!(!state.loading);
        assert_eq!(state.form_error, Some(SearchError::Conflict));
        assert_eq!(state.data.as_ref().unwrap()["apiKey"], "sk-local-draft");
        assert_eq!(state.original.as_ref(), Some(&local_raw));
        assert_eq!(
            state.pending_remote.as_ref().and_then(|s| s.raw.as_ref()),
            Some(&remote_raw)
        );

        // Stale sync callback with outdated generation is rejected
        let (stale_data, stale_raw) = snapshot("free", "");
        state.loading = true;
        state.apply_sync_result(
            generation.wrapping_sub(1),
            false,
            Ok((Some(stale_data), Some(stale_raw))),
        );
        assert!(state.loading);
        assert_eq!(state.form_error, Some(SearchError::Conflict));
        assert_eq!(
            state.pending_remote.as_ref().and_then(|s| s.raw.as_ref()),
            Some(&remote_raw)
        );

        // Read failure (e.g. locked keychain) never clears cached draft or conflict
        state.apply_sync_result(generation, true, Err(anyhow::anyhow!("locked")));
        assert!(!state.loading);
        assert_eq!(state.form_error, Some(SearchError::Conflict));
        assert_eq!(state.data.as_ref().unwrap()["apiKey"], "sk-local-draft");
        assert_eq!(state.original.as_ref(), Some(&local_raw));

        // Explicit discard applies cached latest snapshot immediately and bumps generation
        assert!(state.discard_cached_remote());
        assert_eq!(state.generation, generation.wrapping_add(1));
        assert_eq!(state.data, Some(remote_data.clone()));
        assert_eq!(state.baseline, Some(remote_data));
        assert_eq!(state.original, Some(remote_raw));
        assert!(state.pending_remote.is_none());
        assert!(state.form_error.is_none());
    }

    #[test]
    fn sync_unreadable_external_config_preserves_local_without_discard_target() {
        let (local_data, local_raw) = snapshot("tavily", "sk-old");
        let mut state = Search::default();
        state.apply_snapshot(SearchSnapshot {
            data: local_data.clone(),
            raw: Some(local_raw.clone()),
        });
        let generation = state.generation;
        state.loading = true;
        state.apply_sync_result(
            generation,
            false,
            Ok((None, Some(SecretValue::new("{bad json")))),
        );
        assert_eq!(state.form_error, Some(SearchError::ConflictUnreadable));
        assert!(state.pending_remote.is_none());
        assert_eq!(state.data, Some(local_data));
        assert_eq!(state.original, Some(local_raw));
        assert!(!state.discard_cached_remote());
    }
}
