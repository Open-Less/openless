#![cfg(test)]
#[cfg(test)]
mod __runtime_seam_test_marker {}

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::future::BoxFuture;
use openless_sync_client::types::*;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use super::{
    local::LocalStorage,
    service::{EncryptedSyncService, SyncServiceConfig, SyncServiceData},
    *,
};
use crate::cloud_sync_e2ee_documents::{
    self as documents, ExportedDocuments, RestoreContext, SyncScope, ValidatedSyncDocuments,
};
use crate::cloud_sync_e2ee_store::gate::{ChangeOrigin, SyncChange};
use crate::credentials::SyncSecretAccount;
use crate::{
    BackendError, CredentialKey, CredentialNamespace, CredentialStore, CredentialsStatus,
    InMemoryCredentialStore, SecretValue, UserPreferences,
};

const PASSWORD: &str = "FixtureOpenLess!2684";
const OWNER: &str = "118526";
const CLIENT: &str = "Ov23liyv3nEucG7oMHNE";

#[derive(Default)]
struct Vault {
    ordinary: InMemoryCredentialStore,
    secrets: Mutex<HashMap<String, SecretValue>>,
    deny: AtomicBool,
    deny_remove: AtomicBool,
    deny_write_sync: AtomicBool,
    deny_custom_read: AtomicBool,
    pause_custom_write: AtomicBool,
    custom_write_arrived: Arc<tokio::sync::Notify>,
    custom_write_release: Arc<tokio::sync::Notify>,
}
impl CredentialStore for Vault {
    fn status(
        &self,
        prefs: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        self.ordinary.status(prefs)
    }
    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        if key.account == crate::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT
            && self.deny_custom_read.load(Ordering::Acquire)
        {
            return Box::pin(async { Err(error("secure_storage_denied")) });
        }
        self.ordinary.read(key)
    }
    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let pause = key.account == crate::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT
            && self.pause_custom_write.swap(false, Ordering::AcqRel);
        let write = self.ordinary.write(key, value);
        let arrived = self.custom_write_arrived.clone();
        let release = self.custom_write_release.clone();
        Box::pin(async move {
            write.await?;
            if pause {
                arrived.notify_one();
                release.notified().await;
            }
            Ok(())
        })
    }
    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        self.ordinary.remove(key)
    }
    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let result = if self.deny.load(Ordering::Acquire) {
            Err(error("secure_storage_denied"))
        } else {
            Ok(self.secrets.lock().unwrap().get(account.as_str()).cloned())
        };
        Box::pin(async move { result })
    }
    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result =
            if self.deny.load(Ordering::Acquire) || self.deny_write_sync.load(Ordering::Acquire) {
                Err(error("secure_storage_denied"))
            } else {
                self.secrets
                    .lock()
                    .unwrap()
                    .insert(account.as_str().into(), value);
                Ok(())
            };
        Box::pin(async move { result })
    }
    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if self.deny_remove.load(Ordering::Acquire) {
            return Box::pin(async { Err(error("secure_storage_denied")) });
        }
        self.secrets.lock().unwrap().remove(account.as_str());
        Box::pin(async { Ok(()) })
    }
}

struct Data {
    identity: Option<SourceDevice>,
    commit_time: Mutex<Option<(Revision, i64)>>,
    documents: Mutex<DocumentSet>,
    baseline: Mutex<Option<ValidatedSyncDocuments>>,
    generation: AtomicU64,
    changes: tokio::sync::watch::Sender<SyncChange>,
    fail_restore: AtomicBool,
    materialized_next_export: AtomicBool,
    capture_gate: Mutex<Option<Arc<crate::cloud_sync_e2ee_store::gate::SyncWriteGate>>>,
    export_attempts: AtomicU64,
    custom_origin: Mutex<Option<String>>,
    baseline_revision: AtomicU64,
    origin_write_failures: Mutex<u64>,
}
impl Data {
    fn new() -> Arc<Self> {
        let set = DocumentSet {
            schema_version: 1,
            exported_at: "2026-09-25T12:00:00Z".into(),
            source_device: SourceDevice {
                id: "11111111-1111-4111-8111-111111111111".into(),
                os: "macos".into(),
                arch: "aarch64".into(),
                app_version: "2.0.0-Beta.3".into(),
            },
            documents: vec![
                LogicalDocument {
                    id: "futureLayout".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("private-fixture-history"),
                },
                LogicalDocument {
                    id: "llm:fixture-channel".into(),
                    kind: DocumentKind::Channels,
                    schema_version: 1,
                    value: json!({"id":"fixture-channel","namespace":"llm","providerType":"openai","name":"Fixture","enabled":true,"order":0,"active":true}),
                },
                LogicalDocument {
                    id: "llm:fixture-channel".into(),
                    kind: DocumentKind::ProviderCredentials,
                    schema_version: 1,
                    value: json!({"channelId":"fixture-channel","namespace":"llm","accounts":{"ark.api_key":"sk-private-fixture-key"}}),
                },
            ],
            tombstones: vec![],
        };
        documents::validate_sync_documents(set.clone(), Revision::new(0)).unwrap();
        let (changes, _) = tokio::sync::watch::channel(SyncChange {
            generation: Revision::new(1),
            origin: ChangeOrigin::User,
        });
        Arc::new(Self {
            identity: None,
            commit_time: Mutex::new(None),
            documents: Mutex::new(set),
            baseline: Mutex::new(None),
            generation: AtomicU64::new(1),
            changes,
            fail_restore: AtomicBool::new(false),
            materialized_next_export: AtomicBool::new(false),
            capture_gate: Mutex::new(None),
            export_attempts: AtomicU64::new(0),
            custom_origin: Mutex::new(None),
            baseline_revision: AtomicU64::new(0),
            origin_write_failures: Mutex::new(0),
        })
    }

    fn set_custom_server_origin(&self, origin: Option<String>) {
        *self.custom_origin.lock().unwrap() = origin;
    }
    fn edit(&self, text: &str) {
        self.documents
            .lock()
            .unwrap()
            .documents
            .iter_mut()
            .find(|d| d.id == "futureLayout")
            .unwrap()
            .value = json!(text);
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.changes.send_replace(SyncChange {
            generation: Revision::new(generation),
            origin: ChangeOrigin::User,
        });
    }
}
impl SyncServiceData for Data {
    fn user_commit_ms(&self, generation: Revision) -> Option<i64> {
        self.commit_time
            .lock()
            .unwrap()
            .filter(|(observed, _)| *observed == generation)
            .map(|(_, time)| time)
    }

    fn export(&self, _scope: SyncScope) -> BoxFuture<'_, SyncResult<ExportedDocuments>> {
        Box::pin(async move {
            self.export_attempts.fetch_add(1, Ordering::AcqRel);
            if let Some(gate) = self.capture_gate.lock().unwrap().as_ref() {
                gate.coherent_generation().map_err(document_error)?;
            }
            let mut set = self.documents.lock().unwrap().clone();
            if let Some(device) = self.identity.as_ref() { set.source_device = device.clone(); }
            let baseline = self.baseline.lock().unwrap();
            let documents = match baseline.as_ref() {
                Some(base) => {
                    documents::record_missing_tombstones(set, base, "2026-09-25T12:01:00Z")
                }
                None => documents::validate_sync_documents(set, Revision::new(0)),
            }
            .map_err(document_error)?;
            Ok(ExportedDocuments {
                generation: Revision::new(self.generation.load(Ordering::Acquire)),
                documents,
                materialized_preferences: self.materialized_next_export.swap(false, Ordering::AcqRel),
            })
        })
    }
    fn restore(
        &self,
        desired: ValidatedSyncDocuments,
        context: RestoreContext,
    ) -> BoxFuture<'_, SyncResult<ExportedDocuments>> {
        Box::pin(async move {
            if self.fail_restore.load(Ordering::Acquire) {
                return Err(error("recovery_required"));
            }
            if self.generation.load(Ordering::Acquire) != context.local_generation.get() {
                return Err(error("stale_preview"));
            }
            *self.documents.lock().unwrap() = desired.documents().clone();
            let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.changes.send_replace(SyncChange {
                generation: Revision::new(generation),
                origin: ChangeOrigin::Restore,
            });
            Ok(ExportedDocuments {
                generation: Revision::new(generation),
                documents: desired,
                materialized_preferences: false,
            })
        })
    }
    fn recover(&self) -> BoxFuture<'_, SyncResult<()>> {
        Box::pin(async move {
            if self.fail_restore.load(Ordering::Acquire) {
                Err(error("recovery_required"))
            } else {
                Ok(())
            }
        })
    }
    fn baseline(
        &self,
        _scope: SyncScope,
        set: DocumentSet,
        revision: Revision,
    ) -> BoxFuture<'_, SyncResult<()>> {
        Box::pin(async move {
            self.baseline_revision
                .store(revision.get(), Ordering::Release);
            *self.baseline.lock().unwrap() =
                Some(documents::validate_sync_documents(set, revision).map_err(document_error)?);
            Ok(())
        })
    }
    fn generation(&self) -> SyncResult<Revision> {
        Ok(Revision::new(self.generation.load(Ordering::Acquire)))
    }
    fn device(&self) -> SourceDevice {
        self.identity.clone().unwrap_or_else(|| self.documents.lock().unwrap().source_device.clone())
    }
    fn custom_server_origin(&self) -> Option<String> {
        self.custom_origin.lock().unwrap().clone()
    }
    fn set_custom_server_origin(&self, origin: Option<String>) -> SyncResult<()> {
        let mut failures = self.origin_write_failures.lock().unwrap();
        if *failures > 0 {
            *failures -= 1;
            return Err(error("local_storage_unavailable"));
        }
        drop(failures);
        Data::set_custom_server_origin(self, origin);
        Ok(())
    }
    fn changes(&self) -> tokio::sync::watch::Receiver<SyncChange> {
        self.changes.subscribe()
    }
}

