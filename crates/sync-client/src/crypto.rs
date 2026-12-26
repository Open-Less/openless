//! Document-aware checkpoint and delta assembly. Key operations live in the protocol crate.
use std::sync::Arc;

pub use openless_sync_protocol::crypto::{
    derive_key, open_local, seal_local, DerivedKey, EncryptContext, NormalizedPassword,
    MAX_LOCAL_PLAINTEXT_BYTES,
};
use openless_sync_protocol::crypto::{open, seal};

use crate::{delta, types::*, Error, Result};

#[derive(Clone, Debug)]
pub struct SnapshotChain {
    tip: Arc<SnapshotUpload>,
    parents: Vec<Arc<SnapshotUpload>>,
}

impl SnapshotChain {
    pub fn new(tip: SnapshotUpload) -> Self {
        Self {
            tip: Arc::new(tip),
            parents: vec![],
        }
    }

    pub fn tip(&self) -> &SnapshotUpload {
        &self.tip
    }

    pub fn into_tip(self) -> SnapshotUpload {
        Arc::unwrap_or_clone(self.tip)
    }

    fn oldest(&self) -> &SnapshotUpload {
        self.parents.last().unwrap_or(&self.tip)
    }

    pub(crate) fn next_parent(&self) -> Option<Revision> {
        let row = self.oldest();
        row.parent_sha256.as_ref().map(|_| row.base_revision)
    }

    pub(crate) fn add_parent(&mut self, parent: SnapshotUpload) -> Result<()> {
        let child = self.oldest();
        parent.validate()?;
        if self.parents.len() + 1 >= CHECKPOINT_INTERVAL as usize
            || child.base_revision != parent.revision
            || child.parent_sha256.as_ref() != Some(&parent.ciphertext_sha256)
            || child.owner_github_id != parent.owner_github_id
            || child.vault_id != parent.vault_id
            || child.key_id != parent.key_id
            || child.kdf != parent.kdf
            || std::iter::once(&self.tip)
                .chain(&self.parents)
                .any(|s| s.operation_id == parent.operation_id || s.nonce == parent.nonce)
        {
            return Err(Error::ContextMismatch);
        }
        self.parents.push(Arc::new(parent));
        Ok(())
    }

    pub fn decrypt(
        &self,
        metadata: &VaultMetadata,
        owner: &GithubId,
        key: &DerivedKey,
    ) -> Result<DocumentSet> {
        self.tip.validate_against_metadata(metadata, owner)?;
        if self.next_parent().is_some() {
            return Err(Error::ContextMismatch);
        }
        let mut snapshots = self.parents.iter().rev().chain(std::iter::once(&self.tip));
        let checkpoint = snapshots.next().ok_or(Error::ContextMismatch)?;
        let mut documents = DocumentSet::from_json_bytes(&open(checkpoint, owner, key)?)?;
        for snapshot in snapshots {
            documents = delta::apply(documents, &open(snapshot, owner, key)?)?;
        }
        Ok(documents)
    }

    pub fn unlock(
        &self,
        metadata: &VaultMetadata,
        owner: &GithubId,
        password: SecretInput,
    ) -> Result<(DerivedKey, DocumentSet)> {
        self.tip.validate_against_metadata(metadata, owner)?;
        let password = NormalizedPassword::new(password)?;
        let key = derive_key(&password, &self.tip.kdf)?;
        let documents = self.decrypt(metadata, owner, &key)?;
        Ok((key, documents))
    }
}

pub fn encrypt_snapshot(
    documents: &DocumentSet,
    context: &EncryptContext,
    key: &DerivedKey,
) -> Result<SnapshotUpload> {
    seal(&documents.to_secret_json()?, context, key, None)
}

pub fn encrypt_update(
    parent: &DocumentSet,
    previous: &SnapshotUpload,
    documents: &DocumentSet,
    context: &EncryptContext,
    key: &DerivedKey,
) -> Result<SnapshotUpload> {
    if previous.revision != context.base_revision
        || previous.owner_github_id != context.owner_github_id
        || previous.vault_id != context.vault_id
        || previous.key_id != context.key_id
        || previous.kdf != context.kdf
        || context.kind != UploadKind::Snapshot
    {
        return Err(Error::ContextMismatch);
    }
    let full = documents.to_secret_json()?;
    let next = context.base_revision.checked_next()?.get();
    if !next.is_multiple_of(CHECKPOINT_INTERVAL) && full.len() + 4 > PAD_BLOCK_BYTES {
        match delta::encode(parent, documents) {
            Ok(patch)
                if (patch.len() + 4).div_ceil(PAD_BLOCK_BYTES)
                    < (full.len() + 4).div_ceil(PAD_BLOCK_BYTES) =>
            {
                return seal(
                    &patch,
                    context,
                    key,
                    Some(previous.ciphertext_sha256.clone()),
                );
            }
            Err(Error::PayloadTooLarge) | Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    seal(&full, context, key, None)
}

#[cfg(test)]
mod tests;
