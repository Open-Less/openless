//! Ports implemented by the host composition root. No SQL or HTTP types cross this boundary.
use crate::{LocalRecord, Result, SyncScope, Versions};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, future::Future};

pub type Scopes = BTreeSet<SyncScope>;
pub enum Read {
    Found { bytes: Vec<u8>, tag: String },
    Unchanged,
    Missing,
}

/// A single vault collection. All validators are exact, quoted strong ETags.
/// Map HTTP 412 to Fault::Precondition. Never retry a write without its condition.
pub trait Directory: Send + Sync {
    fn mkcol(&self) -> impl Future<Output = Result<()>> + Send;
    fn propfind_depth0(&self) -> impl Future<Output = Result<()>> + Send;
    fn get(&self, path: &str, tag: Option<&str>) -> impl Future<Output = Result<Read>> + Send;
    fn put_create_only(
        &self,
        path: &str,
        bytes: &[u8],
    ) -> impl Future<Output = Result<String>> + Send;
    fn put_if_match(
        &self,
        path: &str,
        tag: &str,
        bytes: &[u8],
    ) -> impl Future<Output = Result<String>> + Send;
    fn delete_if_match(&self, path: &str, tag: &str) -> impl Future<Output = Result<()>> + Send;
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Anchor {
    pub tag: String,
    pub head: Vec<u8>,
    pub grants: Vec<u8>,
    /// Only these scopes have a complete baseline at this tip.
    pub scopes: Scopes,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Intent {
    pub expected: Option<String>,
    pub head: Vec<u8>,
    pub grants: Vec<u8>,
    pub files: crate::protocol::Files,
    /// Immutable paths confirmed by successful create or byte-for-byte comparison.
    #[serde(default)]
    pub uploaded: BTreeSet<String>,
    pub cut: u64,
    pub control: bool,
    pub scopes: Scopes,
    /// Recovery publishes the new device grant before its first materialization.
    pub recovery: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pull,
    Published,
    LostRace,
}

/// One writer per (vault, device). Return Busy on a failed CAS. Keep protected rows, staged
/// plaintext, outbox, and frozen values local. Never log them or persist credentials in clear.
///
/// Every edit atomically updates working + a strictly increasing outbox sequence. Keep base
/// distinct from explicit deletion. Block ordinary edits of unresolved candidate sets.
/// Generation advances on every committed local mutation, including resolution and acceptance.
/// A fresh begin must discard abandoned staging. Never hold a DB transaction across an await.
pub trait LocalLedger {
    /// Atomically initialize an empty binding or require an exact match.
    fn bind(&mut self, vault: &str, device: &str) -> Result<()>;
    fn anchor(&self) -> Result<Option<Anchor>>;
    fn generation(&self) -> Result<u64>;
    /// Greatest pending sequence in selected scopes, or zero if clean.
    fn outbox_cut(&self, scopes: &Scopes) -> Result<u64>;
    /// Visit unique keys in stable order. For checkpoint include clean records and deletions too.
    fn scan(
        &self,
        scopes: &Scopes,
        checkpoint: bool,
        emit: &mut dyn FnMut(LocalRecord) -> Result<()>,
    ) -> Result<()>;
    /// CAS generation + anchor and require no pending intent. Atomically freeze ciphertext
    /// and the corresponding working values through cut in the selected scopes.
    /// Recovery requires no local anchor, expected is the remote parent tag and cut is zero.
    fn save_intent(&mut self, generation: u64, intent: &Intent) -> Result<()>;
    fn load_intent(&self) -> Result<Option<Intent>>;
    /// Atomically add a path to the matching intent's uploaded set after checking generation,
    /// head bytes and file membership. Progress never changes generation or refreezes rows.
    /// Older hosts without progress storage safely reverify immutable files on restart.
    fn record_upload(&mut self, _generation: u64, _head: &[u8], _path: &str) -> Result<()> {
        Ok(())
    }
    /// Only after proof of non-publication. Discard the journal and frozen copies only.
    /// Working rows, base, anchor and outbox must remain unchanged. Ordinary sync
    /// clears the intent inside commit_staged_pull, never in a separate transaction.
    fn clear_intent(&mut self, generation: u64) -> Result<()>;
    fn begin_pull_stage(&mut self, generation: u64) -> Result<()>;
    /// Upsert by (scope, id) into temporary storage. Later blocks supersede earlier ones.
    fn stage_block_records(&mut self, records: &[LocalRecord]) -> Result<()>;
    /// CAS generation. For Published advance frozen base first, remove ONLY selected seq<=cut.
    /// Merge staged records via merge_versions, replace base, requeue divergent working values.
    /// Absence never deletes. Atomically install anchor and clear stage and any settled intent.
    fn commit_staged_pull(
        &mut self,
        generation: u64,
        anchor: &Anchor,
        outcome: Outcome,
    ) -> Result<()>;
    fn conflicts(&self, scopes: &Scopes) -> Result<Vec<LocalRecord>>;
    /// CAS the entire reviewed set, enqueue exactly one chosen candidate in the same transaction.
    fn resolve(
        &mut self,
        scope: SyncScope,
        id: &str,
        reviewed: &Versions,
        choice: Option<String>,
    ) -> Result<()>;
}
