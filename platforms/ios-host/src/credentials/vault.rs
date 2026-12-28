//! Coherent snapshot cache, serialized Keychain writer, error-recovery reload,
//! shared Marketplace account authority, and lossless v1/v2 legacy migration.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use openless_core::credentials::{CredentialKey, CredentialNamespace};
use openless_core::errors::{BackendError, BackendErrorCode};
use zeroize::Zeroizing;

use super::document::VaultDocument;
use super::storage::VaultStorage;

#[derive(Default)]
pub(super) struct LegacySources {
    pub(super) primary_fallbacks: Vec<Arc<dyn VaultStorage>>,
    pub(super) shared_fallback: Option<Arc<dyn VaultStorage>>,
}

struct WriteState {
    shared_authoritative: bool,
    primary_has_legacy_marketplace: bool,
    pending_primary_promotion: bool,
    pending_shared_promotion: bool,
}

pub(super) struct VaultInner {
    storage: Arc<dyn VaultStorage>,
    shared_account: Option<Arc<dyn VaultStorage>>,
    legacy: LegacySources,
    snapshot: RwLock<Arc<VaultDocument>>,
    dirty: AtomicBool,
    write_state: Mutex<WriteState>,
}

impl VaultInner {
    pub(super) fn open(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
        legacy: LegacySources,
    ) -> Result<Self, BackendError> {
        let (document, write_state) =
            Self::load_and_migrate(storage.as_ref(), shared_account.as_deref(), &legacy)?;
        Ok(Self {
            storage,
            shared_account,
            legacy,
            snapshot: RwLock::new(Arc::new(document)),
            dirty: AtomicBool::new(false),
            write_state: Mutex::new(write_state),
        })
    }

