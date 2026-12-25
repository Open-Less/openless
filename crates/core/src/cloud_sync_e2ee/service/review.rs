//! Restore previews and explicit conflict decisions, bound to one local and remote revision.

use super::*;

impl EncryptedSyncService {
    pub(super) async fn make_preview(
        &self,
        runtime: &mut Runtime,
        remote_full: ValidatedSyncDocuments,
    ) -> SyncResult<RestorePreview> {
        let scope = self.active_scope(runtime)?;
        let local = self.export_local(scope.clone()).await?;
        let remote = self.sync_documents_at(
            remote_full.documents().clone(),
            remote_full.observed_revision(),
        )?;
        let local_sync = self.sync_documents_at(
            local.documents.documents().clone(),
            local.documents.observed_revision(),
        )?;
        let baseline = self.baseline_documents(runtime)?;
        let merged = documents::diff_sync_documents(baseline.as_ref(), &local_sync, &remote)
            .map_err(document_error)?;
        // Only style names are displayable metadata. Do not forward document
        // values (credentials, prompts, history or icon contents) to the review UI.
        let style_label = |docs: &ValidatedSyncDocuments, id: &str| -> Option<String> {
            let doc = docs
                .documents()
                .documents
                .iter()
                .find(|doc| doc.kind == DocumentKind::StylePacks && doc.id == id)?;
            style_review_label(doc.kind, &doc.value)
        };
        let conflicts = merged
            .conflicts()
            .iter()
            .map(|conflict| SyncConflictItem {
                id: conflict.conflict_id.clone(),
                kind: wire_name(&conflict.kind),
                reason: wire_name(&conflict.reason),
                local_label: style_label(&local.documents, &conflict.document_id),
                cloud_label: style_label(&remote, &conflict.document_id),
            })
            .collect();
        let mut counts = BTreeMap::new();
        for doc in &remote.documents().documents {
            *counts.entry(wire_name(&doc.kind)).or_insert(0) += 1;
        }
        let local_updated_at = self.0.data.local_modified_at();
        let remote_updated_at = Some(remote.documents().exported_at.clone());
        let recommended_mode = Some(recommended_restore_mode(
            local_updated_at.as_deref(),
            remote_updated_at.as_deref(),
        ));
        let device_settings_to_review = if self.0.config.mobile_product_whitelist {
            Vec::new()
        } else {
            remote
                .documents()
                .documents
                .iter()
                .filter(|d| d.kind == DocumentKind::DeviceProfile)
                .map(|_| "device_profile".to_string())
                .take(1)
                .collect()
        };
        let public = RestorePreview {
            preview_id: uuid::Uuid::new_v4().to_string(),
            unconfirmed_operation_id: self
                .reviewable_pending(runtime)
                .await?
                .map(|p| p.operation_id),
            observed_revision: remote.observed_revision().as_str().into(),
            local_generation: local.generation.as_str().into(),
            counts,
            device_settings_to_review,
            conflicts,
            local_updated_at,
            remote_updated_at,
            local_device_os: Some(self.0.data.device().os.clone()),
            remote_device_os: Some(remote.documents().source_device.os.clone()),
            recommended_mode,
        };
        runtime.preview = Some(PreviewState {
            public: public.clone(),
            remote,
            remote_full,
            local,
            baseline,
            vault_id: scope.vault_id.clone(),
            key_id: scope.key_id.clone(),
        });
        self.0.events.publish(
            None,
            BackendEventKind::CloudSyncConflictDetected(EncryptedSyncConflictEvent {
                sequence: self
                    .0
                    .sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .saturating_add(1)
                    .to_string(),
                service_origin: scope.service_origin.clone(),
                account_id: scope.owner_github_id,
                vault_id: scope.vault_id,
                task_id: self.status().task_id,
                preview: public.clone(),
            }),
        );
        Ok(public)
    }