#[derive(Default)]
struct Remote {
    token_mode: bool,
    snapshot: Option<Value>,
    revision: u64,
    receipt: Option<Value>,
    drop_response: bool,
    drop_upload_without_commit: bool,
    puts: Vec<Vec<u8>>,
    put_attempts: usize,
    snapshot_reads: usize,
    deletes: usize,
    requests: usize,
    owner: String,
    delay_upload: bool,
    reject_upload: bool,
    hide_receipts: bool,
    drop_metadata_response: bool,
    delay_metadata: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    github_auth_requests: usize,
    token_auth_requests: usize,
}
struct Server {
    origin: String,
    state: Arc<Mutex<Remote>>,
    upload_arrived: Arc<tokio::sync::Notify>,
    allow_upload: Arc<tokio::sync::Notify>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Server {
    async fn token() -> Self {
        let server = Self::start().await;
        server.state.lock().unwrap().token_mode = true;
        server
    }
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(Remote {
            owner: OWNER.into(),
            ..Remote::default()
        }));
        let shared = state.clone();
        let upload_arrived = Arc::new(tokio::sync::Notify::new());
        let allow_upload = Arc::new(tokio::sync::Notify::new());
        let arrived = upload_arrived.clone();
        let allow = allow_upload.clone();
        let task = tokio::spawn(async move {
            'connections: loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0_u8; 8192];
                let header_end = loop {
                    let size = match socket.read(&mut buffer).await {
                        Ok(0) if bytes.is_empty() => continue 'connections,
                        Err(e)
                            if bytes.is_empty()
                                && e.kind() == std::io::ErrorKind::ConnectionReset =>
                        {
                            continue 'connections;
                        }
                        Ok(0) => panic!("incomplete sync fixture request"),
                        result => result.unwrap(),
                    };
                    bytes.extend_from_slice(&buffer[..size]);
                    if let Some(offset) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break offset + 4;
                    }
                };
                let head = String::from_utf8(bytes[..header_end].to_vec()).unwrap();
                let mut first = head.lines().next().unwrap().split_whitespace();
                let method = first.next().unwrap();
                let path = first.next().unwrap();
                // Cloud runners discover listening ports before the test client connects.
                // A probe must never consume a one-shot failure or increment a V2 counter.
                if method == "HEAD" && path == "/" {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }
                let headers: HashMap<_, _> = head
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
                    .collect();
                let length: usize = headers
                    .get("content-length")
                    .map_or(0, |v| v.parse().unwrap());
                while bytes.len() < header_end + length {
                    let size = socket.read(&mut buffer).await.unwrap();
                    assert!(size > 0);
                    bytes.extend_from_slice(&buffer[..size]);
                }
                let body = &bytes[header_end..header_end + length];
                if method == "DELETE" && path == "/v2/auth/session" {
                    socket.write_all(b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                    continue;
                }
                let drop_metadata = method == "GET"
                    && path == "/v2/me/vault"
                    && std::mem::take(&mut shared.lock().unwrap().drop_metadata_response);
                if drop_metadata {
                    shared.lock().unwrap().requests += 1;
                    continue;
                }
                if method == "GET" && path == "/v2/me/vault" {
                    let delay = shared.lock().unwrap().delay_metadata.take();
                    if let Some((arrived, allow)) = delay {
                        arrived.notify_one();
                        allow.notified().await;
                    }
                }
                let hidden_receipt =
                    path.starts_with("/v2/me/operations/") && shared.lock().unwrap().hide_receipts;
                if hidden_receipt {
                    let body = serde_json::to_vec(&json!({"error":{"code":"operation_not_found","message":"fixture receipt expired","requestId":"dddddddd-dddd-4ddd-8ddd-dddddddddddd"}})).unwrap();
                    let reply = format!("HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    socket.write_all(reply.as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                    continue;
                }
                let rejected = if method == "PUT" || (method == "DELETE" && path == "/v2/me/vault")
                {
                    let mut state = shared.lock().unwrap();
                    if method == "PUT" {
                        state.put_attempts += 1;
                        if std::mem::take(&mut state.drop_upload_without_commit) {
                            continue;
                        }
                    }
                    (method == "PUT" && std::mem::take(&mut state.reject_upload))
                        || headers.get("if-match")
                            != Some(&format!("\"fixture-{}\"", state.revision))
                } else {
                    false
                };
                if rejected {
                    let body = serde_json::to_vec(&json!({"error":{"code":"revision_conflict","message":"fixture CAS lost","requestId":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","currentRevision":"2"}})).unwrap();
                    let reply = format!("HTTP/1.1 412 Precondition Failed\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    socket.write_all(reply.as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                    continue;
                }
                let delayed = method == "PUT" && shared.lock().unwrap().delay_upload;
                if delayed {
                    arrived.notify_one();
                    allow.notified().await;
                }
                let (status, response, etag, disconnect) = {
                    let mut remote = shared.lock().unwrap();
                    remote.requests += 1;
                    let owner = remote.owner.clone();
                    let mut disconnect = false;
                    let response = match (method, path) {
                        ("GET", "/v2/capabilities") => {
                            let (mode, client) = if remote.token_mode {
                                ("token", "self-hosted")
                            } else {
                                ("github", CLIENT)
                            };
                            json!({"protocolVersion":2,"cryptoProfile":CRYPTO_PROFILE,"authMode":mode,"githubClientId":client,"maxHttpBodyBytes":25165824,"maxCiphertextBytes":16777232,"maxPlaintextJsonBytes":15728640,"idempotencyRetentionSeconds":604800,"maxBackupRetentionDays":30})
                        }
                        ("GET", "/github/user") => {
                            json!({"id":owner.parse::<u64>().unwrap(),"login":"fixture-user"})
                        }
                        ("POST", "/v2/auth/github") => {
                            remote.github_auth_requests += 1;
                            json!({"protocolVersion":2,"accessToken":"a".repeat(43),"tokenType":"Bearer","expiresIn":900,"account":{"githubId":owner,"login":"fixture-user"}})
                        }
                        ("POST", "/v2/auth/token") => {
                            remote.token_auth_requests += 1;
                            json!({"protocolVersion":2,"accessToken":"b".repeat(43),"tokenType":"Bearer","expiresIn":900,"account":{"githubId":owner,"login":"fixture-token-user"}})
                        }
                        ("GET", "/v2/me/vault") => match &remote.snapshot {
                            None if remote.deletes > 0 => {
                                let receipt = remote.receipt.as_ref().unwrap();
                                json!({"protocolVersion":2,"state":"deleted","ownerGithubId":owner,"revision":remote.revision.to_string(),"vaultId":receipt["vaultId"],"keyId":null,"updatedAt":receipt["committedAt"],"payloadSchemaVersion":null,"ciphertextBytes":0,"ciphertextSha256":null,"lastOperationId":receipt["operationId"]})
                            }
                            None => {
                                json!({"protocolVersion":2,"state":"empty","ownerGithubId":owner,"revision":"0","vaultId":null,"keyId":null,"updatedAt":null,"payloadSchemaVersion":null,"ciphertextBytes":0,"ciphertextSha256":null,"lastOperationId":null})
                            }
                            Some(s) => {
                                json!({"protocolVersion":2,"state":"active","ownerGithubId":owner,"revision":remote.revision.to_string(),"vaultId":s["vaultId"],"keyId":s["keyId"],"updatedAt":"2026-09-25T12:00:00Z","payloadSchemaVersion":1,"ciphertextBytes":URL_SAFE_NO_PAD.decode(s["ciphertext"].as_str().unwrap()).unwrap().len(),"ciphertextSha256":s["ciphertextSha256"],"lastOperationId":s["operationId"]})
                            }
                        },
                        ("GET", "/v2/me/vault/snapshot") => {
                            remote.snapshot_reads += 1;
                            remote.snapshot.clone().unwrap()
                        }
                        ("PUT", "/v2/me/vault/snapshot") => {
                            let value: Value = serde_json::from_slice(body).unwrap();
                            assert_eq!(
                                headers["if-match"],
                                format!("\"fixture-{}\"", remote.revision)
                            );
                            assert_eq!(headers["idempotency-key"], value["operationId"]);
                            remote.revision += 1;
                            assert_eq!(value["revision"], remote.revision.to_string());
                            remote.puts.push(body.to_vec());
                            let receipt = json!({"operationId":value["operationId"],"status":"committed","kind":value["kind"],"committedRevision":value["revision"],"committedAt":"2026-09-25T12:00:00Z","vaultId":value["vaultId"],"ciphertextSha256":value["ciphertextSha256"]});
                            remote.snapshot = Some(value);
                            remote.receipt = Some(receipt.clone());
                            disconnect = std::mem::take(&mut remote.drop_response);
                            receipt
                        }
                        ("DELETE", "/v2/me/vault") => {
                            let value: Value = serde_json::from_slice(body).unwrap();
                            assert_eq!(headers["idempotency-key"], value["operationId"]);
                            assert_eq!(value["baseRevision"], remote.revision.to_string());
                            assert_eq!(value["expectedVaultId"], remote.snapshot.as_ref().unwrap()["vaultId"]);
                            remote.revision += 1;
                            remote.deletes += 1;
                            remote.snapshot = None;
                            let receipt = json!({"operationId":value["operationId"],"status":"committed","kind":"delete","committedRevision":remote.revision.to_string(),"committedAt":"2026-09-25T12:00:00Z","vaultId":value["expectedVaultId"],"ciphertextSha256":null});
                            remote.receipt = Some(receipt.clone());
                            disconnect = std::mem::take(&mut remote.drop_response);
                            receipt
                        }
                        ("GET", path) if path.starts_with("/v2/me/operations/") => {
                            remote.receipt.clone().unwrap()
                        }
                        _ => panic!("unexpected fixture request: {method} {path}"),
                    };
                    (
                        "200 OK",
                        response,
                        format!("\"fixture-{}\"", remote.revision),
                        disconnect,
                    )
                };
                if disconnect {
                    continue;
                }
                let body = serde_json::to_vec(&response).unwrap();
                let reply = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nIdempotency-Replayed: false\r\nContent-Length: {}\r\nETag: {etag}\r\nConnection: close\r\n\r\n", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });
        Self {
            origin,
            state,
            upload_arrived,
            allow_upload,
            task,
        }
    }
}

#[tokio::test]
async fn listener_probes_do_not_consume_sync_requests_or_stop_the_fixture() {
    let server = Server::start().await;
    let address = server.origin.strip_prefix("http://").unwrap();
    drop(tokio::net::TcpStream::connect(address).await.unwrap());
    for (request, status) in [("HEAD /", 404), ("GET /v2/capabilities", 200)] {
        let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
        let head = format!("{request} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        socket.write_all(head.as_bytes()).await.unwrap();
        let mut reply = String::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            socket.read_to_string(&mut reply),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(reply.starts_with(&format!("HTTP/1.1 {status} ")), "{reply}");
    }
    assert_eq!(server.state.lock().unwrap().requests, 1);
}

struct Fixture {
    service: EncryptedSyncService,
    events: crate::events::BackendEventPublisher,
    marketplace: Arc<crate::marketplace::MarketplaceService>,
    data: Arc<Data>,
    vault: Arc<Vault>,
    root: std::path::PathBuf,
}

#[tokio::test]
async fn materialized_preference_receipt_invalidates_ui_once() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture
        .data
        .materialized_next_export
        .store(true, Ordering::Release);
    fixture.create(false).await.unwrap();
    fixture.service.sync_now().await.unwrap();
    let events = fixture.events.replay_after(0);
    assert_eq!(
        events
            .events
            .iter()
            .filter(|event| matches!(
                event.kind,
                crate::events::BackendEventKind::CloudSyncRestoreCompleted(_)
            ))
            .count(),
        1
    );
    fixture.service.shutdown().await;
}

fn client_cache_filename() -> String {
    use sha2::{Digest, Sha256};
    format!("{}.enc", hex::encode(Sha256::digest(b"device\0client")))
}

#[tokio::test]
async fn earlier_client_cache_is_never_consent_and_local_extensions_survive_v2_reset() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    let local = fixture.local(&server);
    let original = json!({"locale": "zh-CN", "future": {"enabled": true}});
    local
        .write("device", "local-preferences", original.clone())
        .await
        .unwrap();
    let legacy = fixture.root.join("protected").join(client_cache_filename());
    let old_bytes = b"opaque previous client state";
    crate::fs_ops::write(&legacy, old_bytes).unwrap();
    assert!(!local.initialized().unwrap());
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "consent_required"
    );
    assert_eq!(server.state.lock().unwrap().requests, 0);
    fixture.prepare().await;
    fixture.service.reset_local_state().await.unwrap();
    assert_eq!(crate::fs_ops::read(&legacy).unwrap(), old_bytes);
    let actual: Value = local
        .read("device", "local-preferences")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(actual, original);
}

fn cache_snapshot(
    dir: &std::path::Path,
) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    crate::fs_ops::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name(),
                crate::fs_ops::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

fn isolated_cache(protected: &std::path::Path) -> Option<std::path::PathBuf> {
    crate::fs_ops::read_dir(protected)
        .unwrap()
        .map(Result::unwrap)
        .find(|item| item.file_name().to_string_lossy().starts_with("isolated-cloud-"))
        .map(|entry| entry.path())
}

#[tokio::test]
async fn damaged_remote_cache_can_be_isolated_without_clearing_device_data_or_restore_evidence() {
    for record in [
        "client",
        "last-seen-revision",
        "baseline",
        "pending",
        "missing-key",
        "missing-owner",
        "missing-auth-mode",
        "missing-origin",
    ] {
        let server = Server::start().await;
        let fixture = Fixture::new(&server).await;
        fixture.prepare().await;
        let protected = fixture.root.join("protected");
        let cache = protected.join("cloud-v2");
        let old = protected.join("old-client.enc");
        crate::fs_ops::write(&old, b"legacy ciphertext").unwrap();
        let account =
            LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
        // Exercise each record independently. Directory iteration order varies by filesystem.
        match record {
            "missing-key" => fixture.vault.secrets.lock().unwrap().clear(),
            "client" => crate::fs_ops::write(cache.join(client_cache_filename()), b"damaged cache")
                .unwrap(),
            "missing-owner" | "missing-auth-mode" | "missing-origin" => {
                let local = fixture.local(&server);
                let mut settings = local.read_client().await.unwrap();
                match record {
                    "missing-owner" => settings.owner_id = None,
                    "missing-auth-mode" => settings.auth_mode = None,
                    _ => settings.service_origin = None,
                }
                local.write("device", "client", settings).await.unwrap();
            }
            _ => fixture
                .local(&server)
                .write(&account, record, "invalid document")
                .await
                .unwrap(),
        }
        let restarted = fixture.reopen(&server);
        let failure = restarted
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap_err();
        assert_eq!(failure.message, "recovery_required");
        // Preparing a connection can save a fresh encrypted client envelope.
        // Reset must preserve the complete directory from this point onward.
        let before = cache_snapshot(&cache);
        fixture.data.fail_restore.store(true, Ordering::Release);
        assert!(restarted.reset_local_state().await.is_err());
        assert!(
            cache_snapshot(&cache) == before,
            "mutated cache for {record}"
        );
        fixture.data.fail_restore.store(false, Ordering::Release);
        fixture.vault.deny.store(true, Ordering::Release);
        let locked = fixture.reopen(&server);
        assert!(locked.reset_local_state().await.is_err());
        assert!(
            cache_snapshot(&cache) == before,
            "mutated cache for {record}"
        );
        fixture.vault.deny.store(false, Ordering::Release);
        let status = fixture.reopen(&server).reset_local_state().await.unwrap();
        assert!(!status.enabled && !status.key_remembered);
        assert!(status.consent_version.is_none());
        assert_eq!(crate::fs_ops::read(&old).unwrap(), b"legacy ciphertext");
        assert!(!cache.exists());
        let isolated = isolated_cache(&protected)
            .unwrap_or_else(|| panic!("missing isolated cache for {record}"));
        assert!(
            cache_snapshot(&isolated) == before,
            "changed evidence for {record}"
        );
        let after = fixture.reopen(&server);
        let next = after.prepare_enable(CONSENT_VERSION.into()).await.unwrap();
        assert_eq!(next.next_step, EnableStep::Create);
        assert!(server.state.lock().unwrap().puts.is_empty());
    }
}

#[tokio::test]
async fn reset_preserves_orphaned_account_state_when_client_is_missing() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    let protected = fixture.root.join("protected");
    let cache = protected.join("cloud-v2");
    let account = LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
    fixture
        .local(&server)
        .write(&account, "pending", "orphan")
        .await
        .unwrap();
    crate::fs_ops::remove_file(cache.join(client_cache_filename())).unwrap();
    let before = cache_snapshot(&cache);
    assert!(!before.is_empty());
    fixture.reopen(&server).reset_local_state().await.unwrap();
    assert!(!cache.exists());
    assert!(cache_snapshot(&isolated_cache(&protected).unwrap()) == before);
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn reset_forgets_unlock_key_and_live_session_without_signing_out() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    let has_unlock_key = || {
        fixture
            .vault
            .secrets
            .lock()
            .unwrap()
            .keys()
            .any(|id| id.starts_with("cloud-sync.e2ee.key."))
    };
    assert!(has_unlock_key());
    fixture.vault.deny_remove.store(true, Ordering::Release);
    assert!(fixture.service.reset_local_state().await.is_err());
    assert!(fixture.local(&server).initialized().unwrap());
    fixture.vault.deny_remove.store(false, Ordering::Release);
    let status = fixture.service.reset_local_state().await.unwrap();
    assert!(!status.enabled && !status.key_remembered);
    assert!(status.vault_id.is_none() && status.remote_revision.is_none());
    assert!(!has_unlock_key());
    assert!(isolated_cache(&fixture.root.join("protected")).is_none());
    assert!(!fixture.local(&server).initialized().unwrap());
    assert_eq!(
        fixture
            .service
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap()
            .next_step,
        EnableStep::Unlock
    );
    fixture.service.shutdown().await;
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = crate::fs_ops::remove_dir_all(&self.root);
    }
}
impl Fixture {
    async fn new(server: &Server) -> Self {
        Self::with_scope(server, false).await
    }
    async fn with_scope(server: &Server, mobile_product_whitelist: bool) -> Self {
        Self::with_device(server, mobile_product_whitelist, None).await
    }
    async fn with_device(server: &Server, mobile_product_whitelist: bool, device: Option<&str>) -> Self {
        let root =
            std::env::temp_dir().join(format!("openless-e2ee-service-{}", uuid::Uuid::new_v4()));
        let repos =
            crate::BackendRepositories::open(&root, &crate::PlatformProfile::portable()).unwrap();
        let vault = Arc::new(Vault::default());
        vault
            .write(
                CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token")
                    .unwrap(),
                SecretValue::new("fixture-github-token"),
            )
            .await
            .unwrap();
        let mut config = crate::MarketplaceConfig::new(&server.origin).unwrap();
        config.github_user_url = format!("{}/github/user", server.origin).parse().unwrap();
        let events =
            crate::events::BackendEventPublisher::new(Arc::new(crate::events::EventBus::new(100)));
        let marketplace = Arc::new(
            crate::marketplace::MarketplaceService::new(
                config,
                vault.clone(),
                repos.preferences,
                repos.style_packs,
                events.clone(),
                Arc::new(AtomicU64::new(0)),
            )
            .unwrap(),
        );
        let mut data = Data::new();
        if let Some(id) = device {
            let mut identity = data.device();
            identity.id = id.to_owned();
            if mobile_product_whitelist { identity.os = "ios".into(); }
            Arc::get_mut(&mut data).unwrap().identity = Some(identity);
        }
        let local = LocalStorage::new(
            root.join("protected"),
            server.origin.clone(),
            data.device().id.clone(),
            vault.clone(),
        );
        let service = EncryptedSyncService::new(
            SyncServiceConfig {
                origin: server.origin.clone(),
                github_client_id: CLIENT.into(),
                mobile_product_whitelist,
            },
            crate::cloud_sync_e2ee::object_store::open_loopback,
            marketplace.clone(),
            local,
            data.clone(),
            vault.clone(),
            events.clone(),
        );
        Self {
            service,
            events,
            marketplace,
            data,
            vault,
            root,
        }
    }
    fn local(&self, server: &Server) -> LocalStorage {
        LocalStorage::new(
            self.root.join("protected"),
            server.origin.clone(),
            self.data.device().id.clone(),
            self.vault.clone(),
        )
    }
    fn reopen(&self, server: &Server) -> EncryptedSyncService {
        let events =
            crate::events::BackendEventPublisher::new(Arc::new(crate::events::EventBus::new(100)));
        EncryptedSyncService::new(
            SyncServiceConfig {
                origin: server.origin.clone(),
                github_client_id: CLIENT.into(),
                mobile_product_whitelist: false,
            },
            crate::cloud_sync_e2ee::object_store::open_loopback,
            self.marketplace.clone(),
            self.local(server),
            self.data.clone(),
            self.vault.clone(),
            events,
        )
    }
    async fn prepare(&self) {
        assert_eq!(
            self.service
                .prepare_enable(CONSENT_VERSION.into())
                .await
                .unwrap()
                .next_step,
            EnableStep::Create
        );
    }
    async fn create(&self, remember: bool) -> SyncResult<EncryptedSyncStatus> {
        self.service
            .create(
                PASSWORD.into(),
                PASSWORD.into(),
                remember,
                CONSENT_VERSION.into(),
                "0".into(),
            )
            .await
    }
    async fn set_custom_token(&self, token: &str) {
        if self.data.custom_server_origin().is_none() {
            self.data
                .set_custom_server_origin(Some(self.service.status().service_origin));
        }
        self.vault
            .write(
                CredentialKey::new(
                    CredentialNamespace::Application,
                    None,
                    crate::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new(token),
            )
            .await
            .unwrap();
    }
    async fn custom_token(&self) -> Option<SecretValue> {
        self.vault
            .read(
                CredentialKey::new(
                    CredentialNamespace::Application,
                    None,
                    crate::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
                )
                .unwrap(),
            )
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn disabled_start_and_changes_make_no_network_requests_or_key_entries() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture
        .service
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    fixture.data.edit("changed while disabled");
    tokio::time::sleep(std::time::Duration::from_millis(850)).await;
    assert_eq!(server.state.lock().unwrap().requests, 0);
    assert!(fixture.vault.secrets.lock().unwrap().is_empty());
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn offline_repair_keeps_the_worker_available_without_replaying_on_its_own() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.data.fail_restore.store(true, Ordering::Release);
    let result = fixture.service.start(Arc::new(crate::TokioTaskSpawner)).await;
    assert!(result.is_err());
    assert!(fixture.service.status().recovery_required);
    fixture.service.suspend_for_quarantine().await;
    fixture.data.fail_restore.store(false, Ordering::Release);
    fixture
        .service
        .repair_offline(async { Ok(()) })
        .await
        .unwrap();
    assert!(!fixture.service.status().recovery_required);
    assert_eq!(server.state.lock().unwrap().requests, 0);
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.edit("after offline repair");
    wait_for_auto_sync(|| server.state.lock().unwrap().revision == 2).await;
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn offline_repair_excludes_old_baseline_and_unknown_writes_across_restart() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.edit("write with lost receipt");
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    let requests = server.state.lock().unwrap().requests;
    fixture.service.suspend_for_quarantine().await;
    fixture.data.edit("private edits after quarantine");
    fixture
        .service
        .repair_offline(async { Ok(()) })
        .await
        .unwrap();
    assert!(!fixture.service.status().enabled);
    assert_eq!(server.state.lock().unwrap().requests, requests);
    let local = fixture.local(&server);
    let namespace =
        LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
    let settings: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert!(!settings.enabled && settings.remember_key);
    assert_eq!(settings.local_image_epoch, 1);
    for name in ["pending", "baseline", "last-seen-revision"] {
        assert!(local
            .read::<Value>(&namespace, name)
            .await
            .unwrap()
            .is_some());
    }
    fixture.service.shutdown().await;
    let reopened = fixture.reopen(&server);
    let step = reopened
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    assert_eq!(step.next_step, EnableStep::RestoreReview);
    assert!(!step.status.enabled);
    assert_eq!(
        reopened.set_enabled(true).await.unwrap_err().message,
        "restore_review_required"
    );
    assert_eq!(server.state.lock().unwrap().put_attempts, 2);
    reopened.shutdown().await;
}

#[tokio::test]
async fn offline_repair_resumes_auto_sync_only_after_reviewing_the_remote_image() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture
        .service
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    fixture.service.suspend_for_quarantine().await;
    fixture
        .service
        .repair_offline(async { Ok(()) })
        .await
        .unwrap();
    let next = fixture
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    assert_eq!(next.next_step, EnableStep::RestoreReview);
    let preview = fixture.service.preview_restore("1".into()).await.unwrap();
    let state = fixture
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();
    assert!(state.enabled);
    fixture.data.edit("post-review dictation");
    wait_for_auto_sync(|| server.state.lock().unwrap().revision == 2).await;
    fixture.service.shutdown().await;
    let reopened = fixture.reopen(&server);
    assert_eq!(
        reopened
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap()
            .next_step,
        EnableStep::Ready
    );
    reopened.shutdown().await;
}

#[tokio::test]
async fn server_reconfiguration_revokes_disclosure_even_before_connecting() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    for origin in [Some("https://private.example".to_owned()), None] {
        let token = if origin.is_some() { "custom" } else { "" };
        let status = fixture
            .service
            .configure_server(origin, token.into())
            .await
            .unwrap();
        assert!(status.consent_version.is_none());
        let stored: local::ClientSettings = fixture
            .local(&server)
            .read("device", "client")
            .await
            .unwrap()
            .unwrap();
        assert!(stored.consent_version.is_none());
        assert!(!stored.enabled && !stored.remember_key);
    }
}

#[tokio::test]
async fn sign_out_while_recovery_is_fenced_revokes_the_key_and_disables_restart() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.shutdown().await;
    fixture.data.fail_restore.store(true, Ordering::Release);
    let reopened = fixture.reopen(&server);
    let state = reopened.sign_out().await.unwrap();
    assert_eq!(state.auth_state, AuthState::SignedOut);
    assert!(!state.enabled && !state.key_remembered);
    let local = fixture.local(&server);
    let stored: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert!(!stored.enabled && !stored.remember_key);
    assert!(local.locked_out().await.unwrap());
    let owner = LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
    assert!(local
        .remembered(
            &owner,
            stored.vault_id.as_ref().unwrap(),
            stored.key_id.as_ref().unwrap()
        )
        .await
        .unwrap()
        .is_none());
    assert!(fixture.data.fail_restore.load(Ordering::Acquire));
    reopened.shutdown().await;
}

#[tokio::test]
async fn deferred_sign_out_is_completed_before_the_next_client_initialization() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    // A process interruption between token revocation and opening the encrypted client.
    local.set_sign_out_pending(true).await.unwrap();
    local.set_lockout(true).await.unwrap();
    let reopened = fixture.reopen(&server);
    let next = reopened
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    assert_eq!(next.next_step, EnableStep::Unlock);
    assert!(!next.status.enabled && !next.status.key_remembered);
    assert!(!local.sign_out_pending().await.unwrap());
    reopened.shutdown().await;
}

#[tokio::test]
async fn cached_connection_rebuilds_after_captured_proxy_policy_changes() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture
        .service
        .connect_with_proxy_setting_for_test(false)
        .await
        .unwrap();
    let direct_requests = server.state.lock().unwrap().requests;
    fixture
        .service
        .connect_with_proxy_setting_for_test(false)
        .await
        .unwrap();
    assert_eq!(server.state.lock().unwrap().requests, direct_requests);
    fixture
        .service
        .connect_with_proxy_setting_for_test(true)
        .await
        .unwrap();
    let enabled_requests = server.state.lock().unwrap().requests;
    assert!(
        enabled_requests >= direct_requests + 2,
        "new policy must recheck capabilities and exchange a new session"
    );
    fixture
        .service
        .connect_with_proxy_setting_for_test(true)
        .await
        .unwrap();
    assert_eq!(server.state.lock().unwrap().requests, enabled_requests);
    fixture
        .service
        .connect_with_proxy_setting_for_test(false)
        .await
        .unwrap();
    assert!(server.state.lock().unwrap().requests >= enabled_requests + 2);
    assert!(server.state.lock().unwrap().puts.is_empty());
    fixture.service.shutdown().await;
}

