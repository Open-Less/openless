use super::{required, Host};
use serde_json::{json, Value};

struct RecoveryLog(std::sync::Mutex<std::fs::File>);
impl log::Log for RecoveryLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "openless_sync_recovery"
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            use std::io::Write;
            if let Ok(mut file) = self.0.lock() { let _ = writeln!(file, "{}", record.args()); }
        }
    }
    fn flush(&self) {}
}
pub(super) fn initialize_recovery_log(cache: &std::path::Path) {
    if let Ok(file) = std::fs::File::create(cache.join("sync-recovery.log")) {
        let logger = Box::leak(Box::new(RecoveryLog(std::sync::Mutex::new(file))));
        if log::set_logger(logger).is_ok() { log::set_max_level(log::LevelFilter::Warn); }
    }
}

pub(super) struct HarmonyRestoreEffects {
    pub backend: std::sync::Weak<openless_core::OpenLessBackend>,
}

impl openless_core::config::RestoreRuntimeEffects for HarmonyRestoreEffects {
    fn apply_target(
        &self,
        target: openless_core::UserPreferences,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        let backend = self.backend.clone();
        Box::pin(async move {
            let backend = backend.upgrade().ok_or_else(|| {
                openless_core::BackendError::new(
                    openless_core::BackendErrorCode::InvalidState,
                    "restore backend is unavailable",
                )
            })?;
            // Harmony has no desktop hotkey registration. Core has already
            // installed the target repositories under the exclusive lease;
            // converge ephemeral state without re-entering a settings write.
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            backend.reset_restored_runtime_preferences();
            Ok(())
        })
    }
}

/// Runs on the N-API async worker, never the ArkUI thread. Core owns consent,
/// password validation, authenticated encryption, durable keys and server scope.
pub(super) fn dispatch(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    let b = &host.backend;
    let remember = args["rememberKey"].as_bool().unwrap_or(false);
    host.runtime.block_on(async {
        let result = match command {
            "cloud_sync_e2ee_status" => b.cloud_sync_e2ee_status(),
            "cloud_sync_e2ee_refresh_backup_metadata" => {
                b.cloud_sync_e2ee_refresh_backup_metadata().await
            }
            "cloud_sync_e2ee_prepare_enable" => {
                return b
                    .cloud_sync_e2ee_prepare_enable(
                        required(args, "consentVersion")?.into(),
                        serde_json::from_value(args["expectedScope"].clone())
                            .map_err(|e| e.to_string())?,
                    )
                    .await
                    .map(|v| json!(v))
                    .map_err(sync_error)
            }
            "cloud_sync_e2ee_create" => {
                b.cloud_sync_e2ee_create(
                    required(args, "password")?.into(),
                    required(args, "passwordConfirmation")?.into(),
                    remember,
                    required(args, "consentVersion")?.into(),
                    required(args, "observedRevision")?.into(),
                )
                .await
            }
            "cloud_sync_e2ee_unlock" => {
                b.cloud_sync_e2ee_unlock(required(args, "password")?.into(), remember)
                    .await
            }
            "cloud_sync_e2ee_preview_restore" => {
                return b
                    .cloud_sync_e2ee_preview_restore(required(args, "observedRevision")?.into())
                    .await
                    .map(|v| json!(v))
                    .map_err(sync_error)
            }
            "cloud_sync_e2ee_apply_restore" => {
                b.cloud_sync_e2ee_apply_restore(
                    required(args, "previewId")?.into(),
                    serde_json::from_value(args["mode"].clone()).map_err(|e| e.to_string())?,
                    serde_json::from_value(args["conflictChoices"].clone())
                        .map_err(|e| e.to_string())?,
                )
                .await
            }
            "cloud_sync_e2ee_lock" => b.cloud_sync_e2ee_lock().await,
            "cloud_sync_e2ee_set_enabled" => {
                b.cloud_sync_e2ee_set_enabled(args["enabled"].as_bool().ok_or("enabled required")?)
                    .await
            }
            "cloud_sync_e2ee_sync_now" => b.cloud_sync_e2ee_sync_now().await,
            "cloud_sync_e2ee_configure_server" => {
                b.cloud_sync_e2ee_configure_server(
                    args["origin"].as_str().map(str::to_owned),
                    required(args, "token")?.into(),
                )
                .await
            }
            "cloud_sync_e2ee_sign_in_with_token" => b.cloud_sync_e2ee_sign_in_with_token().await,
            "cloud_sync_e2ee_sign_out" => b.cloud_sync_e2ee_sign_out().await,
            "cloud_sync_e2ee_change_password" => {
                b.cloud_sync_e2ee_change_password(
                    required(args, "currentPassword")?.into(),
                    required(args, "newPassword")?.into(),
                    required(args, "confirmation")?.into(),
                    remember,
                )
                .await
            }
            _ => return Err("unsupported encrypted sync command".into()),
        };
        result.map(|v| json!(v)).map_err(sync_error)
    })
}

