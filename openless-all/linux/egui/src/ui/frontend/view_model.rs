use openless_linux_egui::Lang;

#[derive(
    Clone, serde::Serialize, serde::Deserialize, Copy, Debug, Default, PartialEq, Eq, Hash,
)]
pub enum Page {
    #[default]
    Overview,
    History,
    QuickNote,
    Vocab,
    Style,
    Marketplace,
    SelectionAsk,
    Translation,
    Corrections,
    Settings,
}

/// Apply an adjacent swap only while its observed identities still match.
pub fn move_channel(ids: &mut [String], channel_id: &str, neighbor_id: &str, delta: isize) -> bool {
    if !matches!(delta, -1 | 1) {
        return false;
    }
    let Some(index) = ids.iter().position(|id| id == channel_id) else {
        return false;
    };
    let Some(target) = index
        .checked_add_signed(delta)
        .filter(|target| *target < ids.len())
    else {
        return false;
    };
    if ids[target] != neighbor_id {
        return false;
    }
    ids.swap(index, target);
    true
}

/// User interactions emitted by the egui frontend for host dispatch.
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub enum FrontendAction {
    Navigate(Page),
    ToggleSettings,
    CloseSettings,
    MarketplaceSearch(String),
    MarketplaceSort(MarketplaceSort),
    MarketplaceRefresh,
    MarketplaceMyPacks,
    MarketplaceUploadOpen {
        origin_pack_id: Option<String>,
        target_name: Option<String>,
    },
    MarketplaceUploadSelect(usize),
    MarketplaceUploadConfirm,
    MarketplaceUploadCancel,
    MarketplaceWithdrawRequest(usize),
    MarketplaceWithdrawConfirm,
    MarketplaceWithdrawCancel,
    MarketplaceAuthStart,
    MarketplaceAuthOpenBrowser,
    MarketplaceAuthCopyCode,
    MarketplaceAuthCancel,
    MarketplaceDetail(usize),
    MarketplaceCloseDetail,
    MarketplaceDownload(usize),
    MarketplaceInstall(usize),
    MarketplaceToggleLike(usize),
    MarketplaceCloseMine,
    /// Requests the next page for `collection` starting at `offset`.
    LoadMore {
        collection: super::paging::Collection,
        offset: usize,
    },
    HistorySelect(usize),
    HistoryRefresh,
    QuickNoteToggle,
    HistoryRequestClear,
    HistoryRequestDelete(String),
    HistoryConfirmAction,
    HistoryCancelConfirm,
    HistoryExport(String),
    HistoryRetranscribe(String),
    HistoryRepolishOpen(usize),
    HistoryRepolishClose,
    HistoryRepolish(String, Option<usize>),
    HistoryPlay(String),
    HistoryPauseToggle,
    HistorySeek(u64),
    VocabAddPhrase(String),
    VocabFilter(usize),
    VocabSearch(String),
    VocabRemovePhrase(usize),
    VocabTogglePhrase(usize),
    VocabRefresh,
    VocabAddRule {
        pattern: String,
        replacement: String,
    },
    VocabRemoveRule(usize),
    VocabToggleRule(usize),
    VocabApplyPreset(usize),
    VocabCreatePreset {
        name: String,
        phrases: String,
    },
    StyleActivate(usize),
    QuickNoteShortcutHidden(bool),
    StyleChooseIcon(usize),
    StyleResetIcon(usize),
    StyleExport(usize),
    StylePublishMarketplace,
    StyleEdit(usize),
    StyleResetBuiltin,
    StyleDeleteImported,
    StyleRevertDraft,
    StyleSaveEditor {
        name: String,
        description: String,
        prompt: String,
        selection_prompt: String,
        voice_edit_prompt: String,
        tags: String,
        author: String,
        version: String,
        model: String,
        compatible_version: String,
        examples: Vec<openless_core::StylePackExample>,
    },
    StyleCloseEditor,
    StyleNewPack,
    StyleImport,
    SelectionAskToggleHistory,
    TranslationToggleLanguage(String),
    TranslationSetTarget(String),
    SettingsToggle(SettingsField),
    SettingsAudioDsp(openless_core::AudioDspConfig),
    SettingsCombo(SettingsComboField, usize),
    SettingsText(SettingsTextField, String),
    SettingsAction(SettingsActionField),
    SettingsSection(SettingsSection),
    SettingsServicesView(usize),
    SettingsChannelToggle(usize),
    SettingsChannelValidate(usize),
    SettingsChannelDelete(usize),
    SettingsChannelDraft,
    /// Selects a channel by index in `channels` and opens its provider editor.
    SettingsChannelSelect(usize),
    SettingsChannelMove {
        channel_id: String,
        neighbor_id: String,
        delta: isize,
    },
    SettingsChannelProviderType {
        channel_id: String,
        provider_type: String,
    },
    SettingsChannelActivate(usize),
    SettingsProviderField(SettingsProviderField, String),
    SettingsProviderSave,
    SettingsSiwc {
        action: String,
        registration_id: Option<String>,
    },
    SettingsOmni(openless_linux_egui::omni_settings::OmniAction),
    SettingsCloudSync(openless_linux_egui::cloud_sync_ui::CloudSyncAction),
    SettingsTypography(openless_linux_egui::typography::TypographyField),
    SettingsProviderClearSecrets,
    SettingsProviderModels,
    /// Selects a fetched model and persists it to the channel.
    SettingsProviderModelSelected(String),
    SettingsProviderModelCustom(bool),
    SettingsProviderModelsUrl,
    SettingsProviderClose,
    ShortcutRecording(Option<ShortcutField>),
    ShortcutCaptured(ShortcutField, String, Vec<String>),
    ShortcutDisable(ShortcutField),
    ShortcutReset(ShortcutField),
    StyleHotkeyDraft(bool),
    StyleHotkeyDraftPack(usize),
    StyleHotkeyRemove(usize),
    StyleHotkeyRepack(usize, usize),
    OverviewRefresh,
    /// Overview: period toggle (0 = last 7 days, 1 = last 30 days).
    OverviewPeriod(usize),
    /// Overview: metric toggle (0 = count, 1 = chars, 2 = duration).
    OverviewMetric(usize),
    DismissRuntimeWarning,
    WindowClose,
    WindowMaximize,
    WindowMinimize,
    SidebarToggleStyle,
    SidebarToggleTools,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarketplaceSort {
    #[default]
    Popular,
    New,
    Liked,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct MarketplacePack {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub mode: String,
    pub author: String,
    pub origin_author_login: Option<String>,
    pub tags: Vec<String>,
    pub likes: u32,
    pub downloads: u32,
    pub liked: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct MarketplaceMinePack {
    pub pack: MarketplacePack,
    /// Server lifecycle state: pending / approved / rejected / withdrawn / …
    pub state: String,
    pub updated_at: String,
}

/// Wire representation of Linux host capabilities (not OS permission grants).
#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, Default, PartialEq, Eq)]
pub enum PermissionState {
    #[default]
    Unknown,
    Granted,
    Unsupported,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct SettingsPermissions {
    pub microphone: PermissionState,
    pub accessibility: PermissionState,
    pub hotkey: PermissionState,
    pub network: PermissionState,
}

/// Runtime prompt directives assembled by Core (`preview_style_pack_runtime`).
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct StyleRuntimePreview {
    pub context_active: bool,
    pub hotword_active: bool,
    pub history_active: bool,
    pub omits_front_app: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct StylePackHotkeyRow {
    pub pack_id: String,
    pub name: String,
    pub hotkey: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutField {
    Dictation,
    Translation,
    Qa,
    QuickNote,
    SwitchStyle,
    OpenApp,
    SelectionPolish,
    StylePack(usize),
    StyleDraft,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct SettingsChannel {
    pub id: String,
    pub name: String,
    pub model: String,
    pub provider: String,
    pub provider_type: String,
    pub is_active: bool,
    pub enabled: bool,
    pub last_ok: Option<bool>,
    pub last_error: Option<String>,
    pub last_latency_ms: Option<u32>,
    pub last_check_age_seconds: Option<i64>,
}

/// Provider editor field; secret fields are write-only.
#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, PartialEq, Eq)]
pub enum SettingsProviderField {
    Name,
    Endpoint,
    Model,
    ResourceId,
    AuthMode,
    PrimarySecret,
    SecondarySecret,
    RequestFormat,
    MessagesThinking,
    MaxTokens,
    ThinkingBudget,
    ServiceTier,
    Temperature,
    ExtraHeaders,
}

/// Credential input shape driven by Core's `AuthRequirement`.
#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, PartialEq, Eq)]
pub enum SettingsProviderAuth {
    None,
    OAuth,
    Siwc,
    Volcengine,
    Xfyun,
    TencentCloud,
    Other,
    ApiKey,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct SettingsSiwcState {
    pub status: openless_core::siwc::SiwcStatus,
    pub models: Vec<openless_core::siwc::SiwcModel>,
    pub message: Option<String>,
}

/// Host-owned draft state for the open channel editor.
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct SettingsProviderEditor {
    #[serde(default)]
    pub siwc: Option<SettingsSiwcState>,
    pub channel_id: String,
    pub is_asr: bool,
    pub is_draft: bool,
    pub provider: String,
    pub provider_type: String,
    #[serde(default)]
    pub endpoint_presets: Vec<openless_core::provider_rules::ProviderEndpointPreset>,
    #[serde(default)]
    pub api_key_optional: bool,
    #[serde(default)]
    pub default_endpoint: String,
    pub name: String,
    pub endpoint: String,
    pub model: String,
    pub resource_id: String,
    pub auth_mode: String,
    pub auth: SettingsProviderAuth,
    pub primary_secret: String,
    pub secondary_secret: String,
    pub models: Vec<String>,
    pub models_loading: bool,
    pub static_models: Vec<String>,
    pub default_model: String,
    pub has_models_url: bool,
    pub custom_model: bool,
    #[serde(default)]
    pub protocol: openless_linux_egui::provider_protocol::ProviderProtocolDraft,
    pub busy: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct SettingsChannelProvider {
    pub provider_type: String,
    pub label: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Shortcuts,
    Appearance,
    Services,
    Privacy,
    Advanced,
    About,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug)]
pub enum SettingsField {
    StreamingInsert,
    StableTranscription,
    StreamingSaveClipboard,
    RestoreClipboard,
    DictationReferences,
    StartMinimized,
    LaunchAtLogin,
    AutoUpdate,
    RemoteInput,
    SilenceAutoStop,
    AudioCue,
    ShowCapsule,
    CapsuleTranscript,
    LlmThinking,
    MuteWhileRecording,
    AudioEnhancement,
    EchoCancellation,
    RecordAudioForDebug,
    PolishStrategyEnabled,
    DebugArchiveProcessed,
    DebugArchiveRaw,
    ActivityHeatmap,
    SystemProxy,
    Multimodal,
    SelectionVoiceEnabled,
    SelectionVoiceAutoIntent,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug)]
pub enum SettingsComboField {
    Language,
    Theme,
    Microphone,
    /// 胶囊样式：0 = siri（流光），1 = classic（经典药丸），2 = typeless（深色胶囊）。
    CapsuleStyle,
    CapsuleTranscriptFontSize,
    RecordingMode,
    SilenceSeconds,
    RemoteDefaultMode,
    /// 选区润色交付方式：0 = 直接替换，1 = 预览确认。
    SelectionPolishDelivery,
    /// 识别管线模式：0 = 传统（ASR + LLM 两段），1 = 多模态（单模型一步）。
    PipelineMode,
    /// 选区助手：编辑方案格式（0 = XML，1 = JSON）。
    SelectionVoicePlanFormat,
    AecReference,
    /// 日志级别：0 = info，1 = debug，2 = trace（写入 `<data_dir>/logs/level`）。
    LogLevel,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub enum SettingsTextField {
    RemotePort,
    HistoryMaxEntries,
    /// 历史保留天数（0 = 永久）。
    RetentionDays,
    /// 润色上下文窗口（分钟，0 = 关闭）。
    PolishContextWindow,
    /// 短句跳过润色的最大字数（0 = 关闭）。
    PolishSkipMaxChars,
    PolishStrategyScript,
    AudioRecordingMaxEntries,
    SelectionVoiceKeywords,
    SelectionVoiceSystemPrompt,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug)]
pub enum SettingsActionField {
    RetrySave,
    RefreshLinuxAccess,
    PreviewAudioCue,
    ResetSelectionVoicePrompt,
    ExportDiagnostics,
    CopyCertFingerprint,
    OpenGitHub,
    OpenHelp,
    OpenReleaseNotes,
    OpenFeedback,
    CopyQQ,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct VocabEntry {
    pub phrase: String,
    pub hits: usize,
    pub enabled: bool,
    pub learned: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct CorrectionRule {
    pub pattern: String,
    pub replacement: String,
    pub enabled: bool,
    pub learned: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct SavedVocabPreset {
    pub name: String,
    pub phrases: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct HistoryPlayback {
    pub id: String,
    pub position_ms: u64,
    pub total_ms: u64,
    pub paused: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub enum HistoryConfirm {
    Clear,
    Delete(String),
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct HistoryEntry {
    pub id: String,
    pub quick_note: bool,
    pub error_code: Option<String>,
    pub created_at: String,
    pub mode: OverviewMode,
    pub style_label: String,
    pub raw_transcript: String,
    pub final_text: String,
    pub duration_ms: Option<u64>,
    pub has_audio: bool,
    pub asr_provider: Option<String>,
    pub asr_model: Option<String>,
    pub asr_ms: Option<u64>,
    pub llm_provider: Option<String>,
    pub app_name: Option<String>,
    pub dictionary_count: Option<u32>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct StylePack {
    pub id: String,
    pub icon_path: Option<String>,
    pub icon_data_url: Option<String>,
    /// `raw` / `light` / `structured` / `formal`; picks the default icon.
    pub base_mode: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub is_builtin: bool,
    pub enabled: bool,
    pub is_active: bool,
    pub selection_active: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewMode {
    #[default]
    Raw,
    Light,
    Structured,
    Formal,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct OverviewActivityDay {
    pub date: String,
    pub count: u32,
    pub chars: u64,
    pub duration_ms: u64,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct OverviewHeatmapDay {
    pub date: String,
    pub count: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct OverviewSummary {
    pub asr_provider: String,
    pub llm_provider: String,
    pub asr_configured: bool,
    pub llm_configured: bool,
    pub chars_today: u64,
    pub segments_today: usize,
    pub duration_ms_today: u64,
    pub avg_latency_ms: u64,
    pub history_total: usize,
    pub recent: Vec<OverviewRecentEntry>,
    /// Last 30 days ending today in chronological order.
    pub activity_daily: Vec<OverviewActivityDay>,
    pub heatmap_year: i32,
    pub heatmap: Vec<OverviewHeatmapDay>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, Default)]
pub struct OverviewRecentEntry {
    pub created_at: String,
    pub final_text: String,
    pub raw_transcript: String,
    pub mode: OverviewMode,
    pub duration_ms: Option<u64>,
}

/// Pure display state for the egui frontend, populated by the host.
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct FrontendViewModel {
    pub active_page: Page,
    pub style_open: bool,
    pub tools_open: bool,
    pub settings_open: bool,

    pub runtime_warning: Option<String>,

    #[serde(with = "lang_tag")]
    pub lang: Lang,

    pub theme_mode: openless_core::shared_types::ThemeMode,

    pub overview_loading: bool,
    pub overview_error: Option<String>,
    pub overview: Option<OverviewSummary>,
    pub overview_period: usize,
    pub overview_metric: usize,

    pub history_query: String,
    pub history_selected: usize,
    pub history_entries: Vec<HistoryEntry>,
    /// Total history entry count in storage (distinct from overview dictation count).
    pub history_list_total: usize,
    pub quick_note_recording: bool,
    pub quick_note_shortcut_hidden: bool,
    pub history_loading: bool,
    pub history_error: Option<String>,
    pub history_confirm: Option<HistoryConfirm>,
    pub history_playback: Option<HistoryPlayback>,
    pub history_repolish_open: bool,
    pub history_repolish_running: bool,
    pub history_repolish_result: Option<(String, String)>,
    pub history_repolish_error: Option<String>,

    pub vocab_entries: Vec<VocabEntry>,
    pub vocab_total: usize,
    pub vocab_rules: Vec<CorrectionRule>,
    pub correction_rule_total: usize,
    pub vocab_rules_only_learned: bool,
    /// 0 = all, 1 = auto-collected, 2 = manual.
    pub vocab_filter: usize,
    pub vocab_query: String,
    pub vocab_input: String,
    pub vocab_pattern: String,
    pub vocab_replacement: String,
    pub vocab_preset_name: String,
    pub vocab_preset_phrases: String,
    pub vocab_selected_presets: Vec<usize>,
    pub vocab_editing_preset: Option<usize>,
    pub vocab_saved_presets: Vec<SavedVocabPreset>,
    pub vocab_error: Option<String>,
    pub vocab_unsupported: bool,

    pub style_packs: Vec<StylePack>,
    pub style_pack_total: usize,
    pub style_selected: usize,
    pub style_selection_workflow: bool,
    pub style_editor_open: bool,
    pub style_prompt: String,
    pub style_name: String,
    pub style_description: String,
    pub style_selection_prompt: String,
    pub style_voice_edit_prompt: String,
    pub style_tags: String,
    pub style_author: String,
    pub style_version: String,
    pub style_model: String,
    pub style_compatible_version: String,
    pub style_examples: Vec<openless_core::StylePackExample>,
    pub style_editor_id: String,
    pub style_editor_builtin: bool,
    pub style_editor_active: bool,
    pub style_editor_mode: String,
    pub style_editor_dirty: bool,
    pub style_editor_publishing: bool,
    pub marketplace_signed_in: bool,
    pub marketplace_login: String,
    pub style_editor_saved: Option<openless_core::StylePack>,
    pub style_runtime: Option<StyleRuntimePreview>,
    pub style_notice: Option<String>,
    pub style_unsupported: bool,

    pub marketplace_query: String,
    pub marketplace_sort: MarketplaceSort,
    pub marketplace_packs: Vec<MarketplacePack>,
    pub marketplace_total: usize,
    pub marketplace_selected: Option<usize>,
    pub marketplace_detail_prompt: Option<String>,
    pub marketplace_mine_open: bool,
    pub marketplace_mine_query: String,
    pub marketplace_mine_packs: Vec<MarketplaceMinePack>,
    pub marketplace_mine_loading: bool,
    pub marketplace_notice: Option<String>,
    pub marketplace_upload_open: bool,
    pub marketplace_upload_origin_pack_id: Option<String>,
    pub marketplace_upload_target_name: Option<String>,
    pub marketplace_upload_packs: Vec<openless_core::StylePack>,
    pub marketplace_upload_selected: Option<usize>,
    pub marketplace_upload_submitting: bool,
    pub marketplace_confirm_withdraw: Option<usize>,
    pub marketplace_oauth_open: bool,
    pub marketplace_oauth_loading: bool,
    pub marketplace_oauth_flow_id: Option<String>,
    pub marketplace_oauth_user_code: String,
    pub marketplace_oauth_uri: String,
    pub marketplace_oauth_error: Option<String>,
    pub marketplace_loading: bool,
    pub marketplace_installing: Option<String>,

    pub marketplace_unsupported: bool,

    pub settings_section: SettingsSection,
    /// AI-services sub-tab (0 = LLM, 1 = ASR, 2 = local models, 3 = connections, 4 = multimodal).
    pub services_view: usize,
    pub service_configured: [bool; 2],
    pub supports_local_asr: bool,
    pub multimodal_view: bool,
    pub hotkeys_supported: bool,
    pub shortcut_recording: Option<ShortcutField>,
    pub style_hotkey_draft_open: bool,
    pub style_hotkey_draft_pack: usize,
    pub permissions: SettingsPermissions,
    #[serde(default)]
    pub application_data_directory: String,
    #[serde(default)]
    pub linux_access: openless_linux_egui::linux_access::LinuxAccessSnapshot,
    pub remote_running: bool,
    pub remote_urls_stale: bool,
    pub remote_pin: String,
    pub remote_urls: Vec<String>,
    pub remote_cert_fingerprint: Option<String>,
    pub channels: Vec<SettingsChannel>,
    pub channel_providers: Vec<SettingsChannelProvider>,
    pub channels_loading: bool,
    pub provider_editor: Option<SettingsProviderEditor>,
    pub settings_query: String,
    pub shortcut_pending_modifier: Option<String>,
    pub advanced_open: usize,
    pub settings_notice: Option<String>,
    pub settings_saving: bool,
    pub settings_save_error: Option<String>,
    pub settings: SettingsFields,

    pub qa_save_history: bool,
    pub selection_unsupported: bool,

    pub translation_working_languages: Vec<String>,
    pub translation_query: String,
    pub translation_target_language: String,
    pub translation_unsupported: bool,

    pub version: String,
    pub status: String,
    pub dictation_hotkey: String,
    pub qa_hotkey: String,
    pub quick_note_hotkey: String,
    pub translation_hotkey: String,
    pub switch_style_hotkey: String,
    pub open_app_hotkey: String,
    pub selection_polish_hotkey: String,
    pub pipeline_multimodal: bool,
    #[serde(default)]
    pub omni: openless_linux_egui::omni_settings::OmniSettings,
    #[serde(default)]
    pub cloud_sync: openless_linux_egui::cloud_sync_ui::CloudSyncUi,
    #[serde(default)]
    pub typography: openless_linux_egui::typography::Typography,
}

impl Default for FrontendViewModel {
    fn default() -> Self {
        Self {
            lang: Lang::ZhCn,
            theme_mode: openless_core::shared_types::ThemeMode::System,
            active_page: Page::Overview,
            style_open: true,
            tools_open: true,
            settings_open: false,
            runtime_warning: None,
            overview_loading: true,
            overview_error: None,
            overview: None,
            overview_period: 0,
            overview_metric: 0,
            history_query: String::new(),
            history_selected: 0,
            history_entries: Vec::new(),
            history_list_total: 0,
            quick_note_recording: false,
            quick_note_shortcut_hidden: false,
            history_loading: true,
            history_error: None,
            history_confirm: None,
            history_playback: None,
            history_repolish_open: false,
            history_repolish_running: false,
            history_repolish_result: None,
            history_repolish_error: None,
            vocab_entries: Vec::new(),
            vocab_total: 0,
            vocab_rules: Vec::new(),
            correction_rule_total: 0,
            vocab_rules_only_learned: false,
            vocab_filter: 0,
            vocab_query: String::new(),
            vocab_input: String::new(),
            vocab_pattern: String::new(),
            vocab_replacement: String::new(),
            vocab_preset_name: String::new(),
            vocab_preset_phrases: String::new(),
            vocab_selected_presets: Vec::new(),
            vocab_editing_preset: None,
            vocab_saved_presets: Vec::new(),
            vocab_error: None,
            vocab_unsupported: true,
            style_packs: Vec::new(),
            style_pack_total: 0,
            style_selected: 0,
            style_selection_workflow: false,
            style_editor_open: false,
            style_prompt: String::new(),
            style_name: String::new(),
            style_description: String::new(),
            style_selection_prompt: String::new(),
            style_voice_edit_prompt: String::new(),
            style_tags: String::new(),
            style_author: String::new(),
            style_version: String::new(),
            style_model: String::new(),
            style_compatible_version: String::new(),
            style_examples: Vec::new(),
            style_editor_id: String::new(),
            style_editor_builtin: false,
            style_editor_active: false,
            style_editor_mode: String::new(),
            style_editor_dirty: false,
            style_editor_publishing: false,
            marketplace_signed_in: false,
            marketplace_login: String::new(),
            style_editor_saved: None,
            style_runtime: None,
            style_notice: None,
            style_unsupported: true,
            marketplace_query: String::new(),
            marketplace_sort: MarketplaceSort::Popular,
            marketplace_packs: Vec::new(),
            marketplace_total: 0,
            marketplace_selected: None,
            marketplace_detail_prompt: None,
            marketplace_mine_open: false,
            marketplace_mine_query: String::new(),
            marketplace_mine_packs: Vec::new(),
            marketplace_mine_loading: false,
            marketplace_notice: None,
            marketplace_upload_open: false,
            marketplace_upload_origin_pack_id: None,
            marketplace_upload_target_name: None,
            marketplace_upload_packs: Vec::new(),
            marketplace_upload_selected: None,
            marketplace_upload_submitting: false,
            marketplace_confirm_withdraw: None,
            marketplace_oauth_open: false,
            marketplace_oauth_loading: false,
            marketplace_oauth_flow_id: None,
            marketplace_oauth_user_code: String::new(),
            marketplace_oauth_uri: String::new(),
            marketplace_oauth_error: None,
            marketplace_loading: true,
            marketplace_installing: None,
            marketplace_unsupported: true,
            settings_section: SettingsSection::General,
            services_view: 0,
            channels: Vec::new(),
            channel_providers: Vec::new(),
            channels_loading: false,
            provider_editor: None,
            settings_query: String::new(),
            shortcut_pending_modifier: None,
            advanced_open: usize::MAX,
            settings_notice: None,
            settings_saving: false,
            settings_save_error: None,
            settings: SettingsFields::default(),
            qa_save_history: false,
            selection_unsupported: true,
            translation_working_languages: Vec::new(),
            translation_query: String::new(),
            translation_target_language: String::new(),
            translation_unsupported: true,
            version: env!("CARGO_PKG_VERSION").to_string(),
            status: String::new(),
            selection_polish_hotkey: String::new(),
            pipeline_multimodal: false,
            omni: Default::default(),
            cloud_sync: Default::default(),
            typography: Default::default(),
            remote_running: false,
            remote_urls_stale: false,
            remote_pin: String::new(),
            remote_urls: Vec::new(),
            remote_cert_fingerprint: None,
            service_configured: [false; 2],
            supports_local_asr: false,
            multimodal_view: false,
            hotkeys_supported: true,
            shortcut_recording: None,
            style_hotkey_draft_open: false,
            style_hotkey_draft_pack: 0,
            permissions: SettingsPermissions::default(),
            application_data_directory: String::new(),
            linux_access: Default::default(),
            dictation_hotkey: String::new(),
            qa_hotkey: String::new(),
            quick_note_hotkey: String::new(),
            translation_hotkey: String::new(),
            switch_style_hotkey: String::new(),
            open_app_hotkey: String::new(),
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct SettingsFields {
    /// 0 = toggle, 1 = hold, 2 = double click, 3 = auto.
    pub recording_mode: usize,
    pub streaming_insert: bool,
    pub stable_transcription: bool,
    pub streaming_save_clipboard: bool,
    pub restore_clipboard: bool,
    #[serde(default)]
    pub dictation_references: bool,
    #[serde(default)]
    pub references_supported: bool,
    pub start_minimized: bool,
    pub launch_at_login: bool,
    pub auto_update: bool,
    pub remote_input: bool,
    pub remote_default_mode: usize,
    pub silence_auto_stop: bool,
    pub silence_seconds: usize,
    pub microphone_name: String,
    pub microphone_options: Vec<String>,
    pub microphone_error: Option<String>,
    pub mute_while_recording: bool,
    pub audio_enhancement: bool,
    pub echo_cancellation: bool,
    pub audio_dsp: openless_core::AudioDspConfig,
    pub audio_cue: bool,
    pub show_capsule: bool,
    pub capsule_style: usize,
    pub capsule_transcript: bool,
    pub capsule_transcript_font_size: usize,
    #[serde(default)]
    pub llm_thinking_enabled: bool,
    pub record_audio_for_debug: bool,
    pub debug_archive_processed: bool,
    pub debug_archive_raw: bool,
    /// AEC 的扬声器参考源选项：0 = 自动，1 = 不采集，其余为回环设备名。
    pub aec_reference_devices: Vec<String>,
    pub aec_reference_index: usize,
    /// 日志级别：0 = info，1 = debug，2 = trace。宿主本地设置，不进 Core 偏好。
    pub log_level: usize,
    pub history_max_entries: String,
    pub style_pack_hotkeys: Vec<StylePackHotkeyRow>,
    pub polish_context_window: String,
    pub polish_skip_max_chars: String,
    pub polish_strategy_enabled: bool,
    pub polish_strategy_script: String,
    pub audio_recording_max_entries: String,
    pub selection_polish_delivery: usize,
    pub selection_voice_enabled: bool,
    pub selection_voice_auto_intent: bool,
    pub selection_voice_keywords: String,
    pub selection_voice_plan_format: usize,
    pub selection_voice_system_prompt: String,
    pub activity_heatmap: bool,
    pub system_proxy: bool,
    pub multimodal: bool,
    pub language: usize,
    pub theme: usize,
    pub retention_days: String,
    pub remote_port: String,
}

impl Default for SettingsFields {
    fn default() -> Self {
        Self {
            recording_mode: 0,
            streaming_insert: false,
            stable_transcription: false,
            streaming_save_clipboard: false,
            restore_clipboard: false,
            dictation_references: false,
            references_supported: false,
            start_minimized: false,
            launch_at_login: false,
            auto_update: false,
            remote_input: false,
            remote_default_mode: 0,
            silence_auto_stop: false,
            silence_seconds: 2,
            microphone_name: String::new(),
            microphone_options: Vec::new(),
            microphone_error: None,
            mute_while_recording: false,
            audio_enhancement: false,
            echo_cancellation: false,
            audio_dsp: Default::default(),
            audio_cue: false,
            show_capsule: true,
            capsule_style: 0,
            capsule_transcript: true,
            capsule_transcript_font_size: 14,
            llm_thinking_enabled: false,
            record_audio_for_debug: false,
            debug_archive_processed: false,
            debug_archive_raw: false,
            aec_reference_devices: Vec::new(),
            aec_reference_index: 0,
            log_level: 0,
            history_max_entries: String::new(),
            style_pack_hotkeys: Vec::new(),
            polish_context_window: String::new(),
            polish_skip_max_chars: String::new(),
            polish_strategy_enabled: false,
            polish_strategy_script: String::new(),
            audio_recording_max_entries: String::new(),
            selection_polish_delivery: 0,
            selection_voice_enabled: false,
            selection_voice_auto_intent: false,
            selection_voice_keywords: String::new(),
            selection_voice_plan_format: 0,
            selection_voice_system_prompt: String::new(),
            activity_heatmap: true,
            system_proxy: false,
            multimodal: false,
            language: 0,
            theme: 0,
            retention_days: "0".to_string(),
            remote_port: String::new(),
        }
    }
}

mod lang_tag {
    use openless_linux_egui::Lang;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(lang: &Lang, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(lang.tag())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Lang, D::Error> {
        let tag = String::deserialize(deserializer)?;
        Lang::parse(&tag).ok_or_else(|| serde::de::Error::custom(format!("unknown lang tag {tag}")))
    }
}

#[cfg(test)]
mod action_identity_tests {
    use super::*;
    #[test]
    fn a_drag_tracks_the_channel_through_multiple_neighbors() {
        let mut ids = vec!["A".into(), "B".into(), "C".into()];
        assert!(move_channel(&mut ids, "A", "B", 1));
        assert!(!move_channel(&mut ids, "A", "B", 1));
        assert!(move_channel(&mut ids, "A", "C", 1));
        for _ in 0..10 {
            assert!(!move_channel(&mut ids, "A", "C", 1));
        }
        assert_eq!(ids, ["B", "C", "A"]);
        assert!(move_channel(&mut ids, "A", "C", -1));
        assert_eq!(ids, ["B", "A", "C"]);
        assert!(!move_channel(&mut ids, "missing", "A", 1));
        assert!(!move_channel(&mut ids, "B", "A", -1));
        assert!(!move_channel(&mut ids, "A", "C", 2));
    }
    #[test]
    fn history_actions_keep_the_record_id_on_the_wire() {
        for action in [
            FrontendAction::HistoryPlay("entry-220".into()),
            FrontendAction::HistoryExport("entry-220".into()),
            FrontendAction::HistoryRetranscribe("entry-220".into()),
            FrontendAction::HistoryRepolish("entry-220".into(), Some(2)),
        ] {
            let encoded = serde_json::to_value(&action).unwrap();
            let decoded: FrontendAction = serde_json::from_value(encoded.clone()).unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), encoded);
            assert!(encoded.to_string().contains("entry-220"));
        }
    }
}