async fn wait_for_auto_sync(mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while !ready() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("automatic sync did not reach the expected state");
}

async fn start_ready_auto_sync(fixture: &Fixture) {
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    let before = fixture.data.export_attempts.load(Ordering::Acquire);
    fixture
        .service
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    wait_for_auto_sync(|| {
        fixture.data.export_attempts.load(Ordering::Acquire) > before
            && fixture.service.status().sync_state == SyncState::Ready
    })
    .await;
}

#[tokio::test]
async fn auto_sync_retries_capture_after_local_only_writer_without_another_user_event() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    let gate = crate::cloud_sync_e2ee_store::gate::SyncWriteGate::open(
        fixture.root.join("capture-gate.json"),
    )
    .unwrap();
    *fixture.data.capture_gate.lock().unwrap() = Some(gate.clone());
    let changes = gate.subscribe();
    let generation = gate.generation().unwrap();
    let local_only = gate.begin_mutation().unwrap();
    let before = fixture.data.export_attempts.load(Ordering::Acquire);
    fixture.data.edit("user edit preceding a local-only write");
    wait_for_auto_sync(|| {
        fixture.data.export_attempts.load(Ordering::Acquire) > before
            && fixture
                .service
                .status()
                .last_error
                .as_ref()
                .is_some_and(|failure| failure.code == "sync_documents_source_changed")
    })
    .await;
    local_only.commit(ChangeOrigin::LocalOnly).unwrap();
    assert_eq!(gate.generation().unwrap(), generation);
    assert!(
        !changes.has_changed().unwrap(),
        "LocalOnly completion must not be mistaken for another user edit"
    );
    wait_for_auto_sync(|| {
        fixture
            .service
            .status()
            .last_synced_local_generation
            .as_deref()
            == Some("2")
    })
    .await;
    assert_eq!(fixture.service.status().sync_state, SyncState::Ready);
    assert_eq!(server.state.lock().unwrap().puts.len(), 2);
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn auto_sync_capture_retry_is_bounded_while_local_writer_stays_busy() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    let gate = crate::cloud_sync_e2ee_store::gate::SyncWriteGate::open(
        fixture.root.join("capture-gate.json"),
    )
    .unwrap();
    *fixture.data.capture_gate.lock().unwrap() = Some(gate.clone());
    let local_only = gate.begin_mutation().unwrap();
    let before = fixture.data.export_attempts.load(Ordering::Acquire);
    fixture
        .data
        .edit("pending while local writer remains active");
    wait_for_auto_sync(|| {
        fixture.data.export_attempts.load(Ordering::Acquire) == before + 5
            && fixture.service.status().last_error.is_some()
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert_eq!(
        fixture.data.export_attempts.load(Ordering::Acquire),
        before + 5
    );
    assert_eq!(server.state.lock().unwrap().puts.len(), 1);
    local_only.commit(ChangeOrigin::LocalOnly).unwrap();
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn auto_sync_does_not_retry_an_unknown_upload_outcome() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    server.state.lock().unwrap().drop_response = true;
    fixture.data.edit("upload with a lost acknowledgement");
    wait_for_auto_sync(|| fixture.service.status().sync_state == SyncState::OutcomeUnknown).await;
    let requests = server.state.lock().unwrap().requests;
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert_eq!(server.state.lock().unwrap().requests, requests);
    assert_eq!(server.state.lock().unwrap().puts.len(), 2);
    assert!(fixture.service.status().pending_operation_id.is_some());
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn auto_sync_does_not_retry_network_failure() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    server.state.lock().unwrap().drop_metadata_response = true;
    fixture
        .data
        .edit("pending after a metadata transport failure");
    wait_for_auto_sync(|| {
        fixture
            .service
            .status()
            .last_error
            .as_ref()
            .is_some_and(|failure| failure.code == "transport_failed")
    })
    .await;
    let requests = server.state.lock().unwrap().requests;
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert_eq!(server.state.lock().unwrap().requests, requests);
    assert_eq!(server.state.lock().unwrap().puts.len(), 1);
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn auto_sync_local_retry_releases_runtime_and_respects_pause() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    let gate = crate::cloud_sync_e2ee_store::gate::SyncWriteGate::open(
        fixture.root.join("capture-gate.json"),
    )
    .unwrap();
    *fixture.data.capture_gate.lock().unwrap() = Some(gate.clone());
    let local_only = gate.begin_mutation().unwrap();
    let runtime_releases_before = fixture.service.runtime_release_count_for_test();
    fixture.data.edit("pause before a delayed local retry");
    wait_for_auto_sync(|| {
        fixture
            .service
            .status()
            .last_error
            .as_ref()
            .is_some_and(|failure| failure.code == "sync_documents_source_changed")
            && fixture.service.runtime_release_count_for_test() > runtime_releases_before
    })
    .await;
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        fixture.service.set_enabled(false),
    )
    .await
    .expect("local retry must release the runtime lock")
    .unwrap();
    let attempts = fixture.data.export_attempts.load(Ordering::Acquire);
    local_only.commit(ChangeOrigin::LocalOnly).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert_eq!(
        fixture.data.export_attempts.load(Ordering::Acquire),
        attempts
    );
    assert_eq!(server.state.lock().unwrap().puts.len(), 1);
    fixture.service.set_enabled(true).await.unwrap();
    wait_for_auto_sync(|| {
        fixture
            .service
            .status()
            .last_synced_local_generation
            .as_deref()
            == Some("2")
    })
    .await;
    assert_eq!(server.state.lock().unwrap().puts.len(), 2);
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn auto_sync_local_retry_cannot_reconcile_a_later_manual_unknown_upload() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    start_ready_auto_sync(&fixture).await;
    let gate = crate::cloud_sync_e2ee_store::gate::SyncWriteGate::open(
        fixture.root.join("capture-gate.json"),
    )
    .unwrap();
    *fixture.data.capture_gate.lock().unwrap() = Some(gate.clone());
    let local_only = gate.begin_mutation().unwrap();
    fixture
        .data
        .edit("manual upload takes over a local-busy automatic retry");
    wait_for_auto_sync(|| {
        fixture
            .service
            .status()
            .last_error
            .as_ref()
            .is_some_and(|failure| failure.code == "sync_documents_source_changed")
    })
    .await;
    local_only.commit(ChangeOrigin::LocalOnly).unwrap();
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    let pending = fixture.service.status().pending_operation_id;
    let requests = server.state.lock().unwrap().requests;
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    assert_eq!(
        server.state.lock().unwrap().requests,
        requests,
        "the obsolete retry must not query/replay the newer pending operation"
    );
    assert_eq!(fixture.service.status().pending_operation_id, pending);
    assert_eq!(
        fixture.service.status().sync_state,
        SyncState::OutcomeUnknown
    );
    assert_eq!(server.state.lock().unwrap().puts.len(), 2);
    fixture.service.shutdown().await;
}

