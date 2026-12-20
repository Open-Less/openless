//! Tauri IPC command entrypoints re-exported for `lib.rs` handler registration.

use std::sync::Arc;

use tauri::State;

pub(crate) use serde::Serialize;
pub(crate) use tauri::{AppHandle, Emitter, Window};

pub(crate) use crate::coordinator::Coordinator;
pub(crate) use crate::net;
pub(crate) use crate::permissions::PermissionStatus;
pub(crate) use crate::persistence::{
    sync_style_pack_preferences, ChannelKind, CredentialAccount, CredentialsSnapshot,
    CredentialsVault, PreferencesStore,
};
pub(crate) use crate::polish::{
    http_client_builder, openai_compatible_temperature_for_provider, CodexOAuthConfig,
    CodexOAuthCredentials, CodexOAuthLLMProvider, LLMError, OpenAICompatibleConfig,
    OpenAICompatibleLLMProvider, CODEX_DEFAULT_MODEL, CODEX_OAUTH_PROVIDER_ID,
};
pub(crate) use crate::types::{
    builtin_style_pack_id, default_active_style_pack_id, ActivityDay,
    AndroidAccessibilityRecoveryOutcome, AndroidAccessibilityRecoveryResult,
    AndroidAccessibilityStatus, AndroidOverlayStatus, AndroidShizukuStatus,
    ChineseScriptPreference, ComboBinding, CorrectionRule, CredentialsStatus, DictationSession,
    DictionaryEntry, HotkeyCapability, HotkeyStatus, OutputLanguagePreference, PolishMode,
    ShortcutBinding, StylePack, StylePackHotkey, StylePackKind, StylePackRuntimeDiagnostics,
    StyleSystemPrompts, UpdateChannel, UserPreferences, VocabPresetStore,
};

mod channels;
mod cloud_sync;
mod cloud_sync_e2ee;
mod credentials;
mod dictation;
mod dictionary;
mod github_oauth;
mod history;
mod hotkeys;
#[cfg(local_asr_sherpa)]
mod local_asr;
mod marketplace;
mod misc;
mod permissions_cmds;
mod providers;
mod settings;
#[cfg(local_asr_sherpa)]
mod sherpa_asr;
mod siwc;
mod style_packs;
mod voice_edit;

pub use channels::*;
pub use cloud_sync::*;
pub use cloud_sync_e2ee::*;
pub use credentials::*;
pub use dictation::*;
pub use dictionary::*;
pub use github_oauth::*;
pub use history::*;
pub use hotkeys::*;
#[cfg(local_asr_sherpa)]
pub use local_asr::*;
pub use marketplace::*;
pub use misc::*;
pub use permissions_cmds::*;
pub use providers::*;
pub(crate) use settings::sync_low_latency_capture_preferences;
pub use settings::*;
#[cfg(local_asr_sherpa)]
#[allow(unused_imports)]
pub use sherpa_asr::*;
pub use siwc::*;
pub use style_packs::*;
pub use voice_edit::*;

pub(crate) type CoordinatorState<'a> = State<'a, Arc<Coordinator>>;
pub(crate) type CoreState<'a> = State<'a, Arc<openless_core::OpenLessBackend>>;

/// Validates an ASCII UUID-v4 literal (`8-4-4-4-12` hex with `-`).
pub(crate) fn is_valid_session_id(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        let is_dash_position = matches!(i, 8 | 13 | 18 | 23);
        if is_dash_position {
            if *b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Validates a local style pack id (`[A-Za-z0-9._-]`, length `1..=128`).
pub(crate) fn is_valid_local_pack_id(s: &str) -> bool {
    if s.is_empty() || s.len() > 128 {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

#[cfg(local_asr_sherpa)]
pub(crate) fn open_path_in_file_manager(_path: &std::path::Path) -> Result<(), String> {
    Err("Opening the model folder is not supported on Android".to_string())
}
