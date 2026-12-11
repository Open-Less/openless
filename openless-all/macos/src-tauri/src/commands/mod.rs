//! macOS Tauri IPC surface: re-exports all shared commands from
//! `openless_desktop_tauri::commands` and adds the macOS-only commands.
#![allow(unused_imports)]

mod dictation_references;

pub use dictation_references::*;
pub use openless_desktop_tauri::commands::*;

#[tauri::command]
pub fn get_macos_microphone_mode() -> crate::macos_mic_mode::MacosMicrophoneModeSnapshot {
    crate::macos_mic_mode::snapshot()
}

#[tauri::command]
pub fn open_macos_microphone_mode_picker() -> Result<(), String> {
    crate::macos_mic_mode::open_picker()
}

/// Probe the body text around the host app's cursor once (debug-only entry point).
#[tauri::command]
pub async fn debug_read_cursor_context(
    budget_chars: Option<usize>,
    delay_ms: Option<u64>,
) -> crate::host_document::HostDocumentReadResult {
    if let Some(delay) = delay_ms.filter(|ms| *ms > 0) {
        tokio::time::sleep(std::time::Duration::from_millis(delay.min(30_000))).await;
    }
    let budget = budget_chars
        .filter(|chars| *chars > 0)
        .unwrap_or(crate::host_document::DEFAULT_BUDGET_CHARS)
        .min(crate::host_document::MAX_BUDGET_CHARS);

    let result = crate::host_document::probe_around_cursor(budget).await;
    log::info!(
        "[cursor-context] status={:?} reason={:?} chars={} elapsed={}ms",
        result.status,
        result.reason,
        result
            .window
            .as_ref()
            .map(|w| w.text.chars().count())
            .unwrap_or(0),
        result.elapsed_ms,
    );
    result
}

#[cfg(test)]
mod tests {
    use openless_desktop_tauri::commands::credentials::{
        asr_configured_for_provider, local_asr_release_plan_for_provider,
    };

    use crate::persistence::CredentialsSnapshot;

    fn snapshot() -> CredentialsSnapshot {
        CredentialsSnapshot::default()
    }

    #[test]
    fn credentials_status_follows_active_asr_provider_requirements() {
        crate::init_desktop_hooks();
        let volcengine = CredentialsSnapshot {
            volcengine_app_key: Some("app".into()),
            volcengine_access_key: Some("access".into()),
            volcengine_resource_id: Some("resource".into()),
            volcengine_auth_mode: None,
            ..snapshot()
        };
        assert!(asr_configured_for_provider("volcengine", &volcengine));

        let volcengine_no_access = CredentialsSnapshot {
            volcengine_app_key: Some("app".into()),
            volcengine_resource_id: Some("resource".into()),
            ..snapshot()
        };
        assert!(!asr_configured_for_provider(
            "volcengine",
            &volcengine_no_access
        ));

        let volcengine_api_key = CredentialsSnapshot {
            volcengine_api_key: Some("key".into()),
            volcengine_resource_id: Some("resource".into()),
            volcengine_auth_mode: Some("api_key".into()),
            ..snapshot()
        };
        assert!(asr_configured_for_provider(
            "volcengine",
            &volcengine_api_key
        ));
        let volcengine_api_key_missing = CredentialsSnapshot {
            volcengine_access_key: Some("old-access-token".into()),
            volcengine_resource_id: Some("resource".into()),
            volcengine_auth_mode: Some("api_key".into()),
            ..snapshot()
        };
        assert!(!asr_configured_for_provider(
            "volcengine",
            &volcengine_api_key_missing
        ));

        let whisper_key_only = CredentialsSnapshot {
            asr_api_key: Some("key".into()),
            ..snapshot()
        };
        assert!(asr_configured_for_provider("whisper", &whisper_key_only));
        assert!(asr_configured_for_provider(
            crate::asr::bailian::PROVIDER_ID,
            &whisper_key_only
        ));

        let whisper_keyless_ready = CredentialsSnapshot {
            asr_endpoint: Some("https://api.openai.com/v1".into()),
            asr_model: Some("whisper-1".into()),
            ..snapshot()
        };
        assert!(!asr_configured_for_provider(
            "whisper",
            &whisper_keyless_ready
        ));
        assert!(!asr_configured_for_provider(
            crate::asr::bailian::PROVIDER_ID,
            &whisper_keyless_ready
        ));

        for provider in [
            crate::asr::local::PROVIDER_ID,
            crate::asr::local::LOCAL_QWEN3_C_PROVIDER_ID,
            crate::asr::local::LOCAL_QWEN3_MLX_PROVIDER_ID,
            "local-whisper",
            "apple-whisper",
        ] {
            assert!(!asr_configured_for_provider(provider, &snapshot()));
        }

        assert!(asr_configured_for_provider("apple-speech", &snapshot()));
        assert!(!asr_configured_for_provider(
            super::FOUNDRY_LOCAL_PROVIDER_ID,
            &snapshot()
        ));
        assert!(!asr_configured_for_provider(
            crate::asr::local::sherpa::PROVIDER_ID,
            &snapshot()
        ));
    }

    #[test]
    fn credentials_status_treats_foundry_local_asr_as_configured() {
        crate::init_desktop_hooks();
        assert!(!asr_configured_for_provider(
            super::FOUNDRY_LOCAL_PROVIDER_ID,
            &CredentialsSnapshot::default()
        ));
    }

    #[test]
    fn provider_switch_release_plan_covers_inactive_local_runtimes() {
        let qwen = local_asr_release_plan_for_provider(crate::asr::local::PROVIDER_ID);
        assert!(!qwen.qwen);
        assert!(qwen.whisper);
        assert!(qwen.foundry);
        assert!(qwen.sherpa);

        let qwen_c =
            local_asr_release_plan_for_provider(crate::asr::local::LOCAL_QWEN3_C_PROVIDER_ID);
        assert!(!qwen_c.qwen);
        assert!(qwen_c.whisper);

        let whisper =
            local_asr_release_plan_for_provider(crate::asr::local::LOCAL_WHISPER_PROVIDER_ID);
        assert!(whisper.qwen);
        assert!(!whisper.whisper);
        assert!(whisper.foundry);
        assert!(whisper.sherpa);

        let foundry = local_asr_release_plan_for_provider(super::FOUNDRY_LOCAL_PROVIDER_ID);
        assert!(foundry.qwen);
        assert!(foundry.whisper);
        assert!(!foundry.foundry);
        assert!(foundry.sherpa);

        let sherpa = local_asr_release_plan_for_provider(crate::asr::local::sherpa::PROVIDER_ID);
        assert!(sherpa.qwen);
        assert!(sherpa.whisper);
        assert!(sherpa.foundry);
        assert!(!sherpa.sherpa);

        let cloud = local_asr_release_plan_for_provider("volcengine");
        assert!(cloud.qwen);
        assert!(cloud.whisper);
        assert!(cloud.foundry);
        assert!(cloud.sherpa);
    }
}