#[tokio::test]
async fn history_round_trips_and_deletions_converge_without_overwriting_mobile_settings() {
    let server = Server::start().await;
    let desktop = Fixture::new(&server).await;
    let phone = Fixture::with_scope(&server, true).await;
    let id = "33333333-3333-4333-8333-333333333333";
    desktop
        .data
        .documents
        .lock()
        .unwrap()
        .documents
        .push(LogicalDocument {
            id: id.into(),
            kind: DocumentKind::History,
            schema_version: 1,
            value: json!({
                "id":id, "createdAt":"2026-11-30T16:40:00Z", "rawTranscript":"private note",
                "finalText":"private note", "mode":"raw", "insertStatus":"inserted",
                "hasAudioRecording":false, "sortIndex":0
            }),
        });
    desktop.prepare().await;
    desktop.create(true).await.unwrap();
    phone.data.edit("local mobile setting");
    phone
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    phone.service.unlock(PASSWORD.into(), false).await.unwrap();
    let preview = phone.service.preview_restore("1".into()).await.unwrap();
    phone
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();
    {
        let mut data = phone.data.documents.lock().unwrap();
        let history = data
            .documents
            .iter()
            .find(|doc| doc.id == id)
            .expect("desktop history");
        assert_eq!(history.value["finalText"], "private note");
        assert_eq!(history.value["hasAudioRecording"], false);
        let setting = data
            .documents
            .iter()
            .find(|doc| doc.id == "futureLayout")
            .unwrap();
        assert_eq!(setting.value, "local mobile setting");
        data.documents.retain(|doc| doc.id != id);
    }
    phone.data.generation.fetch_add(1, Ordering::AcqRel);
    phone.service.sync_now().await.unwrap();
    desktop.service.sync_now().await.unwrap();
    let data = desktop.data.documents.lock().unwrap();
    assert!(!data.documents.iter().any(|doc| doc.id == id));
    assert!(data.tombstones.iter().any(|mark| mark.id == id));
    let setting = data
        .documents
        .iter()
        .find(|doc| doc.id == "futureLayout")
        .unwrap();
    assert_eq!(setting.value, "private-fixture-history");
    for upload in &server.state.lock().unwrap().puts {
        let wire = std::str::from_utf8(upload).unwrap();
        assert!(!wire.contains("private note"));
        assert!(!wire.contains("local mobile setting"));
    }
}