    pub(crate) async fn preview_restore(
        &self,
        observed_revision: String,
    ) -> SyncResult<RestorePreview> {
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.reconcile_for_review(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            if self.metadata(&runtime)?.value().revision != observed {
                return Err(error("stale_preview"));
            }
            let key = self.unlocked(&runtime)?;
            let snapshot = self.download(&mut runtime).await?;
            let remote = self.decrypt(&runtime, snapshot.clone(), key).await?;
            runtime.snapshot = Some(snapshot.into_tip());
            self.current_account(&runtime).await?;
            self.make_preview(&mut runtime, remote).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result
    }

    pub(crate) async fn apply_restore(
        &self,
        preview_id: String,
        mode: RestoreMode,
        choices: Vec<SyncConflictChoice>,
    ) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.current_account(&runtime).await?;
            let key = self.unlocked(&runtime)?;
            self.refresh_metadata(&mut runtime).await?;
            let preview = runtime
                .preview
                .as_ref()
                .ok_or_else(|| error("stale_preview"))?;
            let scope = self.active_scope(&runtime)?;
            if preview.public.preview_id != preview_id
                || self.metadata(&runtime)?.value().revision.as_str()
                    != preview.public.observed_revision
                || self.0.data.generation()?.as_str() != preview.public.local_generation
                || scope.vault_id != preview.vault_id
                || scope.key_id != preview.key_id
            {
                return Err(error("stale_preview"));
            }
            let local_sync = self.sync_documents_at(
                preview.local.documents.documents().clone(),
                preview.local.documents.observed_revision(),
            )?;
            let remote = self.sync_documents_at(
                preview.remote.documents().clone(),
                preview.remote.observed_revision(),
            )?;
            let remote_full = preview.remote_full.clone();
            let reviewed_operation = preview.public.unconfirmed_operation_id.clone();
            let local_generation = preview.local.generation;
            let local_raw_docs = preview.local.documents.documents().clone();
            if mode == RestoreMode::KeepLocal {
                let target_device = self.0.data.device();
                let upload_scoped =
                    build_keep_local_upload(&local_sync, &remote, &target_device.id)?;
                let upload_docs = self.prepare_upload(&upload_scoped, remote_full.documents())?;
                let reconciled =
                    self.reconcile_upload_style_references(&upload_scoped, &remote_full)?;
                let mut generation = local_generation;
                let snapshot_meta = runtime
                    .snapshot
                    .as_ref()
                    .ok_or_else(|| error("stale_preview"))?
                    .clone();
                self.current_account(&runtime).await?;
                self.retire_reviewed_pending(&mut runtime, reviewed_operation.as_deref())
                    .await?;
                runtime.preview = None;
                if !self.0.cancelled.load(Ordering::Acquire) {
                    runtime.settings.enabled = true;
                }
                if !same_documents(upload_scoped.documents(), reconciled.documents()) {
                    let desired = self.prepare_local_restore(
                        &reconciled,
                        &local_raw_docs,
                        remote.observed_revision(),
                    )?;
                    let applied = self
                        .0
                        .data
                        .restore(
                            desired,
                            RestoreContext {
                                scope: scope.clone(),
                                operation_id: uuid::Uuid::new_v4().to_string(),
                                observed_revision: remote.observed_revision(),
                                local_generation,
                                target_device: self.0.data.device(),
                            },
                        )
                        .await?;
                    generation = applied.generation;
                    self.emit_restored(&scope, &applied);
                }
                if same_documents(
                    upload_docs.documents(),
                    if self.0.config.mobile_product_whitelist {
                        remote_full.documents()
                    } else {
                        remote.documents()
                    },
                ) {
                    let baseline = Baseline {
                        revision: remote.observed_revision(),
                        vault_id: UuidV4::parse(&scope.vault_id).map_err(protocol_error)?,
                        documents: remote_full.documents().clone(),
                        mobile_whitelist_version: self.mobile_whitelist_version(),
                    };
                    self.0
                        .local
                        .write(&self.image_owner(&runtime)?, "baseline", baseline.clone())
                        .await?;
                    self.0
                        .data
                        .baseline(scope, remote.documents().clone(), baseline.revision)
                        .await?;
                    runtime.baseline = Some(baseline);
                    runtime.settings.last_generation = Some(generation.as_str().into());
                    runtime.settings.last_success = Some(chrono::Utc::now().to_rfc3339());
                    self.save_settings(&runtime).await?;
                    return Ok(());
                }
                self.save_settings(&runtime).await?;
                self.check_cancelled()?;
                let documents = upload_docs.documents().clone();
                let context = EncryptContext {
                    owner_github_id: snapshot_meta.owner_github_id,
                    vault_id: snapshot_meta.vault_id,
                    key_id: snapshot_meta.key_id,
                    base_revision: self.metadata(&runtime)?.value().revision,
                    operation_id: UuidV4::random().map_err(protocol_error)?,
                    kind: UploadKind::Snapshot,
                    kdf: snapshot_meta.kdf,
                };
                let encrypted = tokio::task::spawn_blocking(move || {
                    crypto::encrypt_snapshot(&documents, &context, &key).map_err(protocol_error)
                })
                .await
                .map_err(|_| error("crypto_worker_failed"))??;
                let captured_upload = ExportedDocuments {
                    documents: upload_docs,
                    generation,
                    materialized_preferences: false,
                };
                return self
                    .upload(&mut runtime, encrypted, captured_upload, None)
                    .await;
            }
            let desired_sync = match mode {
                RestoreMode::Replace
                    if !self.0.config.mobile_product_whitelist
                        && documents::mobile_whitelist::is_mobile_only_snapshot(&remote_full) =>
                {
                    documents::mobile_whitelist::overlay_local_settings_for_restore(
                        &remote,
                        &local_raw_docs,
                    )
                    .map_err(document_error)?
                }
                RestoreMode::Replace => remote.clone(),
                RestoreMode::Merge => {
                    let choices: Vec<documents::ConflictChoice> = choices
                        .into_iter()
                        .map(|c| documents::ConflictChoice {
                            conflict_id: c.id,
                            side: match c.side {
                                ConflictSide::Local => documents::ConflictSide::Local,
                                ConflictSide::Cloud => documents::ConflictSide::Remote,
                            },
                        })
                        .collect();
                    documents::diff_sync_documents(preview.baseline.as_ref(), &local_sync, &remote)
                        .map_err(document_error)?
                        .resolve(&choices)
                        .map_err(document_error)?
                }
                RestoreMode::KeepLocal => unreachable!("handled above"),
            };
            let desired_sync =
                self.reconcile_upload_style_references(&desired_sync, &remote_full)?;
            let desired = self.prepare_local_restore(
                &desired_sync,
                &local_raw_docs,
                remote.observed_revision(),
            )?;
            let context = RestoreContext {
                scope: scope.clone(),
                operation_id: uuid::Uuid::new_v4().to_string(),
                observed_revision: remote.observed_revision(),
                local_generation,
                target_device: self.0.data.device(),
            };
            self.current_account(&runtime).await?;
            self.retire_reviewed_pending(&mut runtime, reviewed_operation.as_deref())
                .await?;
            // After journal prepare, cancellation must finish commit/rollback.
            let applied = self.0.data.restore(desired, context).await?;
            let applied_sync = self.sync_documents_at(
                applied.documents.documents().clone(),
                applied.documents.observed_revision(),
            )?;
            let baseline = Baseline {
                revision: remote.observed_revision(),
                vault_id: UuidV4::parse(&scope.vault_id).map_err(protocol_error)?,
                documents: remote_full.documents().clone(),
                mobile_whitelist_version: self.mobile_whitelist_version(),
            };
            self.0
                .local
                .write(&self.image_owner(&runtime)?, "baseline", baseline.clone())
                .await?;
            self.0
                .data
                .baseline(scope.clone(), remote.documents().clone(), baseline.revision)
                .await?;
            runtime.baseline = Some(baseline);
            runtime.preview = None;
            runtime.settings.last_generation =
                if same_documents(applied_sync.documents(), remote.documents()) {
                    Some(applied.generation.as_str().into())
                } else {
                    None
                };
            if !self.0.cancelled.load(Ordering::Acquire) {
                runtime.settings.enabled = true;
            }
            self.save_settings(&runtime).await?;
            self.emit_restored(&scope, &applied);
            self.check_cancelled()?;
            // A local conflict choice can differ from the current cloud head.
            // Use the same CAS/merge path to upload it, never claim it synced early.
            self.run_once(&mut runtime).await
        }
        .await;
        if result.is_ok() && runtime.settings.enabled && !self.0.cancelled.load(Ordering::Acquire) {
            self.0.auto_suspended.store(false, Ordering::Release);
        }
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }
}

