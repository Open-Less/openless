use anyhow::Result;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use openless_core::{
    ActivityDay, ChannelKind, ChannelSummary, CorrectionRule, CredentialsStatus, DictationSession,
    DictionaryEntry, HistorySource, LocalAsrModel, LocalAsrRuntime, MarketplaceListItem,
    MarketplaceQuery, OpenLessBackend, app_style_routing::AppStyleRouting, style_packs::StylePack,
};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Guide,
    Sync,
    Overview,
    Usage,
    History,
    Vocabulary,
    Styles,
    Marketplace,
    AppStyles,
    Ask,
    Corrections,
    Translation,
    QuickNote,
    Services,
    Models,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Guide => "desktopGuide.title",
            Self::Sync => "cloudSyncE2ee.title",
            Self::Overview => "overview.title",
            Self::Usage => "shell.footer.usage",
            Self::History => "history.title",
            Self::Vocabulary => "vocab.title",
            Self::Styles => "style.pack.title",
            Self::Marketplace => "marketplace.title",
            Self::AppStyles => "appStyles.title",
            Self::Ask => "nav.selectionAsk",
            Self::Corrections => "nav.corrections",
            Self::Translation => "translation.title",
            Self::QuickNote => "quickNote.title",
            Self::Services => "modal.sections.services",
            Self::Models => "modal.serviceViews.models",
            Self::Settings => "settings.title",
        }
    }
}