    fn load_and_migrate(
        storage: &dyn VaultStorage,
        shared_account: Option<&dyn VaultStorage>,
        legacy: &LegacySources,
    ) -> Result<(VaultDocument, WriteState), BackendError> {
        let primary_raw = storage.load()?.map(Zeroizing::new);
        let shared_raw = match shared_account {
            Some(shared) => shared.load()?.map(Zeroizing::new),
            None => None,
        };

        let shared_entries = match shared_raw {
            Some(bytes) => Some(VaultDocument::parse_shared_marketplace_bytes(&bytes)?),
            None => None,
        };

        let mut primary_has_legacy_marketplace = false;
        let mut pending_primary_promotion = false;
        let mut pending_shared_promotion = false;
        let mut shared_authoritative = shared_entries.is_some();
        let primary_was_present = primary_raw.is_some();
        let mut already_migrated = false;

        let mut document = match primary_raw {
            Some(bytes) => {
                let mut doc = VaultDocument::from_primary_bytes(&bytes)?;
                primary_has_legacy_marketplace = doc.has_marketplace_entries();
                already_migrated = doc.legacy_migrated;

                // Earlier v2 builds had no `legacy_migrated` marker and skipped v1/developer items.
                // Probe legacy sources once without failing a healthy background boot if a legacy
                // WhenUnlocked item is temporarily locked.
                if !doc.legacy_migrated && !legacy.primary_fallbacks.is_empty() {
                    let adopt_default_asr = !doc.has_non_builtin_asr_channels();
                    let mut all_probed = true;
                    let mut imported_any = false;
                    for candidate in &legacy.primary_fallbacks {
                        match candidate.load() {
                            Ok(Some(raw)) => {
                                let raw = Zeroizing::new(raw);
                                match VaultDocument::from_primary_bytes(&raw) {
                                    Ok(legacy_doc) => {
                                        if doc.merge_legacy(legacy_doc, adopt_default_asr) {
                                            imported_any = true;
                                        }
                                    }
                                    Err(err) => {
                                        all_probed = false;
                                        log::warn!(
                                            "[CoreHost] skipped unreadable legacy vault during v2 merge ({:?})",
                                            err.code
                                        );
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(err) if err.code == BackendErrorCode::VaultLocked => {
                                // Defer legacy rescue until the device is unlocked so background
                                // startup with a valid v2 vault is never blocked or broken.
                                all_probed = false;
                                log::warn!(
                                    "[CoreHost] legacy vault locked during v2 startup; will retry after unlock"
                                );
                            }
                            Err(err) => {
                                all_probed = false;
                                log::warn!(
                                    "[CoreHost] legacy vault probe failed ({:?}); will retry later",
                                    err.code
                                );
                            }
                        }
                    }
                    if all_probed {
                        doc.legacy_migrated = true;
                        if imported_any {
                            pending_primary_promotion = true;
                        }
                    }
                }
                doc
            }
            None => {
                // Primary v2 vault does not exist yet. Probe legacy v2/developer and v1 vaults.
                // Fail closed on ANY error so a locked or unreadable legacy vault is NEVER
                // shadowed by an empty freshly-created v2 vault.
                let mut merged: Option<VaultDocument> = None;
                for candidate in &legacy.primary_fallbacks {
                    if let Some(raw) = candidate.load()? {
                        let raw = Zeroizing::new(raw);
                        let legacy_doc = VaultDocument::from_primary_bytes(&raw)?;
                        match &mut merged {
                            Some(base) => {
                                let adopt_default_asr = !base.has_non_builtin_asr_channels();
                                base.merge_legacy(legacy_doc, adopt_default_asr);
                            }
                            None => merged = Some(legacy_doc),
                        }
                    }
                }
                match merged {
                    Some(mut doc) => {
                        doc.legacy_migrated = true;
                        pending_primary_promotion = true;
                        doc
                    }
                    None => VaultDocument::empty_migrated(),
                }
            }
        };

        // Resolve Marketplace entries with single-authority precedence:
        // 1. account.v2 (`shared_account`) if present (even if empty `[]` after sign-out).
        // 2. account.v1 (`legacy.shared_fallback`) if present (only when not yet migrated).
        // 3. Marketplace entries found inside primary/legacy vault documents.
        if let Some(entries) = shared_entries {
            document.replace_marketplace_entries(entries);
        } else if !already_migrated {
            if let Some(legacy_shared) = &legacy.shared_fallback {
                match legacy_shared.load() {
                    Ok(Some(raw)) => {
                        let raw = Zeroizing::new(raw);
                        let entries = VaultDocument::parse_shared_marketplace_bytes(&raw)?;
                        document.replace_marketplace_entries(entries);
                        pending_shared_promotion = shared_account.is_some();
                    }
                    Ok(None) => {
                        if shared_account.is_some() && document.has_marketplace_entries() {
                            pending_shared_promotion = true;
                        }
                    }
                    Err(err) if !primary_was_present => {
                        // Fresh v2 upgrade with locked/unreadable account.v1: fail closed so we
                        // never lose the user's Marketplace token on upgrade.
                        return Err(err);
                    }
                    Err(err) => {
                        // Healthy v2 primary loaded while legacy account.v1 is locked: defer
                        // migration until the device is unlocked instead of breaking background
                        // startup.
                        document.legacy_migrated = false;
                        log::warn!(
                            "[CoreHost] legacy shared account probe deferred ({:?})",
                            err.code
                        );
                    }
                }
            } else if shared_account.is_some() && document.has_marketplace_entries() {
                pending_shared_promotion = true;
            }
        } else if shared_account.is_some() && document.has_marketplace_entries() {
            pending_shared_promotion = true;
        }

        // Best-effort promotion of migrated legacy items into v2 so they immediately inherit
        // `AfterFirstUnlockThisDeviceOnly`. Legacy items are never deleted; failure here
        // leaves pending flags set so the next mutation completes promotion cleanly.
        if pending_shared_promotion {
            if let Some(shared) = shared_account {
                let entries = document.marketplace_entries();
                if let Ok(encoded) = encode_marketplace(&entries) {
                    if shared.save(&encoded).is_ok() {
                        shared_authoritative = true;
                        pending_shared_promotion = false;
                    }
                }
            }
        }
        if pending_primary_promotion {
            let to_store = if shared_account.is_some() && shared_authoritative {
                document.without_marketplace_entries()
            } else {
                document.clone()
            };
            if let Ok(encoded) = encode_vault(&to_store) {
                if storage.save(&encoded).is_ok() {
                    pending_primary_promotion = false;
                    if shared_account.is_some() && shared_authoritative {
                        primary_has_legacy_marketplace = false;
                    }
                }
            }
        }

        Ok((
            document,
            WriteState {
                shared_authoritative,
                primary_has_legacy_marketplace,
                pending_primary_promotion,
                pending_shared_promotion,
            },
        ))
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    pub(super) fn clean_snapshot(&self) -> Option<Arc<VaultDocument>> {
        let snapshot = self.snapshot.read().unwrap_or_else(|e| e.into_inner());
        (!self.is_dirty()).then(|| Arc::clone(&snapshot))
    }

    pub(super) fn storage(&self) -> &Arc<dyn VaultStorage> {
        &self.storage
    }

    fn reload_locked(&self, state: &mut WriteState) -> Result<Arc<VaultDocument>, BackendError> {
        let (doc, next_state) = Self::load_and_migrate(
            self.storage.as_ref(),
            self.shared_account.as_deref(),
            &self.legacy,
        )?;
        let published = Arc::new(doc);
        *self.snapshot.write().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&published);
        *state = next_state;
        self.dirty.store(false, Ordering::Release);
        Ok(published)
    }

    /// Reads the published snapshot immediately when clean, or reloads from
    /// Keychain when dirty (failing closed if Keychain is unavailable).
    pub(super) fn read_document_checked<T>(
        &self,
        f: impl FnOnce(&VaultDocument) -> T,
    ) -> Result<T, BackendError> {
        if !self.is_dirty() {
            let snap = Arc::clone(&self.snapshot.read().unwrap_or_else(|e| e.into_inner()));
            return Ok(f(&snap));
        }
        let mut state = self.write_state.lock().unwrap_or_else(|e| e.into_inner());
        let snap = if self.is_dirty() {
            self.reload_locked(&mut state)?
        } else {
            Arc::clone(&self.snapshot.read().unwrap_or_else(|e| e.into_inner()))
        };
        Ok(f(&snap))
    }

    /// UI projections never do Keychain I/O. Only use for public metadata.
    pub(super) fn project<T>(&self, f: impl FnOnce(&VaultDocument) -> T) -> T {
        let snapshot = Arc::clone(&self.snapshot.read().unwrap_or_else(|e| e.into_inner()));
        f(&snapshot)
    }

    /// Serialized read-modify-write that never holds the reader snapshot lock
    /// across Keychain I/O and never overwrites native storage from stale state.
    pub(super) fn update<T>(
        &self,
        f: impl FnOnce(&mut VaultDocument) -> Result<(T, bool), BackendError>,
    ) -> Result<(T, bool), BackendError> {
        let mut state = self.write_state.lock().unwrap_or_else(|e| e.into_inner());
        let current = if self.is_dirty() {
            self.reload_locked(&mut state)?
        } else {
            Arc::clone(&self.snapshot.read().unwrap_or_else(|e| e.into_inner()))
        };

        let mut draft = (*current).clone();
        let (output, changed) = f(&mut draft)?;
        if !changed && !state.pending_primary_promotion && !state.pending_shared_promotion {
            return Ok((output, false));
        }

        let prev_marketplace = current.marketplace_entries();
        let next_marketplace = draft.marketplace_entries();
        let marketplace_changed = prev_marketplace != next_marketplace;
        let primary_changed =
            changed && (!marketplace_changed || primary_differs(&current, &draft));

        if let Some(shared) = &self.shared_account {
            let need_shared_before_primary =
                !state.shared_authoritative && !next_marketplace.is_empty() && primary_changed;
            let write_shared =
                marketplace_changed || state.pending_shared_promotion || need_shared_before_primary;
            let scrub_primary_marketplace =
                marketplace_changed && state.primary_has_legacy_marketplace;
            let write_primary =
                primary_changed || state.pending_primary_promotion || scrub_primary_marketplace;

            let mut shared_written = false;
            if write_shared {
                let encoded = encode_marketplace(&next_marketplace)?;
                if let Err(err) = shared.save(&encoded) {
                    if err.code == BackendErrorCode::OutcomeUnknown {
                        self.dirty.store(true, Ordering::Release);
                    }
                    return Err(err);
                }
                state.shared_authoritative = true;
                state.pending_shared_promotion = false;
                shared_written = true;
            }

            if write_primary {
                let primary_payload = if state.shared_authoritative {
                    draft.without_marketplace_entries()
                } else {
                    draft.clone()
                };
                let serialized = encode_vault(&primary_payload)?;
                if let Err(err) = self.storage.save(&serialized) {
                    if !primary_changed && !state.pending_primary_promotion && shared_written {
                        // Authoritative Marketplace change already committed to `shared_account`;
                        // keep `primary_has_legacy_marketplace = true` so the next primary write
                        // scrubs the dormant legacy copy cleanly.
                        log::warn!(
                            "[CoreHost] deferred legacy marketplace scrub in primary vault ({:?})",
                            err.code
                        );
                    } else {
                        if shared_written || err.code == BackendErrorCode::OutcomeUnknown {
                            self.dirty.store(true, Ordering::Release);
                        }
                        return Err(err);
                    }
                } else {
                    state.pending_primary_promotion = false;
                    if state.shared_authoritative {
                        state.primary_has_legacy_marketplace = false;
                    }
                }
            }
        } else {
            let serialized = encode_vault(&draft)?;
            if let Err(err) = self.storage.save(&serialized) {
                if err.code == BackendErrorCode::OutcomeUnknown {
                    self.dirty.store(true, Ordering::Release);
                }
                return Err(err);
            }
            state.pending_primary_promotion = false;
        }

        *self.snapshot.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(draft);
        Ok((output, changed))
    }
}

fn encode_marketplace(
    entries: &[(CredentialKey, String)],
) -> Result<Zeroizing<Vec<u8>>, BackendError> {
    encode_document(entries, "failed to encode shared account credentials")
}

fn encode_document(
    data: &(impl serde::Serialize + ?Sized),
    message: &str,
) -> Result<Zeroizing<Vec<u8>>, BackendError> {
    serde_json::to_vec(data)
        .map(Zeroizing::new)
        .ok()
        .filter(|v| v.len() <= super::document::MAX_VAULT_PAYLOAD_BYTES)
        .ok_or_else(|| BackendError::new(BackendErrorCode::Persistence, message))
}

fn encode_vault(doc: &VaultDocument) -> Result<Zeroizing<Vec<u8>>, BackendError> {
    encode_document(doc, "failed to encode credential vault")
}

fn primary_differs(before: &VaultDocument, after: &VaultDocument) -> bool {
    use openless_core::credentials::{ChannelKind, ProviderSlot};

    if before.legacy_migrated != after.legacy_migrated
        || before.extra != after.extra
        || before.omni_channels != after.omni_channels
        || before.metadata.extra != after.metadata.extra
        || before.metadata.revision() != after.metadata.revision()
        || before.metadata.inner().raw_channels(ChannelKind::Asr)
            != after.metadata.inner().raw_channels(ChannelKind::Asr)
        || before.metadata.inner().raw_channels(ChannelKind::Llm)
            != after.metadata.inner().raw_channels(ChannelKind::Llm)
        || before.metadata.inner().active_provider(ProviderSlot::Asr)
            != after.metadata.inner().active_provider(ProviderSlot::Asr)
        || before.metadata.inner().active_provider(ProviderSlot::Llm)
            != after.metadata.inner().active_provider(ProviderSlot::Llm)
        || before.metadata.inner().active_provider(ProviderSlot::Omni)
            != after.metadata.inner().active_provider(ProviderSlot::Omni)
    {
        return true;
    }
    let before_non_market: Vec<&(CredentialKey, String)> = before
        .values
        .iter()
        .filter(|(k, _)| k.namespace != CredentialNamespace::Marketplace)
        .collect();
    let after_non_market: Vec<&(CredentialKey, String)> = after
        .values
        .iter()
        .filter(|(k, _)| k.namespace != CredentialNamespace::Marketplace)
        .collect();
    before_non_market != after_non_market
}