fn wire_name(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

fn build_keep_local_upload(
    local_sync: &ValidatedSyncDocuments,
    remote_sync: &ValidatedSyncDocuments,
    local_device_id: &str,
) -> SyncResult<ValidatedSyncDocuments> {
    let mut set = local_sync.documents().clone();
    // Preserve other platforms'/devices' own hotkeys and device profiles when this device
    // wins a conflict so macOS/Windows/Linux/mobile keybindings never overwrite one another.
    for doc in &remote_sync.documents().documents {
        if doc.kind == DocumentKind::DeviceProfile
            && doc.id != local_device_id
            && !set.documents.iter().any(|existing| {
                existing.kind == DocumentKind::DeviceProfile && existing.id == doc.id
            })
        {
            set.documents.push(doc.clone());
        }
    }
    let deleted_at = chrono::Utc::now().to_rfc3339();
    documents::record_missing_tombstones(set, remote_sync, &deleted_at).map_err(document_error)
}

fn recommended_restore_mode(
    local_updated_at: Option<&str>,
    remote_updated_at: Option<&str>,
) -> RestoreMode {
    let parse = |raw: Option<&str>| {
        raw.and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            .map(|dt| dt.with_timezone(&chrono::Utc))
    };
    match (parse(local_updated_at), parse(remote_updated_at)) {
        (Some(local), Some(remote)) if local > remote => RestoreMode::KeepLocal,
        _ => RestoreMode::Replace,
    }
}

fn style_review_label(kind: DocumentKind, value: &serde_json::Value) -> Option<String> {
    if kind != DocumentKind::StylePacks {
        return None;
    }
    let name = value.pointer("/pack/name")?.as_str()?;
    let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod conflict_labels_tests {
    use super::*;
    #[test]
    fn review_only_exposes_bounded_style_names_not_document_contents() {
        let value = serde_json::json!({ "pack": { "name": "My Style", "prompt": "PRIVATE PROMPT" }, "apiKey": "PRIVATE KEY", "icon": "PRIVATE ICON" });
        assert_eq!(
            style_review_label(DocumentKind::StylePacks, &value).as_deref(),
            Some("My Style")
        );
        assert!(style_review_label(DocumentKind::Channels, &value).is_none());
        assert!(style_review_label(DocumentKind::History, &value).is_none());
        let long = serde_json::json!({"pack": {"name": format!("\\n{}", "中".repeat(200))}});
        assert_eq!(
            style_review_label(DocumentKind::StylePacks, &long)
                .unwrap()
                .chars()
                .count(),
            100
        );
    }
}

#[cfg(test)]
mod sync_policy_tests {
    use super::*;
    use openless_sync_client::types::LogicalDocument;
    use serde_json::json;

    fn sample_device(id: &str, os: &str) -> SourceDevice {
        SourceDevice {
            id: id.into(),
            os: os.into(),
            arch: "aarch64".into(),
            app_version: "2.0.3-Beta.4".into(),
        }
    }

    fn device_profile_doc(device: &SourceDevice, hotkey_key: &str) -> LogicalDocument {
        LogicalDocument {
            id: device.id.clone(),
            kind: DocumentKind::DeviceProfile,
            schema_version: 1,
            value: json!({
                "device": device,
                "preferences": { "hotkey": { "key": hotkey_key } },
                "channels": [],
                "providerCredentials": [],
                "windowPositions": []
            }),
        }
    }

    #[test]
    fn recommended_mode_prefers_latest_modified_side() {
        assert_eq!(
            recommended_restore_mode(Some("2026-11-30T16:45:00Z"), Some("2026-11-30T16:30:00Z"),),
            RestoreMode::KeepLocal
        );
        assert_eq!(
            recommended_restore_mode(Some("2026-11-30T16:20:00Z"), Some("2026-11-30T16:30:00Z"),),
            RestoreMode::Replace
        );
        assert_eq!(
            recommended_restore_mode(None, Some("2026-11-30T16:30:00Z")),
            RestoreMode::Replace
        );
    }

    #[test]
    fn keep_local_upload_preserves_history_and_other_platform_device_profile() {
        let mac = sample_device("11111111-1111-4111-8111-111111111111", "macos");
        let win = sample_device("22222222-2222-4222-8222-222222222222", "windows");
        let rev = Revision::parse("5").unwrap();

        let local_raw = DocumentSet {
            schema_version: 1,
            exported_at: "2026-11-30T16:45:00Z".into(),
            source_device: mac.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("formal"),
                },
                LogicalDocument {
                    id: "33333333-3333-4333-8333-333333333333".into(),
                    kind: DocumentKind::History,
                    schema_version: 1,
                    value: json!({
                        "id": "33333333-3333-4333-8333-333333333333",
                        "createdAt": "2026-11-30T16:40:00Z",
                        "rawTranscript": "local only",
                        "finalText": "local only",
                        "mode": "raw",
                        "insertStatus": "inserted",
                        "hasAudioRecording": false,
                        "sortIndex": 0
                    }),
                },
                device_profile_doc(&mac, "Fn"),
            ],
            tombstones: vec![],
        };
        let remote_raw = DocumentSet {
            schema_version: 1,
            exported_at: "2026-11-30T16:30:00Z".into(),
            source_device: win.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("light"),
                },
                device_profile_doc(&win, "RightAlt"),
            ],
            tombstones: vec![],
        };

        let local_sync = documents::validate_sync_documents(local_raw, rev).unwrap();
        let remote_sync = documents::validate_sync_documents(remote_raw, rev).unwrap();
        let upload = build_keep_local_upload(&local_sync, &remote_sync, &mac.id).unwrap();
        let docs = &upload.documents().documents;
        assert!(docs.iter().any(|d| d.kind == DocumentKind::Preferences
            && d.id == "defaultMode"
            && d.value == json!("formal")));
        assert!(docs
            .iter()
            .any(|d| d.kind == DocumentKind::DeviceProfile && d.id == mac.id));
        assert!(docs
            .iter()
            .any(|d| d.kind == DocumentKind::DeviceProfile && d.id == win.id));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::History));
    }
}