#[derive(Default)]
pub struct Data {
    pub sync: Option<openless_core::cloud_sync_e2ee::EncryptedSyncStatus>,
    pub mic: Option<openless_core::PermissionState>,
    pub accessibility: Option<openless_core::PermissionState>,
    pub history: Vec<DictationSession>,
    pub activity: BTreeMap<NaiveDate, ActivityDay>,
    pub apps: Vec<(String, u32)>,
    pub apps_failed: bool,
    pub app_icons: BTreeMap<String, std::path::PathBuf>,
    pub groups: Vec<openless_core::VocabPreset>,
    pub active_group: Option<String>,
    pub templates: Vec<openless_core::VocabPreset>,
    pub suggestions: Vec<(String, String, String)>,
    pub usage: Vec<openless_core::usage_ledger::UsageRecord>,
    pub today: (usize, usize, u64),
    pub words: Vec<DictionaryEntry>,
    pub rules: Vec<CorrectionRule>,
    pub packs: Vec<StylePack>,
    pub routing: Option<AppStyleRouting>,
    pub marketplace: Vec<MarketplaceListItem>,
    pub account_status: BTreeMap<String, openless_core::siwc::SiwcStatus>,
    pub suite_voice: Option<String>,
    pub market_auth: bool,
    pub liked: std::collections::HashSet<String>,
    pub languages: Vec<String>,
    pub selected_language: String,
    pub credentials: Option<CredentialsStatus>,
    pub channels: Vec<(ChannelKind, ChannelSummary)>,
    pub active_omni: String,
    pub models: Vec<LocalAsrModel>,
    pub model_runtimes: Vec<openless_core::domains::LocalAsrRuntimeStatus>,
    pub experimental_models: Vec<openless_core::experimental_asr::ExperimentalAsrStatus>,
    pub microphones: Vec<String>,
    pub hotkey_status: Option<openless_core::HotkeyStatus>,
    pub settings_latency: Vec<(&'static str, u128)>,
    pub expression_directions: Option<Vec<String>>,
    pub search_provider: Option<(openless_core::web_search::SearchProvider, String, bool)>,
    pub intent: Option<String>,
}

impl Data {
    fn read_repositories(backend: &OpenLessBackend, page: Page) -> Result<Self> {
        let mut data = Self::default();
        match page {
            Page::Guide | Page::Ask | Page::Services => {}
            Page::Sync => {
                data.sync = Some(backend.cloud_sync_e2ee_status()?);
            }
            Page::Overview => {
                data.history = backend.list_history()?;
                let today = Local::now().date_naive();
                for session in &data.history {
                    let Ok(date) = DateTime::parse_from_rfc3339(&session.created_at) else {
                        continue;
                    };
                    if date.with_timezone(&Local).date_naive() == today {
                        data.today.0 += 1;
                        data.today.1 += session.final_text.chars().count();
                        data.today.2 += session.duration_ms.unwrap_or_default();
                    }
                }
                data.activity = backend
                    .list_activity()?
                    .into_iter()
                    .filter_map(|day| {
                        let date = day.date.parse().ok()?;
                        Some((date, day))
                    })
                    .collect();
                match backend.list_activity_apps(today.year() as u32) {
                    Ok(mut apps) => {
                        apps.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                        apps.truncate(5);
                        #[cfg(target_os = "macos")]
                        for (name, _) in &apps {
                            if let Some(path) = cached_icon(backend.data_dir(), name) {
                                data.app_icons.insert(name.clone(), path);
                            }
                        }
                        data.apps = apps;
                    }
                    Err(_) => data.apps_failed = true,
                }
            }
            Page::Usage => {
                data.history = backend.list_history()?;
                if let Some(recorder) = backend.services().usage_recorder.as_ref() {
                    data.usage = recorder.snapshot()?.0;
                } else {
                    data.usage = openless_core::usage_ledger::UsageLedger::at_data_dir(
                        &backend.config().data_dir,
                    )?
                    .list()?;
                }
                data.usage
                    .sort_unstable_by_key(|row| std::cmp::Reverse(row.occurred_at_ms));
            }
            Page::History | Page::QuickNote => {
                data.history = backend.list_history()?;
                data.packs = backend
                    .list_style_packs(&backend.get_preferences().active_style_pack_id)
                    .unwrap_or_default();
                if page == Page::QuickNote {
                    data.history
                        .retain(|entry| entry.source == HistorySource::QuickNote);
                }
            }
            Page::Vocabulary => {
                data.words = backend.list_vocabulary()?;
                (data.active_group, data.groups) = backend.vocabulary_groups()?;
                if let Some(group) = data
                    .groups
                    .iter()
                    .find(|group| Some(&group.id) == data.active_group.as_ref())
                {
                    data.words = group
                        .phrases
                        .iter()
                        .map(|phrase| DictionaryEntry {
                            id: phrase.clone(),
                            phrase: phrase.clone(),
                            enabled: true,
                            hits: 0,
                            note: None,
                            created_at: String::new(),
                        })
                        .collect();
                }
                let presets = backend.list_vocabulary_presets()?;
                data.templates = openless_core::vocabulary::resolve_vocab_presets(&presets);
                data.templates
                    .retain(|template| !data.groups.iter().any(|g| g.id == template.id));
            }
            Page::Corrections => {
                data.rules = backend.list_correction_rules()?;
                data.suggestions = backend
                    .pending_corrections()
                    .into_iter()
                    .map(|item| (item.id, item.pattern, item.replacement))
                    .collect();
            }
            Page::Styles | Page::AppStyles | Page::Marketplace | Page::Translation => {
                data.packs =
                    backend.list_style_packs(&backend.get_preferences().active_style_pack_id)?;
                if page == Page::AppStyles {
                    data.routing = Some(backend.app_style_routing()?);
                } else if page == Page::Translation {
                    (data.languages, data.selected_language) = backend.list_translation_targets();
                }
            }
            Page::Models if cfg!(target_os = "macos") => {
                if let Some(models) = &backend.services().experimental_asr {
                    data.experimental_models = models.status()?;
                }
            }
            Page::Models => {
                // Both futures inspect the model store synchronously before awaiting
                // native adapters. Drive those mixed reads on the blocking pool.
                let runtime_handle = tokio::runtime::Handle::current();
                let engine = &backend.services().local_asr;
                #[cfg(target_os = "windows")]
                let runtimes = [LocalAsrRuntime::Foundry, LocalAsrRuntime::SherpaOnnx];
                #[cfg(target_os = "macos")]
                let runtimes = [LocalAsrRuntime::Generic, LocalAsrRuntime::SherpaOnnx];
                #[cfg(target_os = "linux")]
                let runtimes = [LocalAsrRuntime::SherpaOnnx];
                let mut failure = None;
                for runtime in runtimes {
                    match runtime_handle.block_on(engine.list_models(runtime)) {
                        Ok(models) => data.models.extend(models),
                        Err(error) => failure = Some(error),
                    }
                    if let Ok(status) = runtime_handle.block_on(engine.runtime_status(runtime)) {
                        data.model_runtimes.push(status);
                    }
                }
                if data.models.is_empty()
                    && let Some(error) = failure
                {
                    return Err(error.into());
                }
            }
            Page::Settings => {
                let started = std::time::Instant::now();
                data.packs = backend
                    .list_style_packs(&backend.get_preferences().active_style_pack_id)
                    .unwrap_or_default();
                data.expression_directions =
                    backend
                        .expression_profile_directions()
                        .ok()
                        .map(|directions| {
                            directions
                                .into_iter()
                                .filter_map(|direction| {
                                    let feature = serde_json::to_value(direction.feature).ok()?;
                                    let suffix = if direction.direction > 0 {
                                        "More"
                                    } else {
                                        "Less"
                                    };
                                    Some(format!(
                                        "settings.expressionLearning.{}{suffix}",
                                        feature.as_str()?
                                    ))
                                })
                                .collect()
                        });
                data.intent = load_entry_settings(backend.data_dir())
                    .ok()
                    .and_then(|value| value.get("intentMode")?.as_str().map(str::to_owned));
                data.settings_latency
                    .push(("modal.sections.general", started.elapsed().as_millis()));
            }
        }
        Ok(data)
    }

