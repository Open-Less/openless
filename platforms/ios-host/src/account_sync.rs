use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::local_migration_bundle::{BundleExportOptions, BundlePassword};
use openless_core::local_store::{
    LocalRecoveryReport, QuarantineRecord, QuarantinedCandidateSummary,
};
use openless_core::OpenLessBackend;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

fn invalid() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        "invalid account or sync request",
    )
}

fn take<T: DeserializeOwned>(args: &mut Value, name: &str) -> Result<T, BackendError> {
    let value = args
        .as_object_mut()
        .and_then(|o| o.remove(name))
        .ok_or_else(invalid)?;
    serde_json::from_value(value).map_err(|_| invalid())
}

fn optional(args: &mut Value, name: &str) -> Result<Option<String>, BackendError> {
    if args.get(name).is_none() {
        return Ok(None);
    }
    take(args, name)
}

fn encode(value: impl Serialize) -> Result<Value, BackendError> {
    serde_json::to_value(value)
        .map_err(|_| BackendError::new(BackendErrorCode::Internal, "cannot encode response"))
}

pub struct AccountSyncController {
    backend: Arc<OpenLessBackend>,
    app_version: String,
}

impl AccountSyncController {
    pub fn new(backend: Arc<OpenLessBackend>, app_version: String) -> Self {
        Self {
            backend,
            app_version,
        }
    }

