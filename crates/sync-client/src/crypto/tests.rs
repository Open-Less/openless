use super::*;
use serde_json::json;
use zeroize::Zeroizing;

fn metadata(tip: &SnapshotUpload) -> VaultMetadata {
    VaultMetadata {
        protocol_version: PROTOCOL_VERSION,
        state: VaultState::Active,
        owner_github_id: tip.owner_github_id.clone(),
        revision: tip.revision,
        vault_id: Some(tip.vault_id.clone()),
        key_id: Some(tip.key_id.clone()),
        updated_at: Some("2026-12-01T00:00:00Z".into()),
        payload_schema_version: Some(tip.payload_schema_version),
        ciphertext_bytes: tip.decoded_ciphertext().unwrap().len() as u64,
        ciphertext_sha256: Some(tip.ciphertext_sha256.clone()),
        last_operation_id: Some(tip.operation_id.clone()),
    }
}

#[test]
fn independent_vector_has_a_readable_application_payload() {
    let fixture: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../sync-protocol/interop/v2.json")).unwrap();
    let documents =
        DocumentSet::from_json_bytes(fixture["plaintext"].as_str().unwrap().as_bytes()).unwrap();
    assert_eq!(documents.schema_version, 1);
}

#[test]
fn encrypted_deltas_preserve_order_deletion_and_unchanged_large_rows_until_checkpoint() {
    let key = DerivedKey::from_secret_bytes(Zeroizing::new([19; 32]));
    let mut context = EncryptContext {
        owner_github_id: GithubId::parse("12345").unwrap(),
        vault_id: UuidV4::random().unwrap(),
        key_id: UuidV4::random().unwrap(),
        base_revision: Revision::new(0),
        operation_id: UuidV4::random().unwrap(),
        kind: UploadKind::Create,
        kdf: Kdf::fixed(Salt::random().unwrap()),
    };
    let row = |id: &str, value| LogicalDocument {
        id: id.into(),
        kind: DocumentKind::History,
        schema_version: 1,
        value,
    };
    let mut documents = DocumentSet {
        schema_version: 1,
        exported_at: "2026-12-01T00:00:00Z".into(),
        source_device: SourceDevice {
            id: "laptop".into(),
            os: "linux".into(),
            arch: "arm64".into(),
            app_version: "2".into(),
        },
        documents: vec![
            row("long", json!("x".repeat(PAD_BLOCK_BYTES))),
            row("short", json!(1)),
            row("deleted", json!(2)),
        ],
        tombstones: vec![],
    };
    let mut previous = vec![encrypt_snapshot(&documents, &context, &key).unwrap()];
    for revision in 2..=CHECKPOINT_INTERVAL {
        let parent = documents.clone();
        let tip = previous.last().unwrap();
        context.kind = UploadKind::Snapshot;
        context.base_revision = tip.revision;
        context.operation_id = UuidV4::random().unwrap();
        if revision == 2 {
            let removed = documents.documents.pop().unwrap();
            documents.tombstones.push(Tombstone {
                id: removed.id.clone(),
                kind: removed.kind,
                deleted_at: documents.exported_at.clone(),
                base_revision: tip.revision,
            });
        }
        documents.documents.reverse();
        documents
            .documents
            .iter_mut()
            .find(|d| d.id == "short")
            .unwrap()
            .value = json!(revision);
        let next = encrypt_update(&parent, tip, &documents, &context, &key).unwrap();
        let meta = metadata(&next);
        let mut chain = SnapshotChain::new(next.clone());
        if revision < CHECKPOINT_INTERVAL {
            assert_eq!(chain.next_parent(), Some(tip.revision));
            assert!(chain
                .decrypt(&meta, &context.owner_github_id, &key)
                .is_err());
            let mut wrong = tip.clone();
            wrong.key_id = UuidV4::random().unwrap();
            assert!(chain.add_parent(wrong).is_err());
            if revision == CHECKPOINT_INTERVAL - 1 {
                for row in previous.iter().rev() {
                    chain.add_parent(row.clone()).unwrap();
                }
                assert_eq!(
                    chain
                        .decrypt(&meta, &context.owner_github_id, &key)
                        .unwrap(),
                    documents
                );
            }
        } else {
            assert_eq!(chain.next_parent(), None);
            assert!(chain.add_parent(tip.clone()).is_err());
            assert_eq!(
                chain
                    .decrypt(&meta, &context.owner_github_id, &key)
                    .unwrap(),
                documents
            );
        }
        previous.push(next);
    }
    let tip = previous.last().unwrap();
    context.kind = UploadKind::PasswordChange;
    context.base_revision = tip.revision;
    context.operation_id = UuidV4::random().unwrap();
    context.key_id = UuidV4::random().unwrap();
    context.kdf = Kdf::fixed(Salt::random().unwrap());
    let rotated = DerivedKey::from_secret_bytes(Zeroizing::new([21; 32]));
    assert!(encrypt_update(&documents, tip, &documents, &context, &rotated).is_err());
    let replacement = encrypt_snapshot(&documents, &context, &rotated).unwrap();
    let meta = metadata(&replacement);
    let chain = SnapshotChain::new(replacement);
    assert!(chain.next_parent().is_none());
    assert!(chain
        .decrypt(&meta, &context.owner_github_id, &key)
        .is_err());
    assert_eq!(
        chain
            .decrypt(&meta, &context.owner_github_id, &rotated)
            .unwrap(),
        documents
    );
}