    pub async fn load(
        backend: &Arc<OpenLessBackend>,
        page: Page,
        query: String,
        sort: &'static str,
        settings_target: &'static str,
    ) -> Result<Self> {
        let mut data = if matches!(page, Page::Guide | Page::Ask | Page::Services) {
            Self::default()
        } else {
            let backend = backend.clone();
            tokio::task::spawn_blocking(move || Self::read_repositories(&backend, page)).await??
        };
        match page {
            Page::Guide | Page::Overview => {
                data.credentials = backend.get_credentials_status().await.ok();
            }
            Page::Sync => {
                data.market_auth = backend
                    .services()
                    .marketplace
                    .auth_status()
                    .await
                    .is_ok_and(|status| status.signed_in);
            }
            Page::Marketplace => {
                let market = &backend.services().marketplace;
                data.market_auth = market
                    .auth_status()
                    .await
                    .is_ok_and(|status| status.signed_in);
                if data.market_auth {
                    data.liked = market
                        .my_likes()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                }
                if sort == "mine" {
                    let search = query.to_lowercase();
                    data.marketplace = market
                        .my_packs()
                        .await?
                        .into_iter()
                        .map(|item| item.summary)
                        .filter(|s| {
                            s.name.to_lowercase().contains(&search)
                                || s.tags.iter().any(|t| t.to_lowercase().contains(&search))
                        })
                        .collect();
                } else {
                    data.marketplace = market
                        .list(MarketplaceQuery {
                            query: (!query.is_empty()).then_some(query),
                            sort: Some(if sort == "new" { "new" } else { "popular" }.into()),
                            limit: Some(50),
                        })
                        .await?;
                    if sort == "liked" {
                        data.marketplace
                            .retain(|item| data.liked.contains(&item.id));
                    }
                }
            }
            Page::Services => {
                data.credentials = Some(backend.get_credentials_status().await?);
                data.active_omni = backend
                    .active_provider(openless_core::ProviderSlot::Omni)
                    .await
                    .unwrap_or_default();
                let suite_key = openless_core::credential_accounts::credential_key(
                    openless_core::deepseek_suite::CONFIG_ACCOUNT,
                    None,
                )?;
                if let Some(value) = backend.read_credential(suite_key).await? {
                    data.suite_voice = Some(
                        openless_core::deepseek_suite::DeepSeekSuiteConfig::parse(
                            value.expose_secret(),
                        )?
                        .voice,
                    );
                }
                for kind in [ChannelKind::Asr, ChannelKind::Llm] {
                    let channels = backend.list_channels(kind).await?;
                    for channel in channels
                        .iter()
                        .filter(|c| c.provider_type == openless_core::siwc::PROVIDER_ID)
                    {
                        if let Ok(service) = backend.siwc_service() {
                            if let Ok(status) = service.status(&channel.id).await {
                                data.account_status.insert(channel.id.clone(), status);
                            }
                        }
                    }
                    data.channels
                        .extend(channels.into_iter().map(|channel| (kind, channel)));
                }
            }
            Page::Settings => {
                let started = std::time::Instant::now();
                data.hotkey_status = backend.services().platform.hotkey_status().await.ok();
                data.settings_latency
                    .push(("modal.sections.shortcuts", started.elapsed().as_millis()));
                let started = std::time::Instant::now();
                if matches!(settings_target, "webSearch" | "startupDiagnostics")
                    && let Ok(Ok(config)) = tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        search_config(backend),
                    )
                    .await
                {
                    data.search_provider =
                        Some((config.provider, config.endpoint, !config.api_key.is_empty()));
                }
                data.settings_latency.push((
                    "settings.advancedPages.webSearchTitle",
                    started.elapsed().as_millis(),
                ));
                let started = std::time::Instant::now();
                if matches!(settings_target, "recording" | "startupDiagnostics") {
                    data.microphones = tokio::time::timeout(
                        std::time::Duration::from_secs(4),
                        backend.services().platform.microphone_devices(),
                    )
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|device| device.name)
                    .collect();
                }
                data.settings_latency.push((
                    "settings.recording.microphoneLabel",
                    started.elapsed().as_millis(),
                ));
            }
            _ => {}
        }
        if page == Page::Guide
            || (page == Page::Settings
                && matches!(
                    settings_target,
                    "privacy" | "recording" | "shortcuts" | "startupDiagnostics"
                ))
        {
            let platform = &backend.services().platform;
            data.mic = platform
                .microphone_permission()
                .await
                .ok()
                .map(|status| status.microphone);
            data.accessibility = platform
                .accessibility_permission()
                .await
                .ok()
                .map(|status| status.accessibility);
        }
        Ok(data)
    }
}