    pub async fn dispatch(&self, action: &str, mut args: Value) -> Result<Value, BackendError> {
        let b = &self.backend;
        match action {
            "github_auth_status" => encode(b.github_auth_status().await?),
            "github_start_device_flow" => encode(b.github_start_device_flow().await?),
            "github_poll_device_flow" => encode(
                b.github_poll_device_flow(take(&mut args, "flowId")?)
                    .await?,
            ),
            "github_cancel_device_flow" => {
                b.github_cancel_device_flow(optional(&mut args, "flowId")?)
                    .await?;
                Ok(Value::Null)
            }
            "sign_out_account" => {
                b.sign_out_account().await?;
                Ok(Value::Null)
            }
            "sync_status" => encode(b.sync_status()?),
            "sync_cancel" => encode(b.sync_cancel()?),
            "sync_configure_official" => encode(
                b.sync_configure_official(take(&mut args, "scopes")?)
                    .await?,
            ),
            "sync_configure_custom_webdav" | "sync_probe_webdav" => {
                let url = take(&mut args, "url")?;
                let username = take(&mut args, "username")?;
                let password = take(&mut args, "password")?;
                if action == "sync_probe_webdav" {
                    encode(b.sync_probe_webdav(url, username, password).await?)
                } else {
                    encode(
                        b.sync_configure_custom_webdav(
                            url,
                            username,
                            password,
                            take(&mut args, "scopes")?,
                        )
                        .await?,
                    )
                }
            }
            "sync_create_vault" => encode(
                b.sync_create_vault(optional(&mut args, "passphrase")?)
                    .await?,
            ),
            "sync_pairing_request" => encode(
                b.sync_pairing_request(
                    take(&mut args, "vaultAddress")?,
                    take(&mut args, "remotePin")?,
                )
                .await?,
            ),
            "sync_approve_device" => encode(
                b.sync_approve_device(
                    take(&mut args, "requestJson")?,
                    take(&mut args, "verifiedFingerprint")?,
                )
                .await?,
            ),
            "sync_device_receipt" => encode(
                b.sync_device_receipt(take(&mut args, "deviceFingerprint")?)
                    .await?,
            ),
            "sync_enroll_device" => encode(
                b.sync_enroll_device(
                    take(&mut args, "receiptJson")?,
                    optional(&mut args, "passphrase")?,
                )
                .await?,
            ),
            "sync_recover_with_phrase" => encode(
                b.sync_recover_with_phrase(
                    take(&mut args, "recoveryPhrase")?,
                    optional(&mut args, "receiptJson")?,
                    optional(&mut args, "passphrase")?,
                )
                .await?,
            ),
            "sync_unlock" => encode(b.sync_unlock(take(&mut args, "passphrase")?).await?),
            "sync_lock" => encode(b.sync_lock().await?),
            "sync_change_local_passphrase" => encode(
                b.sync_change_local_passphrase(
                    optional(&mut args, "old")?,
                    optional(&mut args, "new")?,
                )
                .await?,
            ),
            "sync_list_devices" => encode(b.sync_list_devices().await?),
            "sync_revoke_device" => encode(
                b.sync_revoke_device(take(&mut args, "deviceFingerprint")?)
                    .await?,
            ),
            "sync_rotate_keys" => encode(b.sync_rotate_keys().await?),
            "sync_set_scopes" => encode(b.sync_set_scopes(take(&mut args, "scopes")?).await?),
            "sync_now" => encode(b.sync_now().await?),
            "sync_checkpoint" => encode(b.sync_checkpoint().await?),
            "sync_collect_garbage" => encode(b.sync_collect_garbage().await?),
            "sync_list_conflicts" => encode(b.sync_list_conflicts().await?),
            // Missing choice is invalid. Only an explicit null is a deletion.
            "sync_resolve_conflict" => encode(
                b.sync_resolve_conflict(
                    take(&mut args, "conflictId")?,
                    take(&mut args, "reviewedVersions")?,
                    take(&mut args, "choice")?,
                )
                .await?,
            ),
            "sync_disconnect" => encode(
                b.sync_disconnect(take(&mut args, "clearLocalSyncStateOnly")?)
                    .await?,
            ),
            "local_sync_recovery_status" => {
                Self::redact_local_recovery_report(&b.local_sync_recovery_status()?)
            }
            "local_sync_recovery_report" => self.get_local_sync_recovery_report().await,
            "retry_local_sync_recovery" => self.retry_local_sync_recovery().await,
            "quarantine_local_sync_recovery" => self.quarantine_local_sync_recovery().await,
            "accept_quarantined_local_state" => self.accept_quarantined_local_state(args).await,
            "inspect_quarantined_sync_recovery" => {
                self.inspect_quarantined_sync_recovery(args).await
            }
            "export_local_migration_bundle"
            | "inspect_local_migration_bundle"
            | "preview_local_migration_bundle"
            | "import_local_migration_bundle" => self.bundle(action, args).await,
            _ => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "unknown CoreHost action",
            )),
        }
    }

    async fn bundle(&self, action: &str, mut args: Value) -> Result<Value, BackendError> {
        let password = optional(&mut args, "password")?
            .map(|p| BundlePassword::new(Zeroizing::new(p).as_bytes()))
            .transpose()
            .map_err(|_| invalid())?;
        if action == "export_local_migration_bundle" {
            let artifact = self
                .backend
                .export_local_migration_bundle(BundleExportOptions {
                    mode: take(&mut args, "mode")?,
                    credential_policy: take(&mut args, "credentialPolicy")?,
                    password,
                    app_version: self.app_version.clone(),
                    portable_android_preferences: None,
                })
                .await?;
            return Ok(
                json!({"bytes":STANDARD.encode(&*artifact.bytes), "inspection":artifact.inspection}),
            );
        }
        let bytes = Zeroizing::new(
            STANDARD
                .decode(take::<String>(&mut args, "bytes")?)
                .map_err(|_| invalid())?,
        );
        if action == "inspect_local_migration_bundle" {
            return encode(self.backend.inspect_local_migration_bundle(&bytes)?);
        }
        let mode = take(&mut args, "mode")?;
        if action == "preview_local_migration_bundle" {
            return encode(
                self.backend
                    .preview_local_migration_bundle(&bytes, password, mode)
                    .await?,
            );
        }
        let choices: Vec<_> = take(&mut args, "choices")?;
        encode(
            self.backend
                .import_local_migration_bundle(
                    &bytes,
                    password,
                    mode,
                    &choices,
                    Some(take(&mut args, "expectedGeneration")?),
                    optional(&mut args, "expectedAndroidRevision")?,
                )
                .await?,
        )
    }
    fn redact_quarantine_record(record: &QuarantineRecord) -> Value {
        json!({
            "quarantineId": record.quarantine_id,
            "createdAt": record.created_at,
            "reason": record.reason,
            "preservedJournal": record.preserved_journal,
            "canInspectJournal": record.can_inspect_journal,
            "preservedLocalSnapshot": record.preserved_local_snapshot,
            "preservedProtectedCache": record.preserved_protected_cache,
        })
    }

    fn redact_local_recovery_report(report: &LocalRecoveryReport) -> Result<Value, BackendError> {
        let kind = serde_json::to_value(&report.kind).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to encode local recovery kind",
            )
        })?;
        Ok(json!({
            "kind": kind,
            "syncFenced": report.sync_fenced,
            "activeRestoreInProgress": report.active_restore_in_progress,
            "localRuntimeAvailable": report.local_runtime_available,
            "localEditingAvailable": report.local_editing_available,
            "pendingJournalReady": report.pending_journal_ready,
            "canRetryRecovery": report.can_retry_recovery,
            "canQuarantine": report.can_quarantine,
            "canAcceptQuarantinedLocal": report.can_accept_quarantined_local,
            "activeQuarantine": report.active_quarantine.as_ref().map(Self::redact_quarantine_record),
        }))
    }

    fn redact_quarantined_summary(
        summary: &QuarantinedCandidateSummary,
    ) -> Result<Value, BackendError> {
        let local_match = serde_json::to_value(summary.local_match).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to encode quarantined candidate match",
            )
        })?;
        Ok(json!({
            "quarantineId": summary.quarantine_id,
            "durablePhaseCommitted": summary.durable_phase_committed,
            "beforeDocumentCount": summary.before_document_count,
            "afterDocumentCount": summary.after_document_count,
            "localMatch": local_match,
            "journalAvailable": summary.journal_available,
        }))
    }

    fn parse_quarantine_id(args: &Value) -> Result<String, BackendError> {
        args["quarantineId"]
            .as_str()
            .or_else(|| args["quarantineID"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "quarantineId is required",
                )
            })
    }

    /// Strictly read-only local recovery report executed on a blocking pool thread so it
    /// works even while signed out and offline without performing writes or blocking the UI.
    pub async fn get_local_sync_recovery_report(&self) -> Result<Value, BackendError> {
        let backend = Arc::clone(&self.backend);
        let report = tokio::task::spawn_blocking(move || backend.local_sync_recovery_report())
            .await
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    "local sync recovery report task failed",
                )
            })??;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn retry_local_sync_recovery(&self) -> Result<Value, BackendError> {
        let report = self.backend.retry_local_sync_recovery().await?;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn quarantine_local_sync_recovery(&self) -> Result<Value, BackendError> {
        let report = self.backend.quarantine_local_sync_recovery().await?;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn accept_quarantined_local_state(&self, args: Value) -> Result<Value, BackendError> {
        let quarantine_id = Self::parse_quarantine_id(&args)?;
        let report = self
            .backend
            .accept_quarantined_local_state(&quarantine_id)
            .await?;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn inspect_quarantined_sync_recovery(
        &self,
        args: Value,
    ) -> Result<Value, BackendError> {
        let quarantine_id = Self::parse_quarantine_id(&args)?;
        let summary = self
            .backend
            .inspect_quarantined_sync_recovery(&quarantine_id)
            .await?;
        Self::redact_quarantined_summary(&summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreHost, CoreHostHandle, InitConfig, IosCredentialStore, NativeCallbacks};
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openless-ios-account-sync-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_host(root: &std::path::Path) -> CoreHostHandle {
        let creds = Arc::new(IosCredentialStore::in_memory().unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "2.0.3-test".into(),
            developer_mode: false,
        };
        CoreHost::create_with_credentials(
            cfg,
            NativeCallbacks {
                event: None,
                audio: None,
                context: 0,
            },
            creds,
        )
        .unwrap()
    }

    #[test]
    fn local_recovery_works_signed_out_offline_and_redacts_internal_ids() {
        let root = temp_dir("local-recovery-offline");
        let sync_dir = root.join("data").join("encrypted-sync");
        std::fs::create_dir_all(&sync_dir).unwrap();
        std::fs::write(sync_dir.join("generation.json"), b"{corrupt-json").unwrap();
        let host = make_host(&root);
        host.runtime.block_on(async {
            let initial = host
                .inner
                .account_sync
                .get_local_sync_recovery_report()
                .await
                .unwrap();
            assert_eq!(initial["kind"], "sync_metadata_dirty");
            assert_eq!(initial["syncFenced"], true);
            assert_eq!(initial["canQuarantine"], true);
            assert!(initial.get("pendingOperationId").is_none());
            assert!(initial.get("pendingScopeId").is_none());

            let quarantined = host
                .inner
                .account_sync
                .quarantine_local_sync_recovery()
                .await
                .unwrap();
            let quarantined = &quarantined["activeQuarantine"];
            assert_eq!(quarantined["reason"], "gate_metadata_fault");
            assert!(quarantined.get("previousOperationId").is_none());
            assert!(quarantined.get("previousScopeId").is_none());

            let post_q = host
                .inner
                .account_sync
                .get_local_sync_recovery_report()
                .await
                .unwrap();
            assert_eq!(post_q["kind"], "quarantined");
            assert_eq!(post_q["syncFenced"], true);
            assert_eq!(post_q["canAcceptQuarantinedLocal"], true);

            assert_eq!(&post_q["activeQuarantine"], quarantined);
            assert_eq!(quarantined["canInspectJournal"], false);
            assert!(host
                .inner
                .account_sync
                .accept_quarantined_local_state(json!({}))
                .await
                .is_err());
            let accepted = host
                .inner
                .account_sync
                .accept_quarantined_local_state(json!({"quarantineId":quarantined["quarantineId"]}))
                .await
                .unwrap();
            assert_eq!(accepted["kind"], "healthy");
            assert_eq!(accepted["syncFenced"], false);
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn disconnect_preserves_marketplace_and_local_journal() {
        use openless_core::credentials::{
            CredentialKey, CredentialNamespace, CredentialStore, SecretValue, SyncSecretAccount,
        };
        let root = temp_dir("disconnect");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let store = &host.inner.credentials;
            let github =
                CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token")
                    .unwrap();
            let journal =
                SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "b".repeat(64)))
                    .unwrap();
            store
                .write(github.clone(), SecretValue::new("fixture"))
                .await
                .unwrap();
            store
                .write_sync_secret(journal.clone(), SecretValue::new("journal"))
                .await
                .unwrap();
            let accounts = [
                "sync.device_seed",
                "sync.dav_password",
                "sync.session_token",
            ];
            for account in accounts {
                store
                    .write_sync_secret(
                        SyncSecretAccount::new(account).unwrap(),
                        SecretValue::new("opaque"),
                    )
                    .await
                    .unwrap();
            }
            assert!(host
                .inner
                .dispatch("sync_disconnect", json!({"clearLocalSyncStateOnly":false}))
                .await
                .is_err());
            host.inner
                .dispatch("sync_disconnect", json!({"clearLocalSyncStateOnly":true}))
                .await
                .unwrap();
            for account in accounts {
                assert!(store
                    .read_sync_secret(SyncSecretAccount::new(account).unwrap())
                    .await
                    .unwrap()
                    .is_none());
            }
            assert!(store.read_sync_secret(journal).await.unwrap().is_some());
            assert!(store.read(github).await.unwrap().is_some());
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn account_wire_contract_and_explicit_deletion() {
        use openless_core::sync::{PairingRequest, SyncConflict, SyncStatus};
        let expected = json!({"mode":"Disabled","state":"Unconfigured","vaultAddress":null,"vaultFingerprint":null,"remotePin":null,"deviceId":null,"scopes":["Core"],"pendingChanges":0,"conflictCount":0,"lastSyncedAt":null,"probe":"Unchecked","errorCode":null,"warningCode":null,"passphraseRequired":false});
        assert_eq!(encode(SyncStatus::default()).unwrap(), expected);
        let fixture =
            json!({"conflictId":"id","scope":"History","reviewedVersions":[null,"a","b"]});
        assert_eq!(
            encode(serde_json::from_value::<SyncConflict>(fixture.clone()).unwrap()).unwrap(),
            fixture
        );
        let pair = json!({"requestJson":"{ \"a\": 1 }","deviceFingerprint":"abc"});
        assert_eq!(
            encode(serde_json::from_value::<PairingRequest>(pair.clone()).unwrap()).unwrap(),
            pair
        );
        let root = temp_dir("wire");
        let host = make_host(&root);
        host.runtime.block_on(async {
            assert_eq!(
                host.inner.dispatch("sync_status", json!({})).await.unwrap(),
                expected
            );
            assert_eq!(
                host.inner
                    .dispatch("github_auth_status", json!({}))
                    .await
                    .unwrap(),
                json!({"signedIn":false})
            );
            assert_eq!(
                host.inner
                    .dispatch("sync_resolve_conflict", fixture)
                    .await
                    .unwrap_err()
                    .code,
                BackendErrorCode::InvalidArgument
            );
            assert_eq!(
                take::<Option<String>>(&mut json!({"choice":null}), "choice").unwrap(),
                None
            );
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }
}
