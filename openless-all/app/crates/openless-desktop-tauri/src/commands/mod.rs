//! Shared Tauri IPC commands and command state types.
//!
//! Host crates (`openless-macos` / `openless-windows`) glob-reexport submodules
//! (`pub use openless_desktop_tauri::commands::channels::*;` etc.) so both the
//! `pub` command functions and their generated `__cmd__*` macros remain
//! available under `commands::<name>` for `tauri::generate_handler!`.

use std::sync::Arc;

use parking_lot::Mutex;
use tauri::{Manager, State};

pub use serde::Serialize;
pub use tauri::{AppHandle, Emitter, Window};

pub const FOUNDRY_LOCAL_PROVIDER_ID: &str = "foundry-local-whisper";

pub use crate::hooks::{CapsuleSnapshot, DesktopCoordinatorOps, PermissionStatus};
pub use openless_core::net;
pub use openless_core::polish::{
    http_client_builder, openai_compatible_temperature_for_provider, CodexOAuthConfig,
    CodexOAuthCredentials, CodexOAuthLLMProvider, LLMError, OpenAICompatibleConfig,
    OpenAICompatibleLLMProvider, CODEX_DEFAULT_MODEL, CODEX_OAUTH_PROVIDER_ID,
};
pub use openless_core::shared_types::{
    builtin_style_pack_id, default_active_style_pack_id, ActivityDay, ChineseScriptPreference,
    ComboBinding, CorrectionRule, CredentialsStatus, DictationSession, DictionaryEntry,
    HotkeyCapability, HotkeyStatus, OutputLanguagePreference, PolishMode, ShortcutBinding,
    StylePack, StylePackHotkey, StylePackKind, StylePackRuntimeDiagnostics, StyleSystemPrompts,
    UpdateChannel, UserPreferences, VocabPresetStore, WindowsImeStatus,
};
pub use openless_tauri_shared::persistence::{
    sync_style_pack_preferences, ChannelKind, CredentialAccount, CredentialsSnapshot,
    CredentialsVault, PreferencesStore,
};
pub use openless_tauri_shared::recorder::{AudioConsumer, Recorder};

pub mod channels;
pub mod cloud_sync;
pub mod cloud_sync_e2ee;
pub mod credentials;
pub mod dictation;
pub mod dictionary;
pub mod experimental_asr;
pub mod foundry_asr;
pub mod github_oauth;
pub mod history;
pub mod hotkeys;
pub mod local_asr;
pub mod marketplace;
pub mod misc;
pub mod permissions_cmds;
pub mod providers;
pub mod qa;
pub mod remote_input;
#[cfg(debug_assertions)]
pub mod selection_polish;
pub mod settings;
pub mod sherpa_asr;
pub mod siwc;
pub mod style_packs;
pub mod voice_edit;

pub use channels::*;
pub use cloud_sync::*;
pub use cloud_sync_e2ee::*;
pub use credentials::*;
pub use dictation::*;
pub use dictionary::*;
pub use experimental_asr::*;
pub use foundry_asr::*;
pub use github_oauth::*;
pub use history::*;
pub use hotkeys::*;
pub use local_asr::*;
pub use marketplace::*;
pub use misc::*;
pub use permissions_cmds::*;
pub use providers::*;
pub use qa::*;
pub use remote_input::*;
#[cfg(debug_assertions)]
pub use selection_polish::*;
pub use settings::*;
#[allow(unused_imports)]
pub use sherpa_asr::*;
pub use siwc::*;
pub use style_packs::*;
pub use voice_edit::*;

pub type CoreState<'a> = State<'a, Arc<openless_core::OpenLessBackend>>;
pub type CoordinatorOpsState<'a> = State<'a, Arc<dyn DesktopCoordinatorOps>>;

pub struct MicrophoneMonitorState {
    pub operation: Mutex<()>,
    pub recorder: Mutex<Option<Recorder>>,
}

impl MicrophoneMonitorState {
    pub fn new(recorder: Option<Recorder>) -> Self {
        Self {
            operation: Mutex::new(()),
            recorder: Mutex::new(recorder),
        }
    }
}

pub type TrayMicrophoneMenuState = Mutex<Vec<TrayMicrophoneMenuItem>>;