#[tokio::test]
async fn local_encrypted_sync_keeps_server_opaque_and_merges_upgrade_fields_on_client() {
    let server = Server::start().await;
    let first = Fixture::new(&server).await;
    first.prepare().await;
    first.create(false).await.unwrap();

    let second = Fixture::new(&server).await;
    second
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    let before = second.data.documents.lock().unwrap().clone();
    assert!(second
        .service
        .unlock("WrongPassword!9876".into(), false)
        .await
        .is_err());
    assert_eq!(*second.data.documents.lock().unwrap(), before);
    assert_eq!(server.state.lock().unwrap().revision, 1);
    second.service.unlock(PASSWORD.into(), false).await.unwrap();
    let preview = second.service.preview_restore("1".into()).await.unwrap();
    second
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();

    first.data.documents.lock().unwrap().documents.extend([
        LogicalDocument {
            id: "translationShiftTapCount".into(),
            kind: DocumentKind::Preferences,
            schema_version: 1,
            value: json!(3),
        },
        LogicalDocument {
            id: "futureClientOnlySetting".into(),
            kind: DocumentKind::Preferences,
            schema_version: 1,
            value: json!({"layout": "private-upgrade-layout", "version": 2}),
        },
    ]);
    first.data.generation.fetch_add(1, Ordering::AcqRel);
    first.service.sync_now().await.unwrap();

    second.data.edit("private-local-edit-on-second-client");
    second.service.sync_now().await.unwrap();
    first.service.sync_now().await.unwrap();
    for client in [&first, &second] {
        let documents = client.data.documents.lock().unwrap();
        for (id, expected) in [
            ("translationShiftTapCount", json!(3)),
            (
                "futureClientOnlySetting",
                json!({"layout": "private-upgrade-layout", "version": 2}),
            ),
            ("futureLayout", json!("private-local-edit-on-second-client")),
        ] {
            assert_eq!(
                documents
                    .documents
                    .iter()
                    .find(|doc| doc.id == id)
                    .unwrap()
                    .value,
                expected
            );
        }
    }
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.revision, 3);
    assert_eq!(remote.puts.len(), 3);
    for request in &remote.puts {
        let envelope: Value = serde_json::from_slice(request).unwrap();
        assert_eq!(envelope["protocolVersion"], 2);
        assert!(envelope["ciphertext"]
            .as_str()
            .is_some_and(|text| !text.is_empty()));
        assert!(envelope.get("documents").is_none());
        let text = std::str::from_utf8(request).unwrap();
        for private in [
            PASSWORD,
            "sk-private-fixture-key",
            "translationShiftTapCount",
            "futureClientOnlySetting",
            "private-upgrade-layout",
            "private-local-edit-on-second-client",
        ] {
            assert!(!text.contains(private));
        }
    }
}

#[tokio::test]
async fn create_encrypts_real_data_and_wrong_password_never_changes_local_data() {
    let server = Server::start().await;
    let first = Fixture::new(&server).await;
    first.prepare().await;
    let status = first.create(false).await.unwrap();
    assert!(status.enabled);
    assert_eq!(status.key_state, KeyState::Unlocked);
    assert_eq!(status.remote_revision.as_deref(), Some("1"));
    let raw = server.state.lock().unwrap().puts[0].clone();
    let request = std::str::from_utf8(&raw).unwrap();
    for private in [
        PASSWORD,
        "sk-private-fixture-key",
        "private-fixture-history",
        "fixture-github-token",
    ] {
        assert!(!request.contains(private));
    }
    let second = Fixture::new(&server).await;
    assert_eq!(
        second
            .service
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap()
            .next_step,
        EnableStep::Unlock
    );
    let before = second.data.documents.lock().unwrap().clone();
    assert!(second
        .service
        .unlock("WrongPassword!9876".into(), true)
        .await
        .is_err());
    assert_eq!(*second.data.documents.lock().unwrap(), before);
    assert_eq!(second.service.status().key_state, KeyState::Locked);
    assert!(!second.service.status().enabled);
    assert_eq!(server.state.lock().unwrap().revision, 1);
    let status = second.service.unlock(PASSWORD.into(), false).await.unwrap();
    assert_eq!(status.key_state, KeyState::Unlocked);
    assert!(
        !status.enabled,
        "a successful unlock must still require first restore review"
    );
}

#[tokio::test]
async fn lost_upload_response_reconciles_one_commit_without_another_put() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    server.state.lock().unwrap().drop_response = true;
    let failed = fixture.create(true).await.unwrap_err();
    assert_eq!(failed.message, "outcome_unknown");
    assert!(fixture.service.status().pending_operation_id.is_some());
    let status = fixture.service.sync_now().await.unwrap();
    assert!(status.pending_operation_id.is_none());
    assert!(status.last_successful_sync_at.is_some());
    assert_eq!(server.state.lock().unwrap().puts.len(), 1);
    assert_eq!(server.state.lock().unwrap().revision, 1);
}

#[tokio::test]
async fn sync_now_cancellation_before_commit_does_not_submit_a_write() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(false).await.unwrap();
    fixture.data.edit("private changes not yet uploaded");

    let arrived = Arc::new(tokio::sync::Notify::new());
    let allow = Arc::new(tokio::sync::Notify::new());
    server.state.lock().unwrap().delay_metadata = Some((arrived.clone(), allow.clone()));
    let service = fixture.service.clone();
    let sync = tokio::spawn(async move { service.sync_now().await });
    tokio::time::timeout(std::time::Duration::from_secs(10), arrived.notified())
        .await
        .unwrap();

    let task = fixture.service.status().task_id.unwrap();
    let acknowledged = fixture.service.cancel(&task).unwrap();
    assert_eq!(acknowledged.task_id.as_deref(), Some(task.as_str()));
    assert_eq!(acknowledged.sync_state, SyncState::Syncing);
    assert!(!sync.is_finished());
    allow.notify_one();
    assert_eq!(sync.await.unwrap().unwrap_err().message, "cancelled");
    let status = fixture.service.status();
    assert!(status.task_id.is_none());
    assert!(status.pending_operation_id.is_none());
    assert_eq!(status.sync_state, SyncState::Pending);
    assert_eq!(server.state.lock().unwrap().put_attempts, 1);
    assert_eq!(
        fixture.service.cancel(&task).unwrap_err().message,
        "stale_task"
    );
}

#[tokio::test]
async fn sync_now_cancellation_after_submit_keeps_the_committed_receipt() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(false).await.unwrap();
    fixture.data.edit("private changes in flight");
    server.state.lock().unwrap().delay_upload = true;
    let service = fixture.service.clone();
    let sync = tokio::spawn(async move { service.sync_now().await });
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        server.upload_arrived.notified(),
    )
    .await
    .unwrap();

    let task = fixture.service.status().task_id.unwrap();
    let acknowledged = fixture.service.cancel(&task).unwrap();
    assert!(acknowledged.pending_operation_id.is_some());
    assert_eq!(acknowledged.sync_state, SyncState::Syncing);
    assert!(!sync.is_finished());
    server.allow_upload.notify_one();
    let status = sync.await.unwrap().unwrap();
    assert_eq!(status.sync_state, SyncState::Ready);
    assert!(status.task_id.is_none());
    assert!(status.pending_operation_id.is_none());
    assert_eq!(status.remote_revision.as_deref(), Some("2"));
    assert_eq!(status.last_synced_local_generation.as_deref(), Some("2"));
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.put_attempts, 2);
    assert_eq!(remote.revision, 2);
}

#[tokio::test]
async fn changes_during_upload_remain_pending_after_its_receipt() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    server.state.lock().unwrap().delay_upload = true;
    let service = fixture.service.clone();
    let upload = tokio::spawn(async move {
        service
            .create(
                PASSWORD.into(),
                PASSWORD.into(),
                false,
                CONSENT_VERSION.into(),
                "0".into(),
            )
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        server.upload_arrived.notified(),
    )
    .await
    .unwrap();
    fixture.data.edit("new text while upload in flight");
    server.allow_upload.notify_one();
    let status = upload.await.unwrap().unwrap();
    assert_eq!(status.last_synced_local_generation.as_deref(), Some("1"));
    assert_eq!(status.local_generation, "2");
    assert_eq!(status.sync_state, SyncState::Pending);
}

#[tokio::test]
async fn denied_system_key_storage_aborts_before_private_upload() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.vault.deny.store(true, Ordering::Release);
    assert!(fixture
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .is_err());
    assert!(server.state.lock().unwrap().puts.is_empty());
    assert!(fixture.vault.secrets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rejected_rotation_retains_the_actual_key_preference_across_restart() {
    for remember in [true, false] {
        let server = Server::start().await;
        let fixture = Fixture::new(&server).await;
        fixture.prepare().await;
        fixture.create(remember).await.unwrap();
        let original = fixture.service.status();
        let new_password = "TestChange2026!Secret";
        server.state.lock().unwrap().reject_upload = true;
        let failure = fixture
            .service
            .change_password(
                PASSWORD.into(),
                new_password.into(),
                new_password.into(),
                !remember,
            )
            .await
            .unwrap_err();
        assert_eq!(failure.message, "revision_conflict");
        let current = fixture.service.status();
        assert_eq!(current.key_remembered, remember);
        assert_eq!(current.key_id, original.key_id);
        assert!(current.pending_operation_id.is_none());
        let next = fixture
            .reopen(&server)
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap();
        assert_eq!(next.status.key_remembered, remember);
        assert_eq!(next.status.key_state == KeyState::Unlocked, remember);
    }
}

#[tokio::test]
async fn review_rotation_lost_response_must_not_keep_old_key_after_receipt() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    server.state.lock().unwrap().drop_response = true;
    let failure = fixture
        .service
        .change_password(
            PASSWORD.into(),
            "FreshOpenLess!8436".into(),
            "FreshOpenLess!8436".into(),
            true,
        )
        .await
        .unwrap_err();
    assert_eq!(failure.message, "outcome_unknown");
    let reconciled = fixture.service.sync_now().await;
    assert!(
        reconciled.is_ok(),
        "receipt of password rotation must load its matching key: {:?}",
        reconciled.as_ref().err()
    );
}

