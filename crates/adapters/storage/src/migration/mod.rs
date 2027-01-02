mod channels;
mod materials;
mod preferences;
mod project;
mod source;

use super::*;
use MigrationError::{CommitFailed, CredentialStoreLocked, SourceUnreadable, UnsupportedVersion};
use MigrationScope::*;
use chacha20poly1305::KeyInit;
use openless_lifecycle_contract::*;
use openless_values::*;
use serde_json::json;
use std::collections::BTreeMap;

type Import<T> = Result<T, MigrationError>;
#[derive(Default)]
struct Legacy {
    docs: BTreeMap<String, Value>,
    search: Option<openless_assist_contract::SearchSettings>,
    counts: Vec<MigrationCount>,
    malformed_source: bool,
}
impl Legacy {
    fn malformed(&mut self, scope: MigrationScope) {
        self.malformed_source = true;
        self.count(scope, false);
    }

    fn count(&mut self, scope: MigrationScope, imported: bool) {
        if !self.counts.iter().any(|c| c.scope == scope) {
            self.counts.push(MigrationCount {
                scope,
                imported: 0,
                preserved: 0,
            })
        }
        if let Some(row) = self.counts.iter_mut().find(|c| c.scope == scope) {
            if imported {
                row.imported += 1
            } else {
                row.preserved += 1
            }
        }
    }
    fn preferences(&self) -> Value {
        self.docs
            .get("preferences.json")
            .cloned()
            .unwrap_or_default()
    }
}
fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}
fn stable(kind: &str, id: &str) -> u64 {
    if kind == "style"
        && let Some(style) = openless_knowledge_contract::builtin_id(id)
    {
        return style.0;
    }
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("{kind}/{id}"));
    u64::from_be_bytes(hash[..8].try_into().expect("fixed digest length"))
}
fn credential_error(e: CredentialError) -> MigrationError {
    match e {
        CredentialError::Locked | CredentialError::PermissionDenied => CredentialStoreLocked,
        _ => CommitFailed,
    }
}
fn ready(db: &Connection) -> Db<bool> {
    Ok(db.query_row("SELECT ready FROM profile", [], |r| r.get(0))?)
}

impl Storage {
    async fn profile_key(&self, already: bool) -> Import<XChaCha20Poly1305> {
        let key = ItemKey {
            namespace: format!("{}.profile.v1", self.identity),
            account: "replica-key".into(),
        };
        let v = match self.items.read(key.clone()).await {
            Ok(v) => v,
            Err(CredentialError::Missing) if !already => {
                let mut key_bytes = chacha20poly1305::Key::default();
                getrandom::fill(&mut key_bytes).map_err(|_| CommitFailed)?;
                self.items
                    .write(key.clone(), ProtectedValue(key_bytes.to_vec().into()))
                    .await
                    .map_err(credential_error)?;
                self.items.read(key).await.map_err(credential_error)?
            }
            Err(e) => return Err(credential_error(e)),
        };
        XChaCha20Poly1305::new_from_slice(&v.0).map_err(|_| CommitFailed)
    }
}
impl Migration for Storage {
    fn migrate(&self) -> BoxFuture<'_, Import<MigrationReport>> {
        Box::pin(async {
            let _guard = self.migration.lock().await;
            if self.cipher.get().is_some() {
                return Ok(MigrationReport::AlreadyComplete);
            }
            let already = self
                .transaction(TransactionBehavior::Deferred, ready)
                .map_err(|_| CommitFailed)?;
            let cipher = self.profile_key(already).await?;
            let report = if already {
                self.transaction(TransactionBehavior::Immediate, history::backfill_activity)
                    .map_err(|_| CommitFailed)?;
                MigrationReport::AlreadyComplete
            } else {
                let mut src = source::load(&self.legacy)?;
                // Read and validate sources before any irreversible adoption. If interrupted
                // the vault preserves every already-created item and the SQL marker stays unset.
                let cfg = channels::load(self, &mut src).await?;
                // Leave a wholly unreadable upgrade retryable after the user repairs it.
                if src.malformed_source
                    && src.docs.is_empty()
                    && src.search.is_none()
                    && !src.counts.iter().any(|c| c.imported != 0)
                {
                    return Err(SourceUnreadable);
                }
                let wire = if let Some(c) = &cfg {
                    portable::channels(self, c)
                        .await
                        .map_err(credential_error)?
                } else {
                    vec![]
                };
                self.transaction(TransactionBehavior::Immediate, |db| {
                    if ready(db)? {
                        return Ok(MigrationReport::AlreadyComplete);
                    }
                    if let Some(c) = &cfg {
                        portable::save_channels(db, c, &cipher, &wire)?;
                    }
                    project::import(
                        db,
                        &self.legacy,
                        &mut src,
                        cfg,
                        &cipher,
                        self.heic.as_deref(),
                    )?;
                    // Preserve official fields outside the typed port projections. Credentials
                    // never enter this archive. Keep legacy configuration extensions encrypted.
                    for (name, value) in &src.docs {
                        let blob = replica::encrypt(
                            &cipher,
                            name.as_bytes(),
                            &serde_json::to_vec(value)?,
                        )?;
                        db.execute("INSERT INTO extension VALUES(?,?)", params![name, blob])?;
                    }
                    db.execute("UPDATE profile SET ready=1", [])?;
                    Ok(if src.counts.is_empty() && src.docs.is_empty() {
                        MigrationReport::NoLegacyData
                    } else {
                        MigrationReport::Completed(src.counts)
                    })
                })
                .map_err(|e| match e {
                    Failure::Invalid => SourceUnreadable,
                    _ => CommitFailed,
                })?
            };
            self.cipher.set(cipher).map_err(|_| CommitFailed)?;
            Ok(report)
        })
    }
}