pub struct TrayMicrophoneMenuItem {
    pub id: String,
    pub device_name: String,
    pub item: tauri::menu::CheckMenuItem<tauri::Wry>,
}

pub fn sync_tray_microphone_selection(items: &[TrayMicrophoneMenuItem], device_name: &str) {
    for item in items {
        let _ = item.item.set_checked(item.device_name == device_name);
    }
}

pub struct LevelProbeConsumer;

impl AudioConsumer for LevelProbeConsumer {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

pub fn ensure_main_window(window: &Window) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("credential access is only allowed from the main window".to_string())
    }
}

/// UUID-v4 literal validation: 36 chars + 4 `-` separators (8-4-4-4-12) +
/// ASCII hex only.
pub fn is_valid_session_id(s: &str) -> bool {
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

/// Local style pack id whitelist: `[A-Za-z0-9._-]`, length 1..=128.
pub fn is_valid_local_pack_id(s: &str) -> bool {
    if s.is_empty() || s.len() > 128 {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

pub fn open_path_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    crate::hooks::hooks().open_path_in_file_manager(path)
}

#[cfg(test)]
mod tests {
    use openless_tauri_shared::persistence::persistence_paths;
    use super::credentials::llm_configured_for_provider;
    use super::foundry_asr::{
        active_foundry_model_from_prefs, normalize_foundry_language_hint,
        validate_foundry_model_alias,
    };
    use super::settings::parse_latest_beta_from_atom;
    use super::sherpa_asr::{
        active_sherpa_model_from_prefs, normalize_sherpa_language_hint, validate_sherpa_model_alias,
    };
    use super::{is_valid_local_pack_id, is_valid_session_id, CredentialsSnapshot};
    use openless_core::shared_types::{
        ComboBinding, HotkeyBinding, HotkeyMode, HotkeyTrigger, ShortcutBinding, UserPreferences,
    };

    fn snapshot() -> CredentialsSnapshot {
        CredentialsSnapshot::default()
    }

    #[test]
    fn foundry_language_hint_accepts_empty_and_lowercase_iso_639_1() {
        assert_eq!(normalize_foundry_language_hint("").unwrap(), "");
        assert_eq!(normalize_foundry_language_hint("   ").unwrap(), "");
        assert_eq!(normalize_foundry_language_hint("zh").unwrap(), "zh");
        assert_eq!(normalize_foundry_language_hint(" en ").unwrap(), "en");
    }

    #[test]
    fn foundry_language_hint_rejects_non_lowercase_iso_639_1() {
        assert!(normalize_foundry_language_hint("ZH").is_err());
        assert!(normalize_foundry_language_hint("zho").is_err());
        assert!(normalize_foundry_language_hint("z1").is_err());
    }

    #[test]
    fn foundry_model_alias_validation_rejects_unknown_alias() {
        assert!(validate_foundry_model_alias(
            openless_core::LocalAsrRuntime::Foundry.default_model()
        )
        .is_ok());
        assert!(validate_foundry_model_alias("whisper-medium").is_ok());
        assert!(validate_foundry_model_alias("whisper-large-v3-turbo").is_ok());
        assert!(validate_foundry_model_alias("whisper-large").is_err());
    }

    #[test]
    fn foundry_active_model_pref_falls_back_to_default_for_unknown_alias() {
        let prefs = UserPreferences {
            foundry_local_asr_model: "whisper-large".to_string(),
            ..openless_core::UserPreferences::default_for_profile(
                &persistence_paths().platform_profile(),
            )
        };

        assert_eq!(
            active_foundry_model_from_prefs(&prefs),
            openless_core::LocalAsrRuntime::Foundry.default_model()
        );
    }

    #[test]
    fn foundry_active_model_pref_preserves_large_model_aliases() {
        for alias in ["whisper-medium", "whisper-large-v3-turbo"] {
            let prefs = UserPreferences {
                foundry_local_asr_model: alias.to_string(),
                ..openless_core::UserPreferences::default_for_profile(
                    &persistence_paths().platform_profile(),
                )
            };

            assert_eq!(active_foundry_model_from_prefs(&prefs), alias);
        }
    }

    #[test]
    fn sherpa_language_hint_accepts_empty_and_supported_lowercase_tags() {
        assert_eq!(normalize_sherpa_language_hint("").unwrap(), "");
        assert_eq!(normalize_sherpa_language_hint("   ").unwrap(), "");
        assert_eq!(normalize_sherpa_language_hint("zh").unwrap(), "zh");
        assert_eq!(normalize_sherpa_language_hint(" en ").unwrap(), "en");
        assert_eq!(normalize_sherpa_language_hint("zh-cn").unwrap(), "zh-cn");
        assert_eq!(normalize_sherpa_language_hint("yue").unwrap(), "yue");
    }

    #[test]
    fn sherpa_language_hint_normalizes_uppercase_and_rejects_digits() {
        assert_eq!(normalize_sherpa_language_hint("ZH").unwrap(), "zh");
        assert!(normalize_sherpa_language_hint("zh-1").is_err());
        assert!(normalize_sherpa_language_hint("zh_CN").is_err());
    }

    #[test]
    fn sherpa_model_alias_validation_matches_catalog() {
        assert!(
            validate_sherpa_model_alias(openless_tauri_shared::asr_local::sherpa::DEFAULT_MODEL_ALIAS).is_ok()
        );
        assert!(validate_sherpa_model_alias("qwen3-asr-0.6b-int8").is_ok());
        assert!(
            validate_sherpa_model_alias(openless_tauri_shared::asr_local::sherpa::DEFAULT_ONLINE_MODEL_ALIAS)
                .is_ok()
        );
        assert!(validate_sherpa_model_alias("zipformer-zh-streaming").is_err());
    }

    #[test]
    fn sherpa_active_model_pref_falls_back_to_default_for_unknown_alias() {
        let prefs = UserPreferences {
            sherpa_onnx_model: "zipformer-zh-streaming".to_string(),
            ..openless_core::UserPreferences::default_for_profile(
                &persistence_paths().platform_profile(),
            )
        };

        assert_eq!(
            active_sherpa_model_from_prefs(&prefs),
            openless_tauri_shared::asr_local::sherpa::DEFAULT_MODEL_ALIAS
        );
    }

    #[test]
    fn credentials_status_accepts_keyless_custom_llm_only() {
        let keyless_ready = CredentialsSnapshot {
            ark_endpoint: Some("http://localhost:11434/v1".into()),
            ark_model_id: Some("qwen".into()),
            ..snapshot()
        };
        assert!(llm_configured_for_provider("custom", &keyless_ready));
        assert!(llm_configured_for_provider("self-hosted", &keyless_ready));
        assert!(llm_configured_for_provider(
            "openrouterFree",
            &keyless_ready
        ));

        let hosted_keyless = CredentialsSnapshot {
            ark_endpoint: Some("https://openrouter.ai/api/v1".into()),
            ark_model_id: Some("qwen/qwen3-coder:free".into()),
            ..snapshot()
        };
        assert!(!llm_configured_for_provider(
            "openrouterFree",
            &hosted_keyless
        ));

        let hosted_ready = CredentialsSnapshot {
            ark_api_key: Some("key".into()),
            ark_endpoint: Some("https://openrouter.ai/api/v1/chat/completions".into()),
            ark_model_id: Some("qwen/qwen3-coder:free".into()),
            ..snapshot()
        };
        assert!(llm_configured_for_provider("openrouterFree", &hosted_ready));

        let key_without_endpoint = CredentialsSnapshot {
            ark_api_key: Some("key".into()),
            ark_model_id: Some("qwen".into()),
            ..snapshot()
        };
        assert!(!llm_configured_for_provider(
            "custom",
            &key_without_endpoint
        ));

        let endpoint_without_model = CredentialsSnapshot {
            ark_endpoint: Some("http://localhost:11434/v1".into()),
            ..snapshot()
        };
        assert!(!llm_configured_for_provider(
            "custom",
            &endpoint_without_model
        ));
    }

    #[test]
    fn credentials_status_requires_api_key_for_atlascloud() {
        let keyless = CredentialsSnapshot {
            ark_endpoint: Some("https://api.atlascloud.ai/v1".into()),
            ark_model_id: Some("qwen/qwen3.5-flash".into()),
            ..snapshot()
        };
        assert!(!llm_configured_for_provider("atlascloud", &keyless));

        let ready = CredentialsSnapshot {
            ark_api_key: Some("key".into()),
            ..keyless
        };
        assert!(llm_configured_for_provider("atlascloud", &ready));
    }

    #[test]
    fn sync_dictation_hotkey_sets_modifier_trigger_and_clears_combo() {
        let mut prefs = UserPreferences {
            hotkey: HotkeyBinding {
                trigger: HotkeyTrigger::Custom,
                mode: HotkeyMode::Toggle,
                keys: None,
            },
            custom_combo_hotkey: Some(ComboBinding {
                primary: "D".into(),
                modifiers: vec!["cmd".into(), "shift".into()],
            }),
            dictation_hotkey: ShortcutBinding {
                primary: "RightControl".into(),
                modifiers: vec![],
            },
            ..openless_core::UserPreferences::default_for_profile(
                &persistence_paths().platform_profile(),
            )
        };

        super::sync_dictation_hotkey_legacy_fields(&mut prefs);

        assert_eq!(prefs.hotkey.trigger, HotkeyTrigger::RightControl);
        assert!(prefs.custom_combo_hotkey.is_none());
    }

    #[test]
    fn sync_dictation_hotkey_sets_custom_trigger_and_combo_binding() {
        let mut prefs = UserPreferences {
            hotkey: HotkeyBinding {
                trigger: HotkeyTrigger::RightControl,
                mode: HotkeyMode::Toggle,
                keys: None,
            },
            dictation_hotkey: ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd".into(), "shift".into()],
            },
            ..openless_core::UserPreferences::default_for_profile(
                &persistence_paths().platform_profile(),
            )
        };

        super::sync_dictation_hotkey_legacy_fields(&mut prefs);

        assert_eq!(prefs.hotkey.trigger, HotkeyTrigger::Custom);
        let combo = prefs.custom_combo_hotkey.expect("combo binding saved");
        assert_eq!(combo.primary, "D");
        assert_eq!(
            combo.modifiers,
            vec!["cmd".to_string(), "shift".to_string()]
        );
    }

    #[test]
    fn sync_dictation_hotkey_clears_empty_custom_binding() {
        let mut prefs = UserPreferences {
            hotkey: HotkeyBinding {
                trigger: HotkeyTrigger::RightControl,
                mode: HotkeyMode::Toggle,
                keys: None,
            },
            custom_combo_hotkey: Some(ComboBinding {
                primary: "D".into(),
                modifiers: vec!["cmd".into(), "shift".into()],
            }),
            dictation_hotkey: ShortcutBinding {
                primary: " ".into(),
                modifiers: vec!["cmd".into()],
            },
            ..openless_core::UserPreferences::default_for_profile(
                &persistence_paths().platform_profile(),
            )
        };

        super::sync_dictation_hotkey_legacy_fields(&mut prefs);

        assert_eq!(prefs.hotkey.trigger, HotkeyTrigger::Custom);
        assert!(prefs.custom_combo_hotkey.is_none());
    }

    #[test]
    fn validate_combo_hotkey_rejects_bare_shift() {
        let result = super::validate_combo_hotkey(ComboBinding {
            primary: "Shift".into(),
            modifiers: vec![],
        });

        assert!(result.is_err());
    }

    #[test]
    fn combo_hotkey_bare_shift_rejection_matches_dictation_setter() {
        let binding = ShortcutBinding {
            primary: "Shift".into(),
            modifiers: vec![],
        };

        assert_eq!(
            super::reject_bare_shift_dictation_shortcut(&binding),
            Err("Shift 单键目前只能用于翻译快捷键".into())
        );
    }

    #[test]
    fn dictation_qa_overlap_rejects_same_modifier_only_binding() {
        let binding = ShortcutBinding {
            primary: "RightControl".into(),
            modifiers: vec![],
        };

        assert_eq!(
            super::reject_dictation_qa_hotkey_overlap(
                &binding,
                &binding,
                &persistence_paths().platform_profile()
            ),
            Err("QA 快捷键不能和听写快捷键相同".into())
        );
    }

    #[test]
    fn dictation_qa_overlap_rejects_same_combo_binding() {
        let dictation = ShortcutBinding {
            primary: ";".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        let qa = ShortcutBinding {
            primary: ";".into(),
            modifiers: vec!["control".into(), "shift".into()],
        };

        assert_eq!(
            super::reject_dictation_qa_hotkey_overlap(
                &dictation,
                &qa,
                &persistence_paths().platform_profile()
            ),
            Err("QA 快捷键不能和听写快捷键相同".into())
        );
    }

    #[test]
    fn dictation_qa_overlap_allows_distinct_bindings() {
        let dictation = ShortcutBinding {
            primary: "RightControl".into(),
            modifiers: vec![],
        };
        let qa = ShortcutBinding {
            primary: ";".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };

        assert!(super::reject_dictation_qa_hotkey_overlap(
            &dictation,
            &qa,
            &persistence_paths().platform_profile()
        )
        .is_ok());
    }

    #[test]
    fn dictation_translation_overlap_rejects_same_modifier_only_binding() {
        let binding = ShortcutBinding {
            primary: "RightControl".into(),
            modifiers: vec![],
        };

        assert_eq!(
            super::reject_dictation_translation_hotkey_overlap(
                &binding,
                &binding,
                &persistence_paths().platform_profile()
            ),
            Err("翻译快捷键不能和听写快捷键相同".into())
        );
    }

    #[test]
    fn dictation_translation_overlap_rejects_same_combo_binding() {
        let dictation = ShortcutBinding {
            primary: "T".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        let translation = ShortcutBinding {
            primary: "T".into(),
            modifiers: vec!["control".into(), "shift".into()],
        };

        assert_eq!(
            super::reject_dictation_translation_hotkey_overlap(
                &dictation,
                &translation,
                &persistence_paths().platform_profile()
            ),
            Err("翻译快捷键不能和听写快捷键相同".into())
        );
    }

    #[test]
    fn dictation_translation_overlap_allows_distinct_bindings() {
        let dictation = ShortcutBinding {
            primary: "RightControl".into(),
            modifiers: vec![],
        };
        let translation = ShortcutBinding {
            primary: "Shift".into(),
            modifiers: vec![],
        };

        assert!(super::reject_dictation_translation_hotkey_overlap(
            &dictation,
            &translation,
            &persistence_paths().platform_profile()
        )
        .is_ok());
    }

    #[test]
    fn parse_latest_beta_from_atom_picks_first_beta_tagged_entry() {
        // Fixture trimmed from a real `releases.atom`: one stable + one Beta
        // entry. Parsing must skip the stable entry (tag not ending in
        // -beta-tauri) and return the Beta.
        let body = r#"<?xml version="1.0"?>
<feed>
  <entry>
    <id>tag:github.com,2008:Repository/X/v1.2.23-tauri</id>
    <updated>2026-05-07T09:05:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.2.23-tauri"/>
    <title>OpenLess v1.2.23-tauri</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/X/v1.2.24-2-beta-tauri</id>
    <updated>2026-05-08T01:27:23Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.2.24-2-beta-tauri"/>
    <title>OpenLess v1.2.24-2-beta-tauri</title>
  </entry>
</feed>"#;
        let got = parse_latest_beta_from_atom(body).expect("must find a Beta entry");
        assert_eq!(got.tag_name, "v1.2.24-2-beta-tauri");
        assert_eq!(
            got.html_url,
            "https://github.com/Open-Less/openless/releases/tag/v1.2.24-2-beta-tauri"
        );
        assert_eq!(got.published_at, "2026-05-08T01:27:23Z");
    }

    #[test]
    fn parse_latest_beta_from_atom_prefers_modern_beta_tag_over_legacy_beta() {
        let body = r#"<?xml version="1.0"?>
<feed>
  <entry>
    <updated>2026-07-15T08:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-tauri"/>
  </entry>
  <entry>
    <updated>2026-07-15T07:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.1-tauri"/>
  </entry>
  <entry>
    <updated>2026-06-17T15:41:46Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.3.10-4-beta-tauri"/>
  </entry>
</feed>"#;

        let got = parse_latest_beta_from_atom(body).expect("must find the newest Beta entry");

        assert_eq!(got.tag_name, "v1.3.15-Beta.1-tauri");
        assert_eq!(got.published_at, "2026-07-15T07:00:00Z");
    }

    #[test]
    fn parse_latest_beta_from_atom_skips_malformed_modern_tags() {
        let body = r#"<feed>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/garbage-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/1.3.15-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15.0-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1..15-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.x-Beta.1-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.x-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.1-extra-tauri"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.1-tauri-extra"/></entry>
  <entry><link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.2-Beta.1-tauri"/></entry>
  <entry>
    <updated>2026-07-15T07:00:00Z</updated>
    <link href="https://github.com/Open-Less/openless/releases/tag/v1.3.15-Beta.1-tauri"/>
  </entry>
</feed>"#;

        let got = parse_latest_beta_from_atom(body).expect("must skip malformed Beta tags");

        assert_eq!(got.tag_name, "v1.3.15-Beta.1-tauri");
        assert_eq!(got.published_at, "2026-07-15T07:00:00Z");
    }

    #[test]
    fn parse_latest_beta_from_atom_returns_none_when_only_stable_releases() {
        let body = r#"<feed>
  <entry>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v1.2.23-tauri"/>
    <updated>2026-05-07T09:05:00Z</updated>
  </entry>
</feed>"#;
        assert!(parse_latest_beta_from_atom(body).is_none());
    }

    #[test]
    fn is_valid_session_id_accepts_canonical_uuid_v4() {
        // Canonical UUID-v4 literal: 8-4-4-4-12; lowercase, uppercase, and
        // mixed all accepted.
        assert!(is_valid_session_id("550e8400-e29b-41d4-a716-446655440000"));
        assert!(is_valid_session_id("550E8400-E29B-41D4-A716-446655440000"));
        assert!(is_valid_session_id("Abc12345-6789-abcd-EF01-234567890abc"));
    }

    #[test]
    fn is_valid_session_id_rejects_path_traversal_and_garbage() {
        assert!(!is_valid_session_id(""));
        assert!(!is_valid_session_id("../../etc/passwd"));
        assert!(!is_valid_session_id("..\\..\\windows\\system32"));
        // Right length but contains `/`: wrong dash positions or non-hex chars
        // are both rejected
        assert!(!is_valid_session_id("550e8400-e29b-41d4-a716-44665544/000"));
        assert!(!is_valid_session_id("550e8400_e29b_41d4_a716_446655440000")); // uses _ for -
                                                                               // non-hex char
        assert!(!is_valid_session_id("550e8400-e29b-41d4-a716-44665544000g"));
        // Wrong length (35 / 37)
        assert!(!is_valid_session_id("550e8400-e29b-41d4-a716-44665544000"));
        assert!(!is_valid_session_id(
            "550e8400-e29b-41d4-a716-4466554400000"
        ));
        // NUL byte
        assert!(!is_valid_session_id(
            "550e8400-e29b-41d4-a716-44665544\x00000"
        ));
        // Percent-encoding and absolute paths
        assert!(!is_valid_session_id("%2e%2e/recordings/x"));
        assert!(!is_valid_session_id("/Users/attacker/secret.wav"));
    }

    #[test]
    fn is_valid_local_pack_id_accepts_realistic_ids() {
        assert!(is_valid_local_pack_id("builtin.light"));
        assert!(is_valid_local_pack_id("builtin.structured"));
        assert!(is_valid_local_pack_id("custom.meeting"));
        assert!(is_valid_local_pack_id(
            "550e8400-e29b-41d4-a716-446655440000"
        ));
        assert!(is_valid_local_pack_id("my_pack_v2"));
        assert!(is_valid_local_pack_id("Pack-2026.05"));
    }

    #[test]
    fn is_valid_local_pack_id_rejects_path_traversal() {
        assert!(!is_valid_local_pack_id(""));
        assert!(!is_valid_local_pack_id("../etc/passwd"));
        assert!(!is_valid_local_pack_id("..\\windows\\system32"));
        assert!(!is_valid_local_pack_id("pack/../../etc"));
        assert!(!is_valid_local_pack_id("/abs/path"));
        assert!(!is_valid_local_pack_id("with space"));
        assert!(!is_valid_local_pack_id("with\x00null"));
        assert!(!is_valid_local_pack_id(&"a".repeat(129)));
    }
}