#[tokio::test]
async fn review_lock_must_drop_memory_key_even_when_recovery_fails() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.fail_restore.store(true, Ordering::Release);
    assert!(fixture.service.lock().await.is_err());
    assert_eq!(
        fixture.service.status().key_state,
        KeyState::Locked,
        "lock must not preserve unlocked key on recovery error"
    );
}

#[tokio::test]
async fn review_pending_receipt_must_not_undo_a_later_explicit_lock() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.edit("changed data");
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    fixture.vault.deny_remove.store(true, Ordering::Release);
    assert_eq!(
        fixture.service.lock().await.unwrap_err().message,
        "secure_storage_denied"
    );
    assert_eq!(fixture.service.status().key_state, KeyState::Locked);
    let _ = fixture.service.sync_now().await;
    assert_eq!(
        fixture.service.status().key_state,
        KeyState::Locked,
        "replaying a prior operation must preserve later explicit lock intent"
    );
}

#[tokio::test]
async fn review_first_submit_explicit_cas_rejection_must_not_stick_as_unknown() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.edit("local edit racing another device");
    server.state.lock().unwrap().reject_upload = true;
    let rejection = fixture.service.sync_now().await.unwrap_err();
    assert_eq!(rejection.message, "revision_conflict");
    assert!(
        fixture.service.status().pending_operation_id.is_none(),
        "a first submit definitively rejected by CAS must allow a fresh metadata/merge cycle"
    );
}

#[tokio::test]
async fn cancelled_local_write_cannot_overwrite_a_later_lock_record() {
    struct Paused {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }
    impl serde::Serialize for Paused {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.entered.notify_one();
            let (mutex, cv) = &*self.release;
            let guard = mutex.lock().unwrap();
            drop(cv.wait_while(guard, |released| !*released).unwrap());
            json!({"enabled": true, "rememberKey": true}).serialize(serializer)
        }
    }
    let root = std::env::temp_dir().join(format!(
        "openless-e2ee-local-cancel-{}",
        uuid::Uuid::new_v4()
    ));
    let store = LocalStorage::new(
        root.clone(),
        "https://sync.example".into(),
        "fixture-device".into(),
        Arc::new(Vault::default()),
    );
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let old_store = store.clone();
    let old = tokio::spawn({
        let entered = entered.clone();
        let release = release.clone();
        async move {
            old_store
                .write("device", "client", Paused { entered, release })
                .await
        }
    });
    entered.notified().await;
    old.abort();
    let _ = old.await;
    let current_store = store.clone();
    let mut current = tokio::spawn(async move {
        current_store
            .write(
                "device",
                "client",
                json!({"enabled":false,"rememberKey":false}),
            )
            .await
    });
    let early = tokio::time::timeout(std::time::Duration::from_millis(30), &mut current).await;
    {
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
    }
    let was_blocked = early.is_err();
    if was_blocked {
        current.await.unwrap().unwrap();
    }
    assert!(
        was_blocked,
        "new settings must queue behind the actual old blocking worker"
    );
    let value: Value = store.read("device", "client").await.unwrap().unwrap();
    assert_eq!(value, json!({"enabled":false,"rememberKey":false}));
    crate::fs_ops::remove_dir_all(root).unwrap();
}

#[test]
fn device_identity_is_create_only_and_never_replaced_over_existing_ciphertext() {
    let root =
        std::env::temp_dir().join(format!("openless-e2ee-device-id-{}", uuid::Uuid::new_v4()));
    crate::fs_ops::create_dir_all(&root).unwrap();
    let first = super::adapter::load_device_id(&root).unwrap();
    assert_eq!(first, super::adapter::load_device_id(&root).unwrap());
    assert!(!super::local::durable_create(&root.join("device-id"), b"replacement").unwrap());
    assert_eq!(
        first,
        crate::fs_ops::read_to_string(root.join("device-id")).unwrap()
    );
    crate::fs_ops::create_dir_all(root.join("protected")).unwrap();
    crate::fs_ops::write(root.join("protected/state.enc"), b"existing ciphertext").unwrap();
    crate::fs_ops::remove_file(root.join("device-id")).unwrap();
    assert_eq!(
        super::adapter::load_device_id(&root).unwrap_err().message,
        "recovery_required"
    );
    assert!(!root.join("device-id").exists());
    crate::fs_ops::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn expired_unknown_receipt_can_be_resolved_by_explicit_review_of_a_newer_head() {
    let server = Server::start().await;
    let first = Fixture::new(&server).await;
    first.prepare().await;
    first.create(true).await.unwrap();
    first.data.edit("first device change");
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        first.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    let second = Fixture::new(&server).await;
    second
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    second.service.unlock(PASSWORD.into(), false).await.unwrap();
    let preview = second.service.preview_restore("2".into()).await.unwrap();
    second
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();
    second.data.edit("second device change");
    second.service.sync_now().await.unwrap();
    assert_eq!(server.state.lock().unwrap().revision, 3);
    server.state.lock().unwrap().hide_receipts = true;
    assert_eq!(
        first.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    let preview = first.service.preview_restore("3".into()).await.unwrap();
    assert!(preview.unconfirmed_operation_id.is_some());
    assert!(!preview.conflicts.is_empty());
    let choices = preview
        .conflicts
        .iter()
        .map(|item| SyncConflictChoice {
            id: item.id.clone(),
            side: ConflictSide::Cloud,
        })
        .collect();
    let status = first
        .service
        .apply_restore(preview.preview_id, RestoreMode::Merge, choices)
        .await
        .unwrap();
    assert!(status.pending_operation_id.is_none());
    first.data.edit("a reviewed new operation");
    first.service.sync_now().await.unwrap();
    assert_eq!(server.state.lock().unwrap().revision, 4);
}

#[tokio::test]
async fn round2_lock_must_remove_key_of_retired_unknown_password_rotation() {
    let server = Server::start().await;
    let first = Fixture::new(&server).await;
    first.prepare().await;
    first.create(true).await.unwrap();
    server.state.lock().unwrap().drop_response = true;
    let second_password = "MiddleOpenLess!3827";
    assert_eq!(
        first
            .service
            .change_password(
                PASSWORD.into(),
                second_password.into(),
                second_password.into(),
                true
            )
            .await
            .unwrap_err()
            .message,
        "outcome_unknown"
    );
    let second = Fixture::new(&server).await;
    second
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    second
        .service
        .unlock(second_password.into(), false)
        .await
        .unwrap();
    let preview = second.service.preview_restore("2".into()).await.unwrap();
    second
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();
    let third_password = "ThirdOpenLess!4829";
    second
        .service
        .change_password(
            second_password.into(),
            third_password.into(),
            third_password.into(),
            true,
        )
        .await
        .unwrap();
    assert_eq!(server.state.lock().unwrap().revision, 3);
    server.state.lock().unwrap().hide_receipts = true;
    assert_eq!(
        first.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    first
        .service
        .unlock(third_password.into(), true)
        .await
        .unwrap();
    let preview = first.service.preview_restore("3".into()).await.unwrap();
    assert!(preview.unconfirmed_operation_id.is_some());
    first.vault.deny_remove.store(true, Ordering::Release);
    let denied = first
        .service
        .apply_restore(preview.preview_id.clone(), RestoreMode::Replace, vec![])
        .await
        .unwrap_err();
    assert_eq!(denied.message, "secure_storage_denied");
    assert!(
        first.service.status().pending_operation_id.is_some(),
        "failed key deletion must preserve the pending cleanup index"
    );
    first.vault.deny_remove.store(false, Ordering::Release);
    first
        .service
        .apply_restore(preview.preview_id, RestoreMode::Replace, vec![])
        .await
        .unwrap();
    first.service.lock().await.unwrap();
    let secrets = first.vault.secrets.lock().unwrap();
    assert!(
        !secrets
            .keys()
            .any(|key| key.starts_with("cloud-sync.e2ee.key.")),
        "explicit lock must forget even the retired uncertain password key"
    );
}

#[tokio::test]
async fn round2_refuses_previously_seen_revision_rollback_before_local_changes() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    let old = server.state.lock().unwrap().snapshot.clone();
    fixture.data.edit("newest local value");
    fixture.service.sync_now().await.unwrap();
    let before = fixture.data.documents.lock().unwrap().clone();
    let puts = server.state.lock().unwrap().puts.len();
    {
        let mut remote = server.state.lock().unwrap();
        remote.snapshot = old;
        remote.revision = 1;
    }
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "revision_rollback"
    );
    assert_eq!(
        fixture.service.status().remote_revision.as_deref(),
        Some("2")
    );
    assert_eq!(fixture.data.documents.lock().unwrap().clone(), before);
    assert_eq!(server.state.lock().unwrap().puts.len(), puts);
}

#[tokio::test]
async fn round2_sync_key_deletion_failure_must_not_prevent_account_sign_out() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.vault.deny_remove.store(true, Ordering::Release);
    assert_eq!(
        fixture.service.sign_out().await.unwrap_err().message,
        "secure_storage_denied"
    );
    let oauth = fixture
        .vault
        .read(
            CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token")
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        oauth.is_none(),
        "a sync key cleanup failure must still attempt ordinary account token removal"
    );
    assert_eq!(fixture.service.status().auth_state, AuthState::SignedOut);
}

#[tokio::test]
async fn custom_token_sign_in_takes_priority_over_github_and_never_calls_github_auth() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("fixture-custom-token").await;
    let status = fixture.service.sign_in_with_custom_token().await.unwrap();
    assert_eq!(status.auth_state, AuthState::SignedIn);
    assert_eq!(status.account.unwrap().github_id, OWNER);
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.token_auth_requests, 1);
    assert_eq!(
        remote.github_auth_requests, 0,
        "a configured custom token must win outright, never falling through to GitHub"
    );
}

#[tokio::test]
async fn sign_in_with_custom_token_fails_clearly_without_a_saved_token() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    assert_eq!(
        fixture
            .service
            .sign_in_with_custom_token()
            .await
            .unwrap_err()
            .message,
        "sign_in_required"
    );
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 0);
}

#[tokio::test]
async fn custom_token_credential_change_forces_reconnect_not_stale_cache() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("token-a").await;
    fixture.prepare().await;
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 1);
    fixture.prepare().await;
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 1);
    fixture.set_custom_token("token-b").await;
    fixture.prepare().await;
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 2);
}

#[tokio::test]
async fn custom_server_origin_change_forces_reconnect_not_stale_cache() {
    let first_server = Server::token().await;
    let replacement_server = Server::token().await;
    let fixture = Fixture::new(&first_server).await;
    fixture.set_custom_token("fixture-custom-token").await;
    fixture.prepare().await;
    assert_eq!(first_server.state.lock().unwrap().token_auth_requests, 1);

    fixture
        .data
        .set_custom_server_origin(Some(replacement_server.origin.clone()));
    fixture.service.sign_in_with_custom_token().await.unwrap();

    assert_eq!(
        replacement_server.state.lock().unwrap().token_auth_requests,
        1,
        "changing the live server origin must not reuse the old transport"
    );
    assert_eq!(
        fixture.service.status().service_origin,
        replacement_server.origin
    );
}

