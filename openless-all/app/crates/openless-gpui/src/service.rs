use anyhow::Result;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use openless_core::{
    ActivityDay, ChannelKind, ChannelSummary, CorrectionRule, CredentialsStatus, DictationSession,
    DictionaryEntry, HistorySource, LocalAsrModel, LocalAsrRuntime, MarketplaceListItem,
    MarketplaceQuery, OpenLessBackend, app_style_routing::AppStyleRouting, style_packs::StylePack,
};
use std::collections::BTreeMap;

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
            Self::Styles => "style.title",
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
    pub groups: Vec<openless_core::VocabPreset>,
    pub active_group: Option<String>,
    pub templates: Vec<openless_core::VocabPreset>,
    pub suggestions: Vec<(String, String, String)> ,
    pub usage: Vec<openless_core::usage_ledger::UsageRecord>,
    pub today: (usize, usize, u64),
    pub words: Vec<DictionaryEntry>,
    pub rules: Vec<CorrectionRule>,
    pub packs: Vec<StylePack>,
    pub routing: Option<AppStyleRouting>,
    pub marketplace: Vec<MarketplaceListItem>,
    pub languages: Vec<String>,
    pub selected_language: String,
    pub credentials: Option<CredentialsStatus>,
    pub channels: Vec<(ChannelKind, ChannelSummary)>,
    pub models: Vec<LocalAsrModel>,
    pub microphones: Vec<String>,
}

impl Data {
    pub async fn load(backend: &OpenLessBackend, page: Page, query: String, newest:bool) -> Result<Self> {
        let mut data = Self::default();
        match page {
            Page::Guide => {}
            Page::Sync => data.sync = Some(backend.cloud_sync_e2ee_status()?),
            Page::Overview => {
                data.history = backend.list_history()?;
                let today = Local::now().date_naive();
                for session in &data.history {
                    let Ok(date) = DateTime::parse_from_rfc3339(&session.created_at) else {
                        continue;
                    };
                    if date.with_timezone(&Local).date_naive() >= today {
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
                        data.apps = apps;
                    }
                    Err(_) => data.apps_failed = true,
                }
                data.credentials = backend.get_credentials_status().await.ok();
            }
            Page::Usage => {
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
                data.packs = backend.list_style_packs(&backend.get_preferences().active_style_pack_id)
                    .unwrap_or_default();
                if page == Page::QuickNote {
                    data.history
                        .retain(|entry| entry.source == HistorySource::QuickNote);
                }
            }
            Page::Vocabulary => {
                data.words = backend.list_vocabulary()?;
                (data.active_group, data.groups) = backend.vocabulary_groups()?;
                if let Some(group) = data.groups.iter().find(|group| Some(&group.id) == data.active_group.as_ref()) {
                    data.words = group.phrases.iter().map(|phrase| DictionaryEntry {
                        id: phrase.clone(), phrase: phrase.clone(), enabled: true, hits: 0,
                        note: None, created_at: String::new(),
                    }).collect();
                }
                let presets = backend.list_vocabulary_presets()?;
                data.templates = openless_core::vocabulary::resolve_vocab_presets(&presets);
                data.templates.retain(|template| !data.groups.iter().any(|g| g.id == template.id));
            }
            Page::Corrections => {
                data.rules = backend.list_correction_rules()?;
                data.suggestions = backend.pending_corrections().into_iter()
                    .map(|item| (item.id, item.pattern, item.replacement)).collect();
            }
            Page::Styles | Page::AppStyles => {
                data.packs =
                    backend.list_style_packs(&backend.get_preferences().active_style_pack_id)?;
                if page == Page::AppStyles {
                    data.routing = Some(backend.app_style_routing()?);
                }
            }
            Page::Marketplace => {
                data.marketplace = backend
                    .services()
                    .marketplace
                    .list(MarketplaceQuery {
                        query: (!query.is_empty()).then_some(query),
                        sort: Some(if newest { "new" } else { "popular" }.into()),
                        limit: Some(50),
                    })
                    .await?;
            }
            Page::Ask => {}
            Page::Translation => {
                data.packs = backend.list_style_packs(&backend.get_preferences().active_style_pack_id)?;
                (data.languages, data.selected_language) = backend.list_translation_targets();
            }
            Page::Services => {
                data.credentials = Some(backend.get_credentials_status().await?);
                for kind in [ChannelKind::Asr, ChannelKind::Llm] {
                    let channels = backend.list_channels(kind).await?;
                    data.channels
                        .extend(channels.into_iter().map(|channel| (kind, channel)));
                }
            }
            Page::Models => {
                let engine = &backend.services().local_asr;
                #[cfg(target_os = "windows")]
                let runtimes = [LocalAsrRuntime::Foundry, LocalAsrRuntime::SherpaOnnx];
                #[cfg(target_os = "macos")]
                let runtimes = [LocalAsrRuntime::Generic, LocalAsrRuntime::SherpaOnnx];
                #[cfg(target_os = "linux")]
                let runtimes = [LocalAsrRuntime::SherpaOnnx];
                let mut failure = None;
                for runtime in runtimes {
                    match engine.list_models(runtime).await {
                        Ok(models) => data.models.extend(models),
                        Err(error) => failure = Some(error),
                    }
                }
                if data.models.is_empty() {
                    if let Some(error) = failure {
                        return Err(error.into());
                    }
                }
            }
            Page::Settings => {
                data.microphones = backend
                    .services()
                    .platform
                    .microphone_devices()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|device| device.name)
                    .collect();
            }
        }
        if matches!(page, Page::Guide | Page::Settings) {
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
