use openless_values::{LanguageTag, LocationId, OperationId, Revision};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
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
    Dispatch(CliIntent),
    RequestPermission(Permission),
    AdvanceOnboarding,
    ProposeSettings {
        expected_revision: Revision,
        settings: Preferences,
    },
    ConfirmSettings(OperationId),
    CheckUpdates,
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
        pending: Option<SettingsPlan>,
        registration: RegistrationStatus,
        update: UpdateState,
    },
    ShuttingDown,
}