#[tokio::test]
async fn marketplace_logout_preserves_a_live_custom_sync_session() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("self-hosted-test").await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.sign_out_github().await.unwrap();
    assert!(fixture.marketplace.read_access_token().await.is_err());
    assert!(fixture.custom_token().await.is_some());
    let status = fixture.service.sync_now().await.unwrap();
    assert!(status.enabled && status.key_state == KeyState::Unlocked);
    assert_eq!(status.auth_state, AuthState::SignedIn);
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 1);
}

#[tokio::test]
async fn sign_out_with_custom_token_forgets_only_the_custom_token_not_github() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("fixture-custom-token").await;
    fixture.prepare().await;
    assert_eq!(fixture.service.status().auth_state, AuthState::SignedIn);
    fixture.service.sign_out().await.unwrap();
    assert_eq!(fixture.service.status().auth_state, AuthState::SignedOut);
    assert!(
        fixture.custom_token().await.is_none(),
        "sign_out must forget the custom token it authenticated with"
    );
    let github_token = fixture
        .vault
        .read(
            CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token")
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        github_token.is_some(),
        "sign_out from a custom-token session must never delete an unrelated GitHub credential"
    );
    assert_eq!(
        fixture
            .marketplace
            .read_access_token()
            .await
            .unwrap()
            .expose_secret(),
        "fixture-github-token",
        "custom-token sign-out must not invalidate the unrelated Marketplace session"
    );
}

mod setup_prompt_tests;

#[tokio::test]
async fn custom_token_read_failure_never_authenticates_with_github() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("custom-token").await;
    fixture
        .vault
        .deny_custom_read
        .store(true, Ordering::Release);
    let result = fixture.service.prepare_enable(CONSENT_VERSION.into()).await;
    assert_eq!(result.unwrap_err().message, "secure_storage_denied");
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.github_auth_requests, 0);
    assert_eq!(remote.token_auth_requests, 0);
}

#[tokio::test]
async fn switching_servers_does_not_reuse_revision_or_unlock_material() {
    let first = Server::token().await;
    let second = Server::token().await;
    let fixture = Fixture::new(&first).await;
    fixture.set_custom_token("token-a").await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.sign_out().await.unwrap();
    fixture.set_custom_token("token-b").await;
    fixture
        .data
        .set_custom_server_origin(Some(second.origin.clone()));
    fixture.service.sign_in_with_custom_token().await.unwrap();
    let result = fixture
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    assert_eq!(result.next_step, EnableStep::Create);
    assert_eq!(result.status.key_state, KeyState::Locked);
    assert!(!result.status.enabled);
    fixture
        .data
        .set_custom_server_origin(Some(first.origin.clone()));
    // The token now points at another service. A new disclosure must be
    // accepted even when both services resolve to the same numeric identity.
    assert_eq!(
        fixture
            .service
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap_err()
            .message,
        "consent_required"
    );
    assert!(fixture.service.status().consent_version.is_none());
    let result = fixture
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap();
    assert_eq!(result.next_step, EnableStep::Unlock);
}

#[tokio::test]
async fn orphaned_token_never_selects_a_default_server_or_github_identity() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("private-fixture-token").await;
    fixture.data.set_custom_server_origin(None);
    let failure = fixture
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .unwrap_err();
    assert_eq!(failure.message, "sign_in_required");
    assert_eq!(server.state.lock().unwrap().requests, 0);
    assert_ne!(
        LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap(),
        LocalStorage::account_namespace(&server.origin, AuthMode::Token, OWNER).unwrap()
    );
}

#[tokio::test]
async fn configured_custom_origin_without_token_never_uses_github() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture
        .data
        .set_custom_server_origin(Some(server.origin.clone()));
    assert_eq!(
        fixture
            .service
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap_err()
            .message,
        "sign_in_required"
    );
    assert_eq!(server.state.lock().unwrap().requests, 0);
}

#[tokio::test]
async fn custom_token_connections_follow_the_captured_proxy_setting() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("custom-token").await;
    fixture
        .service
        .connect_with_proxy_setting_for_test(false)
        .await
        .unwrap();
    fixture
        .service
        .connect_with_proxy_setting_for_test(true)
        .await
        .unwrap();
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 2);
    fixture
        .service
        .connect_with_proxy_setting_for_test(true)
        .await
        .unwrap();
    assert_eq!(server.state.lock().unwrap().token_auth_requests, 2);
}

#[tokio::test]
async fn configuration_failure_rolls_back_both_stores_and_stays_disabled() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("old-token").await;
    fixture
        .data
        .set_custom_server_origin(Some(server.origin.clone()));
    *fixture.data.origin_write_failures.lock().unwrap() = 1;
    assert_eq!(
        fixture
            .service
            .configure_server(Some("https://new.example".into()), "new-token".into())
            .await
            .unwrap_err()
            .message,
        "local_storage_unavailable"
    );
    assert_eq!(
        fixture.custom_token().await.unwrap().expose_secret(),
        "old-token"
    );
    assert_eq!(
        fixture.data.custom_server_origin(),
        Some(server.origin.clone())
    );
    assert!(!fixture.service.status().enabled);
    assert_eq!(server.state.lock().unwrap().requests, 0);
}

#[tokio::test]
async fn failed_configuration_rollback_is_recovered_before_authentication() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("old-token").await;
    fixture
        .data
        .set_custom_server_origin(Some(server.origin.clone()));
    *fixture.data.origin_write_failures.lock().unwrap() = 2;
    assert_eq!(
        fixture
            .service
            .configure_server(Some("https://new.example".into()), "new-token".into())
            .await
            .unwrap_err()
            .message,
        "recovery_required"
    );
    assert!(fixture.service.status().recovery_required);
    let reopened = fixture.reopen(&server);
    reopened.sign_in_with_custom_token().await.unwrap();
    assert_eq!(
        fixture.custom_token().await.unwrap().expose_secret(),
        "old-token"
    );
    assert_eq!(
        fixture.data.custom_server_origin(),
        Some(server.origin.clone())
    );
    assert_eq!(server.state.lock().unwrap().github_auth_requests, 0);
    assert!(!reopened.status().enabled);
    assert!(!reopened.status().recovery_required);
}

#[tokio::test]
async fn cancelled_configuration_is_recovered_and_cannot_race_authentication() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("old-token").await;
    fixture
        .data
        .set_custom_server_origin(Some(server.origin.clone()));
    fixture
        .vault
        .pause_custom_write
        .store(true, Ordering::Release);
    let service = fixture.service.clone();
    let saving = tokio::spawn(async move {
        service
            .configure_server(Some("https://new.example".into()), "new-token".into())
            .await
    });
    fixture.vault.custom_write_arrived.notified().await;
    assert_eq!(
        fixture
            .service
            .sign_in_with_custom_token()
            .await
            .unwrap_err()
            .message,
        "busy"
    );
    assert_eq!(server.state.lock().unwrap().requests, 0);
    saving.abort();
    assert!(saving.await.unwrap_err().is_cancelled());
    fixture.service.sign_in_with_custom_token().await.unwrap();
    assert_eq!(
        fixture.custom_token().await.unwrap().expose_secret(),
        "old-token"
    );
    assert_eq!(
        fixture.data.custom_server_origin(),
        Some(server.origin.clone())
    );
    assert!(!fixture.service.status().enabled);
}

#[tokio::test]
async fn custom_sign_out_without_cached_connection_preserves_marketplace() {
    let server = Server::token().await;
    let fixture = Fixture::new(&server).await;
    fixture.set_custom_token("custom-token").await;
    fixture.service.sign_out().await.unwrap();
    assert!(fixture.custom_token().await.is_none());
    assert_eq!(
        fixture
            .marketplace
            .read_access_token()
            .await
            .unwrap()
            .expose_secret(),
        "fixture-github-token"
    );
}

#[tokio::test]
async fn configuration_failure_discards_cached_identity_and_memory_key() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    *fixture.data.origin_write_failures.lock().unwrap() = 1;
    fixture
        .service
        .configure_server(Some("https://new.example".into()), "new-token".into())
        .await
        .unwrap_err();
    let status = fixture.service.status();
    assert_eq!(status.auth_state, AuthState::SignedOut);
    assert_eq!(status.key_state, KeyState::Locked);
    assert!(!status.enabled);
    assert!(fixture.custom_token().await.is_none());
    assert_eq!(
        fixture
            .service
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap()
            .next_step,
        EnableStep::Unlock
    );
}

#[tokio::test]
async fn outdated_consent_blocks_startup_manual_and_review_pending_replay_until_accepted() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.data.edit("pending private change");
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        fixture.service.sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    let namespace =
        LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
    let pending: serde_json::Value = local.read(&namespace, "pending").await.unwrap().unwrap();
    let mut settings: local::ClientSettings =
        local.read("device", "client").await.unwrap().unwrap();
    settings.consent_version = Some("encrypted-full-snapshot-v1".into());
    local.write("device", "client", settings).await.unwrap();
    let reopened = fixture.reopen(&server);
    let requests = server.state.lock().unwrap().requests;
    let puts = server.state.lock().unwrap().puts.len();
    reopened
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    wait_for_auto_sync(|| {
        reopened
            .status()
            .last_error
            .as_ref()
            .is_some_and(|failure| failure.code == "consent_required")
    })
    .await;
    assert_eq!(
        reopened.sync_now().await.unwrap_err().message,
        "consent_required"
    );
    assert_eq!(
        reopened
            .preview_restore("2".into())
            .await
            .unwrap_err()
            .message,
        "consent_required"
    );
    assert_eq!(
        reopened
            .unlock(PASSWORD.into(), true)
            .await
            .unwrap_err()
            .message,
        "consent_required"
    );
    assert_eq!(
        reopened
            .apply_restore("stale-preview".into(), RestoreMode::Replace, vec![])
            .await
            .unwrap_err()
            .message,
        "consent_required"
    );
    assert_eq!(server.state.lock().unwrap().requests, requests);
    assert_eq!(server.state.lock().unwrap().puts.len(), puts);
    assert_eq!(
        local
            .read::<serde_json::Value>(&namespace, "pending")
            .await
            .unwrap()
            .unwrap(),
        pending
    );
    let declined: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert_eq!(
        declined.consent_version.as_deref(),
        Some("encrypted-full-snapshot-v1")
    );
    server.state.lock().unwrap().drop_response = false;
    assert_eq!(
        reopened
            .prepare_enable(CONSENT_VERSION.into())
            .await
            .unwrap()
            .next_step,
        EnableStep::Ready
    );
    wait_for_auto_sync(|| reopened.status().sync_state == SyncState::Ready).await;
    assert!(local
        .read::<serde_json::Value>(&namespace, "pending")
        .await
        .unwrap()
        .is_none());
    assert_eq!(server.state.lock().unwrap().puts.len(), puts);
    assert_eq!(
        reopened.status().consent_version.as_deref(),
        Some(CONSENT_VERSION)
    );
    reopened.shutdown().await;
}

async fn mark_consent_outdated(local: &LocalStorage) {
    let mut settings: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    settings.consent_version = Some("encrypted-full-snapshot-v1".into());
    local.write("device", "client", settings).await.unwrap();
}

