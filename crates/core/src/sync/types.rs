pub use openless_sync_client::{Scopes, SyncScope, Versions};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMode {
    #[default]
    Disabled,
    OfficialWebDav,
    CustomWebDav,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncState {
    #[default]
    Unconfigured,
    Locked,
    Ready,
    Syncing,
    Conflict,
    NeedsRecovery,
    Revoked,
    Error,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeState {
    #[default]
    Unchecked,
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub mode: SyncMode,
    pub state: SyncState,
    pub vault_address: Option<String>,
    pub vault_fingerprint: Option<String>,
    pub remote_pin: Option<String>,
    pub device_id: Option<String>,
    pub scopes: Scopes,
    pub pending_changes: usize,
    pub conflict_count: usize,
    pub last_synced_at: Option<i64>,
    pub probe: ProbeState,
    pub error_code: Option<String>,
    pub warning_code: Option<String>,
    pub passphrase_required: bool,
}
impl Default for SyncStatus {
    fn default() -> Self {
        Self {
            mode: SyncMode::Disabled,
            state: SyncState::Unconfigured,
            vault_address: None,
            vault_fingerprint: None,
            remote_pin: None,
            device_id: None,
            scopes: [SyncScope::Core].into(),
            pending_changes: 0,
            conflict_count: 0,
            last_synced_at: None,
            probe: ProbeState::Unchecked,
            error_code: None,
            warning_code: None,
            passphrase_required: false,
        }
    }
}

/// Only the response to successful creation may contain the recovery secret.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedVault {
    pub recovery_phrase: String,
    pub status: SyncStatus,
}
impl Drop for CreatedVault {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.recovery_phrase)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub request_json: String,
    pub device_fingerprint: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflict {
    pub conflict_id: String,
    pub scope: SyncScope,
    pub reviewed_versions: Versions,
}
impl SyncStatus {
    pub(super) fn set_idle(&mut self) {
        self.error_code = None;
        self.state = if self.remote_pin.is_none() {
            SyncState::Unconfigured
        } else if self.conflict_count > 0 {
            SyncState::Conflict
        } else {
            SyncState::Ready
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncUiPreferencesSnapshot {
    pub preferences: Option<crate::SyncUiPreferences>,
    pub revision: Option<String>,
}
