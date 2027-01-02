use openless_dictation_contract::{Script, Shortcut};
use openless_values::{LanguageTag, LocationId, OperationId, Revision, StyleId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationScope {
    Preferences,
    Channels,
    Credentials,
    History,
    Recordings,
    ActivityAndUsage,
    SyncState,
    Dictionary,
    Corrections,
    StylePacks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationCount {
    pub scope: MigrationScope,
    pub imported: u64,
    pub preserved: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MigrationReport {
    NoLegacyData,
    AlreadyComplete,
    Completed(Vec<MigrationCount>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationError {
    SourceUnreadable,
    UnsupportedVersion,
    CredentialStoreLocked,
    CommitFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    GlobalInput,
    DocumentAccess,
    SystemAudio,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    PromptRequired,
    Denied,
    Restricted,
    NotRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onboarding {
    Welcome,
    Permissions,
    ProviderSetup,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuideStep {
    #[default]
    Welcome,
    Microphone,
    Accessibility,
    InputMonitoring,
    Mode,
    Recognition,
    Polish,
    Shortcut,
    #[serde(alias = "features")]
    TutorialShortcut,
    TutorialAdvanced,
    TutorialMaterials,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideMove {
    Done,
    Later,
    Back,
    Jump(GuideStep),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupService {
    Asr,
    Omni,
    Polish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideAction {
    Continue,
    Authorize(Permission),
    Check(SetupService),
    Finish,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuideState {
    /// The user chose to leave or completed the guide. No device permission is implied.
    pub dismissed: bool,
    pub service_channel: Option<openless_values::ChannelId>,
    pub steps: Vec<GuideStep>,
    pub done: Vec<GuideStep>,
    pub step: Option<GuideStep>,
    pub name: String,
    pub pending: bool,
    pub action: GuideAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HotkeyAction {
    Dictation,
    Translation,
    Qa,
    SwitchStyle,
    OpenApp,
    QuickNote,
    SelectionPolish,
    SelectionVoice,
    LessComputerVoice,
    LessComputerPanel,
    LessComputerQuick,
    SkipAutoStyle,
    StylePack(StyleId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub computer_server: String,
    pub computer_tool: String,
    pub dictation_references_enabled: bool,
    pub enter_to_finish: bool,
    pub low_latency: bool,
    pub link_shortcut: bool,
    pub stable_transcription: bool,
    pub mute_during_recording: bool,
    pub audio_cue: bool,
    pub wake_phrase: Option<String>,
    pub finish_phrase: Option<String>,
    pub voice_timeout_seconds: Option<u32>,
    pub working_languages: Vec<LanguageTag>,
    pub dsp: openless_dictation_contract::DspSettings,
    pub insertion: openless_dictation_contract::InsertionSettings,
    pub polish_context_minutes: u32,
    pub polish_skip_chars: u32,
    pub polish_strategy_enabled: bool,
    pub polish_strategy_script: String,
    pub expression_learning_enabled: bool,
    pub vocabulary_learning_settings: crate::VocabularyLearningSettings,
    pub streaming_insert: bool,
    pub vocabulary_learning: bool,
    pub microphone: Option<String>,
    pub shortcuts: Vec<(HotkeyAction, Shortcut)>,
    pub silence_ms: Option<u32>,
    pub segment_seconds: Option<u16>,
    pub echo_cancellation: bool,
    pub noise_reduction: bool,
    pub script: Script,
    pub language: Option<LanguageTag>,
    pub quick_translate_taps: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            computer_server: String::new(),
            computer_tool: String::new(),
            dictation_references_enabled: true,
            enter_to_finish: false,
            low_latency: false,
            link_shortcut: false,
            stable_transcription: false,
            mute_during_recording: false,
            audio_cue: true,
            wake_phrase: Some("开始语音录入".into()),
            finish_phrase: Some("完成语音录入".into()),
            voice_timeout_seconds: Some(30),
            working_languages: Vec::new(),
            dsp: Default::default(),
            insertion: Default::default(),
            polish_context_minutes: 0,
            polish_skip_chars: 0,
            polish_strategy_enabled: false,
            polish_strategy_script: String::new(),
            expression_learning_enabled: true,
            vocabulary_learning_settings: Default::default(),
            streaming_insert: true,
            vocabulary_learning: true,
            microphone: None,
            shortcuts: Vec::new(),
            silence_ms: None,
            segment_seconds: None,
            echo_cancellation: false,
            noise_reduction: false,
            script: Script::Preserve,
            language: None,
            quick_translate_taps: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    pub display_target: crate::DisplayTarget,
    pub automatic_updates: bool,
    pub update_channel: Option<UpdateChannel>,
    pub remote: openless_remote_contract::RemoteConfig,
    pub search: openless_assist_contract::SearchSettings,
    pub history_limit: Option<u32>,
    pub history_retention_days: u32,
    pub audio_limit: Option<u32>,
    pub debug_audio: bool,
    pub archive_raw: bool,
    pub archive_processed: bool,
    pub show_capsule: bool,
    pub capsule_transcript_enabled: bool,
    pub capsule_transcript_font_size: u8,
    pub capsule_scale_percent: u16,
    pub overview_heatmap: bool,
    pub stacked_row_layout: bool,
    pub typography: crate::Typography,
    pub start_minimized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl DesktopSettings {
    /// Historical stable defaults followed the installed build until explicitly changed.
    pub fn effective_update_channel(&self, installed: &str) -> UpdateChannel {
        self.update_channel.unwrap_or_else(|| {
            if installed.split('+').next().is_some_and(|v| v.contains('-')) {
                UpdateChannel::Beta
            } else {
                UpdateChannel::Stable
            }
        })
    }
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            display_target: Default::default(),
            automatic_updates: true,
            update_channel: None,
            remote: Default::default(),
            search: Default::default(),
            history_limit: None,
            history_retention_days: 0,
            audio_limit: None,
            debug_audio: false,
            archive_raw: false,
            archive_processed: true,
            show_capsule: true,
            capsule_transcript_enabled: true,
            capsule_transcript_font_size: 16,
            capsule_scale_percent: 100,
            overview_heatmap: true,
            stacked_row_layout: false,
            typography: Default::default(),
            start_minimized: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub desktop: DesktopSettings,
    pub capture: CaptureSettings,
    pub appearance: Appearance,
    pub language: LanguageTag,
    pub launch_at_login: bool,
    pub voice_activation: bool,
    pub translation_language: Option<LanguageTag>,
    pub onboarding: Onboarding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPreferences {
    pub revision: Revision,
    pub settings: Preferences,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEffect {
    RefreshLanguage,
    UpdateStartupRegistration,
    ReconfigureCapture,
    RefreshTranslation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPlan {
    /// Distinguishes proposals based on the same saved revision.
    pub operation: OperationId,
    pub expected_revision: Revision,
    pub proposed: Preferences,
    pub effects: Vec<SettingsEffect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceError {
    Conflict { current: Revision },
    Unreadable,
    WriteFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Directory {
    ApplicationData,
    Cache,
    Logs,
    Preferences,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationStatus {
    Enabled,
    Disabled,
    ApprovalRequired,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    pub identifier: String,
    pub version: String,
    pub packaged: bool,
    pub signed: bool,
    pub icon_available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Main,
    Capsule,
    StyleMenu,
    SelectionPreview,
    Onboarding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    Show,
    Hide,
    Focus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliIntent {
    ShowMain,
    OpenSettings,
    StartDictation,
    StopDictation,
    CancelDictation,
    Quit,
    ToggleDictation,
    ToggleQa,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceRole {
    Primary,
    Forwarded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Recording,
    Processing,
    NeedsAttention,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notification {
    CopiedToClipboard,
    PermissionRequired(Permission),
    UpdateAvailable,
    StartupApprovalRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformError {
    Unavailable,
    Unsupported,
    PermissionDenied,
    InstanceUnreachable,
}

/// The installer must bind the signature to both the version and artifact.
#[derive(Clone)]
pub struct SignedUpdate {
    pub version: String,
    pub artifact: LocationId,
    pub signature: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateError {
    Offline,
    Incompatible,
    InvalidSignature,
    RollbackRejected,
    InstallFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    Available { version: String },
    Installing,
    Failed(UpdateError),
}

pub enum LifecycleCommand {
    Diagnose(crate::Diagnostic),
    Dispatch(CliIntent),
    RequestPermission(Permission),
    RecheckPermissions,
    AcknowledgeStartup(openless_values::Generation),
    AdvanceOnboarding,
    NavigateGuide(GuideMove),
    SetGuideName(String),
    ReopenGuide,
    DismissGuide,
    ProposeSettings {
        expected_revision: Revision,
        settings: Preferences,
    },
    ConfirmSettings(OperationId),
    CheckUpdates,
    CheckChannel(UpdateChannel),
    InstallUpdate {
        version: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LifecycleState {
    Starting,
    Migrating,
    MigrationFailed(MigrationError),
    AwaitingPermissions(Vec<Permission>),
    Running {
        preferences: SavedPreferences,
        pending: Option<Box<SettingsPlan>>,
        registration: RegistrationStatus,
        update: UpdateState,
    },
    ShuttingDown,
}

pub const HISTORY_MIN: u32 = 5;
pub const HISTORY_MAX: u32 = 200;
pub const AUTO_ENTER_MAX_MS: u32 = 1000;