#[tokio::test]
async fn confirmed_delete_does_not_require_upgraded_consent_and_reconciles_its_own_receipt() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    let created = fixture.create(true).await.unwrap();
    let expected_vault = created.vault_id.unwrap();
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    mark_consent_outdated(&local).await;
    let reopened = fixture.reopen(&server);
    assert!(reopened.status().vault_id.is_none());
    let reads = server.state.lock().unwrap().snapshot_reads;
    let generation = fixture.data.generation().unwrap();
    let reviewed = reopened.refresh_backup_metadata().await.unwrap();
    assert_eq!(reviewed.vault_id.as_deref(), Some(expected_vault.as_str()));
    assert_eq!(reviewed.remote_revision.as_deref(), Some("1"));
    assert_eq!(reviewed.has_cloud_snapshot, Some(true));
    assert_eq!(reviewed.key_state, KeyState::Locked);
    assert_eq!(reviewed.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    assert_eq!(server.state.lock().unwrap().snapshot_reads, reads);
    assert_eq!(server.state.lock().unwrap().put_attempts, 1);
    assert_eq!(fixture.data.generation().unwrap(), generation);
    let stored: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert_eq!(stored.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    let vault = reviewed.vault_id.unwrap();
    assert_eq!(
        reopened.delete_remote(vault.clone(), "1".into(), false).await.unwrap_err().message,
        "delete_confirmation_required"
    );
    assert_eq!(server.state.lock().unwrap().deletes, 0);
    assert_eq!(
        reopened.delete_remote(vault.clone(), "0".into(), true).await.unwrap_err().message,
        "revision_conflict"
    );
    assert_eq!(server.state.lock().unwrap().deletes, 0);
    let generation = fixture.data.generation().unwrap();
    server.state.lock().unwrap().drop_response = true;
    assert_eq!(
        reopened.delete_remote(vault.clone(), "1".into(), true).await.unwrap_err().message,
        "outcome_unknown"
    );
    let removed = reopened.delete_remote(vault, "1".into(), true).await.unwrap();
    assert!(!removed.enabled);
    assert_eq!(removed.has_cloud_snapshot, Some(false));
    assert_eq!(removed.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    assert!(removed.pending_operation_id.is_none());
    assert_eq!(fixture.data.generation().unwrap(), generation);
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.deletes, 1);
    assert_eq!(remote.put_attempts, 1);
}

#[tokio::test]
async fn disabled_old_consent_can_review_and_delete_backup_after_restart() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    let created = fixture.create(true).await.unwrap();
    let expected_vault = created.vault_id.unwrap();
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    mark_consent_outdated(&local).await;
    let declining = fixture.reopen(&server);
    assert!(!declining.set_enabled(false).await.unwrap().enabled);
    declining.shutdown().await;
    let disabled: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert!(!disabled.enabled);
    assert_eq!(disabled.owner_id.as_deref(), Some(OWNER));
    assert_eq!(disabled.service_origin.as_deref(), Some(server.origin.as_str()));
    assert_eq!(disabled.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    let reopened = fixture.reopen(&server);
    let reads = server.state.lock().unwrap().snapshot_reads;
    let generation = fixture.data.generation().unwrap();
    let reviewed = reopened.refresh_backup_metadata().await.unwrap();
    assert!(!reviewed.enabled);
    assert_eq!(reviewed.key_state, KeyState::Locked);
    assert_eq!(reviewed.vault_id.as_deref(), Some(expected_vault.as_str()));
    assert_eq!(reviewed.remote_revision.as_deref(), Some("1"));
    assert_eq!(reviewed.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    let stored: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert!(!stored.enabled);
    assert_eq!(stored.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    assert_eq!(fixture.data.generation().unwrap(), generation);
    {
        let remote = server.state.lock().unwrap();
        assert_eq!(remote.snapshot_reads, reads);
        assert_eq!(remote.put_attempts, 1);
        assert_eq!(remote.deletes, 0);
    }
    let removed = reopened.delete_remote(expected_vault, "1".into(), true).await.unwrap();
    assert!(!removed.enabled);
    assert_eq!(removed.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    assert_eq!(server.state.lock().unwrap().deletes, 1);
}

#[tokio::test]
async fn backup_metadata_requires_a_persisted_old_consent() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    assert_eq!(fixture.service.refresh_backup_metadata().await.unwrap_err().message, "consent_required");
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    let settings = local::ClientSettings {
        consent_version: Some("encrypted-full-snapshot-v1".into()),
        ..Default::default()
    };
    local.write("device", "client", settings).await.unwrap();
    let unbound = fixture.reopen(&server);
    assert_eq!(unbound.refresh_backup_metadata().await.unwrap_err().message, "sign_in_required");
    assert_eq!(server.state.lock().unwrap().requests, 0);
}

#[tokio::test]
async fn backup_metadata_rejects_a_changed_account_before_mutating_settings() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    mark_consent_outdated(&local).await;
    let declining = fixture.reopen(&server);
    declining.set_enabled(false).await.unwrap();
    declining.shutdown().await;
    server.state.lock().unwrap().owner = "118527".into();
    let reopened = fixture.reopen(&server);
    assert_eq!(reopened.refresh_backup_metadata().await.unwrap_err().message, "account_changed");
    let settings: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert!(!settings.enabled);
    assert_eq!(settings.owner_id.as_deref(), Some(OWNER));
    assert_eq!(settings.consent_version.as_deref(), Some("encrypted-full-snapshot-v1"));
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.put_attempts, 1);
    assert_eq!(remote.deletes, 0);
}

#[tokio::test]
async fn confirmed_delete_preserves_an_unresolved_upload_without_resubmitting_it() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    let created = fixture.create(true).await.unwrap();
    let vault = created.vault_id.unwrap();
    fixture.data.edit("pending private change");
    server.state.lock().unwrap().drop_upload_without_commit = true;
    assert_eq!(fixture.service.sync_now().await.unwrap_err().message, "outcome_unknown");
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    mark_consent_outdated(&local).await;
    let namespace =
        LocalStorage::account_namespace(&server.origin, AuthMode::Github, OWNER).unwrap();
    let pending: Value = local.read(&namespace, "pending").await.unwrap().unwrap();
    server.state.lock().unwrap().hide_receipts = true;
    let reopened = fixture.reopen(&server);
    assert_eq!(
        reopened.delete_remote(vault.clone(), "1".into(), true).await.unwrap_err().message,
        "delete_pending_operation"
    );
    assert_eq!(local.read::<Value>(&namespace, "pending").await.unwrap(), Some(pending.clone()));
    {
        let mut remote = server.state.lock().unwrap();
        assert_eq!(remote.put_attempts, 2);
        assert_eq!(remote.deletes, 0);
        remote.revision += 1;
    }
    let removed = reopened.delete_remote(vault, "2".into(), true).await.unwrap();
    assert_eq!(removed.has_cloud_snapshot, Some(false));
    let key = format!("reviewed-uncertain:{}", pending["operationId"].as_str().unwrap());
    assert_eq!(local.read::<Value>(&namespace, &key).await.unwrap(), Some(pending));
    let remote = server.state.lock().unwrap();
    assert_eq!(remote.put_attempts, 2);
    assert_eq!(remote.deletes, 1);
}

#[tokio::test]
async fn failed_or_stale_preparation_does_not_accept_the_new_disclosure() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    fixture.prepare().await;
    fixture.create(true).await.unwrap();
    fixture.service.shutdown().await;
    let local = fixture.local(&server);
    let mut settings: local::ClientSettings =
        local.read("device", "client").await.unwrap().unwrap();
    settings.consent_version = Some("encrypted-full-snapshot-v1".into());
    local.write("device", "client", settings).await.unwrap();
    let reopened = fixture.reopen(&server);
    let requests = server.state.lock().unwrap().requests;
    let scope = ConsentScope {
        service_origin: "https://changed.example".into(),
        account_id: Some(OWNER.into()),
        vault_id: None,
    };
    assert_eq!(
        reopened
            .prepare_enable_scoped(CONSENT_VERSION.into(), Some(scope))
            .await
            .unwrap_err()
            .message,
        "account_changed"
    );
    assert_eq!(server.state.lock().unwrap().requests, requests);
    server.state.lock().unwrap().drop_metadata_response = true;
    assert!(reopened
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .is_err());
    let declined: local::ClientSettings = local.read("device", "client").await.unwrap().unwrap();
    assert_eq!(
        declined.consent_version.as_deref(),
        Some("encrypted-full-snapshot-v1")
    );
    assert_eq!(
        reopened.status().consent_version.as_deref(),
        Some("encrypted-full-snapshot-v1")
    );
    reopened.shutdown().await;
}

#[tokio::test]
async fn cancellation_during_metadata_check_leaves_disclosure_unaccepted() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    let arrived = Arc::new(tokio::sync::Notify::new());
    let allow = Arc::new(tokio::sync::Notify::new());
    server.state.lock().unwrap().delay_metadata = Some((arrived.clone(), allow.clone()));
    let service = fixture.service.clone();
    let preparing =
        tokio::spawn(async move { service.prepare_enable(CONSENT_VERSION.into()).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), arrived.notified())
        .await
        .unwrap();
    let task = fixture.service.status().task_id.unwrap();
    fixture.service.cancel(&task).unwrap();
    allow.notify_one();
    assert_eq!(preparing.await.unwrap().unwrap_err().message, "cancelled");
    let settings: local::ClientSettings = fixture
        .local(&server)
        .read("device", "client")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settings.consent_version, None);
    assert!(!settings.enabled);
    assert!(server.state.lock().unwrap().puts.is_empty());
}

#[tokio::test]
async fn create_requires_valid_confirmation_and_a_committed_remote_backup_to_enable() {
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    let before = server.state.lock().unwrap().requests;
    assert_eq!(
        fixture.create(true).await.unwrap_err().message,
        "consent_required"
    );
    assert_eq!(server.state.lock().unwrap().requests, before);
    fixture.prepare().await;
    let requests = server.state.lock().unwrap().requests;
    assert!(fixture
        .service
        .create(
            PASSWORD.into(),
            "FixtureWrong2!".into(),
            true,
            CONSENT_VERSION.into(),
            "0".into()
        )
        .await
        .is_err());
    assert_eq!(server.state.lock().unwrap().requests, requests);
    assert!(!fixture.service.status().enabled);
    server.state.lock().unwrap().reject_upload = true;
    assert!(fixture.create(true).await.is_err());
    assert!(!fixture.service.status().enabled);
    assert_eq!(server.state.lock().unwrap().revision, 0);
    let created = fixture.create(true).await.unwrap();
    assert!(created.enabled);
    assert_eq!(created.remote_revision.as_deref(), Some("1"));
}

#[tokio::test]
async fn public_verified_account_facade_does_not_enable_or_authenticate_full_sync() {
    use crate::domains::MarketplaceApi;
    let server = Server::start().await;
    let fixture = Fixture::new(&server).await;
    let account = fixture.marketplace.verified_sync_account().await.unwrap();
    assert_eq!(account.github_id(), OWNER);
    assert_eq!(
        serde_json::to_value(&account).unwrap(),
        json!({"githubId": OWNER})
    );
    assert!(!fixture.service.status().enabled);
    {
        let state = server.state.lock().unwrap();
        assert_eq!(
            state.requests, 1,
            "only the real account /user authority was contacted"
        );
        assert_eq!(state.github_auth_requests, 0);
        assert_eq!(state.token_auth_requests, 0);
        assert!(state.puts.is_empty());
    }
    server.state.lock().unwrap().owner = "999".into();
    assert_eq!(
        fixture
            .marketplace
            .verified_sync_account()
            .await
            .unwrap()
            .github_id(),
        "999"
    );
    assert_eq!(account.github_id(), OWNER);
    fixture.marketplace.logout().await.unwrap();
    let requests = server.state.lock().unwrap().requests;
    assert!(fixture.marketplace.verified_sync_account().await.is_err());
    assert_eq!(server.state.lock().unwrap().requests, requests);
}

mod external;