// Preserve the value-free reason, never Core details, tokens or passwords.
fn sync_error(error: openless_core::BackendError) -> String {
    let reason = error
        .details
        .as_ref()
        .and_then(|v| v.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or("sync_failed");
    if !reason.is_empty()
        && reason.len() <= 80
        && reason.bytes().all(|v| v.is_ascii_lowercase() || v == b'_')
    {
        format!("e2ee:{reason}")
    } else {
        "e2ee:sync_failed".into()
    }
}

#[cfg(test)]
#[path = "encrypted_sync_tests.rs"]
mod restore_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_errors_preserve_safe_reasons_without_secret_details() {
        let mut error = openless_core::BackendError::new(
            openless_core::BackendErrorCode::InvalidArgument,
            "secret-password-canary",
        );
        error.details =
            Some(json!({"reason":"weak_password", "password":"secret-password-canary"}));
        assert_eq!(sync_error(error.clone()), "e2ee:weak_password");
        error.details = Some(json!({"reason":"Secret token canary"}));
        assert_eq!(sync_error(error), "e2ee:sync_failed");
    }

    #[test]
    fn asset_hydration_precedes_local_journal_recovery_on_cold_boot() {
        let root = std::env::temp_dir().join(format!(
            "harmony-e2ee-cold-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = root.join("data");
        let cache = root.join("cache");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
        let host =
            crate::build_unstarted_host(data.clone(), cache.clone(), runtime.clone()).unwrap();
        assert_eq!(host.credentials.dirty_records().unwrap(), json!([]));
        crate::dispatch(&host, "__credentials_ready", json!({})).unwrap();
        // A real local settings write creates the wrapping key (an untouched,
        // signed-out installation has no encrypted files yet).
        dispatch(
            &host,
            "cloud_sync_e2ee_configure_server",
            &json!({"origin":null,"token":""}),
        )
        .unwrap();
        let settings = crate::dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        let saved = crate::dispatch(
            &host,
            "update_setting_fields",
            json!({
                "expectedRevision": settings["revision"],
                "edits": {
                    "/harmonySystemSpeechEnabled": false,
                    "/audioEnhancementEnabled": true,
                    "/audioDsp/noiseReduction": "spectral",
                    "/audioDsp/gainDb": 6,
                    "/audioDsp/agcEnabled": true,
                    "/audioDsp/vadEnabled": true,
                    "/audioDsp/vadThresholdDb": -40
                }
            }),
        )
        .unwrap();
        assert_eq!(saved["preferences"]["audioDsp"]["gainDb"], 6);
        let writes = host.credentials.dirty_records().unwrap();
        assert!(
            !writes.as_array().unwrap().is_empty(),
            "real local wrapping key must be queued for Asset storage"
        );
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        let cold = crate::build_unstarted_host(data, cache, runtime).unwrap();
        assert_eq!(cold.credentials.dirty_records().unwrap(), json!([]));
        for record in writes
            .as_array()
            .unwrap()
            .iter()
            .filter(|record| record["value"].is_string())
        {
            crate::dispatch(&cold, "__hydrate_credential", record.clone()).unwrap();
        }
        crate::dispatch(&cold, "__credentials_ready", json!({})).unwrap();
        assert_eq!(
            dispatch(&cold, "cloud_sync_e2ee_status", &json!({})).unwrap()["recoveryRequired"],
            false
        );
        assert_eq!(
            cold.credentials.dirty_records().unwrap(),
            json!([]),
            "restored wrapping key must never be regenerated"
        );
        let persisted = crate::dispatch(&cold, "get_settings_snapshot", json!({})).unwrap();
        assert_eq!(
            persisted["preferences"]["harmonySystemSpeechEnabled"],
            false
        );
        assert_eq!(persisted["preferences"]["audioEnhancementEnabled"], true);
        assert_eq!(
            persisted["preferences"]["audioDsp"]["noiseReduction"],
            "spectral"
        );
        assert_eq!(persisted["preferences"]["audioDsp"]["gainDb"], 6);
        assert_eq!(persisted["preferences"]["audioDsp"]["vadEnabled"], true);
        assert_eq!(persisted["preferences"]["audioDsp"]["vadThresholdDb"], -40);
        cold.runtime.block_on(cold.backend.shutdown()).unwrap();
        drop(cold);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn production_host_exposes_real_e2ee_service_and_rejects_unsafe_enable() {
        let root = std::env::temp_dir().join(format!(
            "harmony-e2ee-host-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = root.join("data");
        let cache = root.join("cache");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let host = crate::build_host(
            data,
            cache,
            std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap()),
        )
        .unwrap();
        let status = dispatch(&host, "cloud_sync_e2ee_status", &json!({})).unwrap();
        assert_eq!(status["enabled"], false);
        assert_eq!(
            status["serviceOrigin"],
            openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN
        );
        assert!(dispatch(
            &host,
            "cloud_sync_e2ee_set_enabled",
            &json!({"enabled":true})
        )
        .is_err());
        assert!(dispatch(
            &host,
            "cloud_sync_e2ee_configure_server",
            &json!({"origin":"http://127.0.0.1", "token":"fixture"})
        )
        .is_err());
        assert!(dispatch(&host, "cloud_sync_e2ee_create", &json!({})).is_err());
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        let _ = std::fs::remove_dir_all(root);
    }
}