// The desktop host indexes its PNG cache by the SHA-256 of the display name.
#[cfg(target_os = "macos")]
fn cached_icon(root: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    use std::fmt::Write;
    unsafe extern "C" {
        fn CC_SHA256(data: *const std::ffi::c_void, len: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0u8; 32];
    let len = u32::try_from(name.len()).ok()?;
    // CommonCrypto reads exactly len bytes and writes a 32-byte digest synchronously.
    unsafe {
        CC_SHA256(name.as_ptr().cast(), len, digest.as_mut_ptr());
    }
    let mut key = String::with_capacity(68);
    for byte in digest {
        write!(key, "{byte:02x}").ok()?;
    }
    let file = root.join("activity-app-icons").join(format!("{key}.png"));
    let meta = file.symlink_metadata().ok()?;
    (meta.is_file() && meta.len() <= 128 * 1024).then_some(file)
}

pub(crate) fn search_key() -> Result<openless_core::CredentialKey> {
    Ok(openless_core::CredentialKey::new(
        openless_core::CredentialNamespace::Application,
        None,
        openless_core::web_search::CONFIG_ACCOUNT,
    )?)
}

pub(crate) async fn search_config(
    backend: &OpenLessBackend,
) -> Result<openless_core::web_search::WebSearchConfig> {
    match backend.read_credential(search_key()?).await? {
        None => Ok(Default::default()),
        Some(value) => Ok(serde_json::from_str(value.expose_secret())?),
    }
}

pub(crate) fn load_entry_settings(root: &std::path::Path) -> Result<serde_json::Value> {
    let mut value = match std::fs::read(root.join("ask-entry-settings.json")) {
        Ok(data) => serde_json::from_slice::<serde_json::Value>(&data)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(err) => return Err(err.into()),
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("Invalid Ask settings"))?;
    object
        .entry("intentMode")
        .or_insert(serde_json::json!("semanticHybrid"));
    object
        .entry("autoVoiceOnOpen")
        .or_insert(serde_json::json!(true));
    Ok(value)
}
