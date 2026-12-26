//! Opt-in interoperability test. No URL, database, or credential is taken from the environment.
use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{crypto::*, transport::*, types::*, Error};

struct Service {
    command: Command,
    child: Child,
    directory: PathBuf,
    origin: String,
    token: String,
}

impl Service {
    fn start(owner: &GithubId) -> Self {
        let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../services/cloud-sync/target/release")
            .join(format!(
                "openless-cloud-sync{}",
                std::env::consts::EXE_SUFFIX
            ));
        assert!(
            executable.is_file(),
            "build services/cloud-sync with cargo build --release --locked first"
        );
        let bind = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let token = UuidV4::random().unwrap().to_string();
        let directory =
            std::env::temp_dir().join(format!("openless-v2-{}", UuidV4::random().unwrap()));
        std::fs::create_dir(&directory).unwrap();
        let mut command = Command::new(executable);
        command
            .env_clear()
            .env("SYNC_BIND", bind.to_string())
            .env("SYNC_DATABASE", directory.join("test.db"))
            .env("SYNC_ALLOW_LOCAL_HTTP", "true")
            .env("SYNC_AUTH_MODE", "token")
            .env("SYNC_SELF_HOSTED_USER_ID", owner.as_str())
            .env(
                "SYNC_SELF_HOSTED_TOKEN_SHA256",
                hex::encode(Sha256::digest(token.as_bytes())),
            )
            .stdout(Stdio::null());
        let child = command.spawn().unwrap();
        Self {
            command,
            child,
            directory,
            origin: format!("http://{bind}"),
            token,
        }
    }

    async fn wait_for_listener(&mut self) {
        for _ in 0..100 {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "local sync service stopped"
            );
            if tokio::net::TcpStream::connect(self.origin.trim_start_matches("http://"))
                .await
                .is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("local sync service did not become ready")
    }

    async fn client(&mut self) -> (Transport, SyncSession) {
        self.wait_for_listener().await;
        let transport = Transport::for_test(&self.origin, "local-test")
            .await
            .unwrap();
        let session = transport.exchange_with_token(&self.token).await.unwrap();
        (transport, session)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

async fn head(client: &Transport, session: &SyncSession) -> Metadata {
    let MetadataResult::Modified(meta) = client.metadata(session, None).await.unwrap() else {
        panic!("missing unconditional metadata")
    };
    *meta
}

#[derive(Deserialize)]
struct Vector {
    snapshot: SnapshotUpload,
    password: String,
    plaintext: String,
}

#[tokio::test]
#[ignore = "requires a locally built release binary from services/cloud-sync"]
async fn two_clients_open_the_independent_vector_and_replay_deltas_across_rotation() {
    let vector: Vector =
        serde_json::from_slice(include_bytes!("../../sync-protocol/interop/v2.json")).unwrap();
    let owner = &vector.snapshot.owner_github_id;
    let mut service = Service::start(owner);
    let (a, first) = service.client().await;
    let (b, second) = service.client().await;
    let empty = head(&a, &first).await;
    let create = a
        .prepare_upload(&first, &empty, &vector.snapshot, None)
        .unwrap();
    let receipt = a.submit(&first, &create).await.unwrap();
    assert!(!receipt.replayed);
    let mut meta = head(&b, &second).await;
    let chain = b.download(&second, &meta).await.unwrap();
    let (key, mut data) = chain
        .unlock(meta.value(), owner, SecretInput::new(vector.password))
        .unwrap();
    assert_eq!(
        data,
        DocumentSet::from_json_bytes(vector.plaintext.as_bytes()).unwrap()
    );

    // The first real edit needs a checkpoint, the second should be a tiny delta.
    data.documents.push(LogicalDocument {
        kind: DocumentKind::History,
        id: "local-history".into(),
        schema_version: 1,
        value: serde_json::json!("x".repeat(PAD_BLOCK_BYTES)),
    });
    let previous = chain.into_tip();
    let mut context = EncryptContext {
        owner_github_id: owner.clone(),
        vault_id: previous.vault_id.clone(),
        key_id: previous.key_id.clone(),
        base_revision: previous.revision,
        kind: UploadKind::Snapshot,
        operation_id: UuidV4::random().unwrap(),
        kdf: previous.kdf.clone(),
    };
    let updated = encrypt_snapshot(&data, &context, &key).unwrap();
    let upload = b
        .prepare_upload(&second, &meta, &updated, Some(&previous))
        .unwrap();
    let local_record = upload.to_pending_record().unwrap();
    b.submit(&second, &upload).await.unwrap();
    // Lose connectivity after commit, then recover the same operation against the restarted store.
    service.child.kill().unwrap();
    service.child.wait().unwrap();
    assert!(matches!(
        a.metadata(&first, None).await,
        Err(Error::Transport)
    ));
    service.child = service.command.spawn().unwrap();
    service.wait_for_listener().await;
    let recovered = PreparedOperation::from_pending_record(&local_record).unwrap();
    assert!(matches!(
        a.operation(&first, &recovered).await.unwrap(),
        OperationStatus::Committed(_)
    ));
    assert!(a.submit(&first, &recovered).await.unwrap().replayed);
    let mut latest = data.clone();
    latest.source_device.id = "another-device".into();
    context.base_revision = updated.revision;
    context.operation_id = UuidV4::random().unwrap();
    let delta = encrypt_update(&data, &updated, &latest, &context, &key).unwrap();
    assert!(delta.parent_sha256.is_some());
    meta = head(&a, &first).await;
    let update = a
        .prepare_upload(&first, &meta, &delta, Some(&updated))
        .unwrap();
    a.submit(&first, &update).await.unwrap();
    assert!(matches!(
        a.download(&first, &meta).await,
        Err(Error::Api { status: 412, .. })
    ));
    let meta = head(&b, &second).await;
    let received = b.download(&second, &meta).await.unwrap();
    assert_eq!(received.decrypt(meta.value(), owner, &key).unwrap(), latest);

    context.base_revision = delta.revision;
    context.kind = UploadKind::PasswordChange;
    context.operation_id = UuidV4::random().unwrap();
    context.key_id = UuidV4::random().unwrap();
    context.kdf = Kdf::fixed(Salt::random().unwrap());
    let rotated = DerivedKey::from_secret_bytes(Zeroizing::new([37; 32]));
    let replacement = encrypt_snapshot(&latest, &context, &rotated).unwrap();
    let change = b
        .prepare_upload(&second, &meta, &replacement, Some(&delta))
        .unwrap();
    b.submit(&second, &change).await.unwrap();
    let meta = head(&a, &first).await;
    let recovered = a.download(&first, &meta).await.unwrap();
    assert!(recovered.decrypt(meta.value(), owner, &key).is_err());
    assert_eq!(
        recovered.decrypt(meta.value(), owner, &rotated).unwrap(),
        latest
    );
    let delete = a
        .prepare_delete(&first, &meta, UuidV4::random().unwrap())
        .unwrap();
    a.submit(&first, &delete).await.unwrap();
    assert_eq!(head(&b, &second).await.value().state, VaultState::Deleted);
    a.revoke_session(first).await.unwrap();
    b.revoke_session(second).await.unwrap();
}
