use super::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&s[n..n + 2], 16).unwrap())
        .collect()
}
#[test]
fn nfc_confirmation_preserves_spaces_and_applies_local_weak_password_policy() {
    assert!(NormalizedPassword::confirmed_new(
        SecretInput::new("云同步Cafe\u{301}-Vector2026!".into()),
        SecretInput::new("云同步Café-Vector2026!".into())
    )
    .is_ok());
    assert!(NormalizedPassword::confirmed_new(
        SecretInput::new(" Good-PasswordA9! ".into()),
        SecretInput::new("Good-PasswordA9!".into())
    )
    .is_err());
    for input in [
        "12345678",
        "Password123",
        "Password1234",
        "Abc123456789",
        "Qwerty123456",
        "Aa1Aa1Aa1Aa1",
        "P@ssw0rd12345",
    ] {
        assert!(
            NormalizedPassword::new(SecretInput::new(input.into()))
                .and_then(|v| v.validate_new())
                .is_err(),
            "weak password was accepted"
        );
    }
    assert!(NormalizedPassword::new(SecretInput::new(format!("Ab1{}", "中".repeat(126)))).is_err());
}

#[test]
fn malformed_padding_and_oversized_json_fail_without_truncation() {
    assert_eq!(
        padded_length(MAX_PLAINTEXT_JSON_BYTES).unwrap(),
        MAX_PLAINTEXT_JSON_BYTES + PAD_BLOCK_BYTES
    );
    assert!(padded_length(MAX_PLAINTEXT_JSON_BYTES + 1).is_err());
    for declared in [0u32, u32::MAX, PAD_BLOCK_BYTES as u32] {
        let mut frame = vec![0; PAD_BLOCK_BYTES];
        frame[..4].copy_from_slice(&declared.to_be_bytes());
        assert!(decode_frame(&frame).is_err());
    }
    assert!(decode_frame(&vec![0; PAD_BLOCK_BYTES - 1]).is_err());
    assert!(!format!(
        "{:?}",
        DerivedKey::from_secret_bytes(Zeroizing::new([42; 32]))
    )
    .contains("42"));
}

#[test]
fn rfc9106_section_5_3_official_argon2id_vector() {
    let params = argon2::ParamsBuilder::new()
        .m_cost(32)
        .t_cost(3)
        .p_cost(4)
        .output_len(32)
        .data(argon2::AssociatedData::new(&[4; 12]).unwrap())
        .build()
        .unwrap();
    let argon =
        Argon2::new_with_secret(&[3; 8], Algorithm::Argon2id, Version::V0x13, params).unwrap();
    let mut out = [0; 32];
    argon
        .hash_password_into(&[1; 32], &[2; 16], &mut out)
        .unwrap();
    assert_eq!(
        out.as_slice(),
        unhex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659")
    );
}

#[test]
fn local_journal_has_independent_scope_and_local_size_limit() {
    let key = DerivedKey::from_secret_bytes(Zeroizing::new([7; 32]));
    let scope = br#"["https://sync.example","123","vault","key","operation"]"#;
    let plain = vec![b'x'; MAX_LOCAL_PLAINTEXT_BYTES];
    let envelope = seal_local(&key, scope, &plain).unwrap();
    assert_eq!(
        open_local(&key, scope, &envelope).unwrap().as_slice(),
        plain.as_slice()
    );
    assert!(open_local(&key, b"different scope", &envelope).is_err());
    let mut corrupt = envelope;
    corrupt[LOCAL_ENVELOPE_MAGIC.len() + 24 + 3] ^= 1;
    assert!(open_local(&key, scope, &corrupt).is_err());
    assert!(seal_local(&key, scope, &vec![0; MAX_LOCAL_PLAINTEXT_BYTES + 1]).is_err());
    assert!(open_local(&key, scope, b"invalid").is_err());
}

fn context() -> EncryptContext {
    EncryptContext {
        owner_github_id: GithubId::parse("1090").unwrap(),
        vault_id: UuidV4::random().unwrap(),
        key_id: UuidV4::random().unwrap(),
        base_revision: Revision::new(0),
        operation_id: UuidV4::random().unwrap(),
        kind: UploadKind::Create,
        kdf: Kdf::fixed(Salt::random().unwrap()),
    }
}

#[test]
fn envelope_binds_both_signatures_owner_epoch_operation_and_content() {
    let key = DerivedKey::from_secret_bytes(Zeroizing::new([7; 32]));
    let context = context();
    let issued = seal("长提示词".as_bytes(), &context, &key, None).unwrap();
    let owner = &context.owner_github_id;
    assert_eq!(&*open(&issued, owner, &key).unwrap(), "长提示词".as_bytes());
    let again = seal(b"second", &context, &key, None).unwrap();
    assert_ne!(issued.nonce, again.nonce);
    assert_ne!(issued.kem_ciphertext, again.kem_ciphertext);
    assert!(open(&issued, &GithubId::parse("1").unwrap(), &key).is_err());
    let other = DerivedKey::from_secret_bytes(Zeroizing::new([9; 32]));
    assert!(open(&issued, owner, &other).is_err());

    let reject = |f: fn(&mut SnapshotUpload)| {
        let mut forged = issued.clone();
        f(&mut forged);
        assert!(open(&forged, owner, &key).is_err());
    };
    reject(|s| s.protocol_version = 1);
    reject(|s| s.crypto_profile = "legacy".into());
    reject(|s| s.key_id = UuidV4::random().unwrap());
    reject(|s| s.operation_id = UuidV4::random().unwrap());
    reject(|s| s.vault_id = UuidV4::random().unwrap());
    reject(|s| s.nonce = Nonce::random().unwrap());
    reject(|s| s.kdf.memory_kib = 4);
    reject(|s| s.ed25519_signature = URL_SAFE_NO_PAD.encode([0; 64]));
    reject(|s| s.ml_dsa_signature = URL_SAFE_NO_PAD.encode([0; 3309]));
    reject(|s| s.kem_ciphertext = URL_SAFE_NO_PAD.encode([0; 1120]));
    reject(|s| {
        let mut bytes = s.decoded_ciphertext().unwrap();
        bytes[40] ^= 1;
        s.ciphertext_sha256 = Sha256Digest::of(&bytes);
        s.ciphertext = URL_SAFE_NO_PAD.encode(bytes);
    });
    let wire = serde_json::to_vec(&issued).unwrap();
    let parsed = parse_wire::<SnapshotUpload>(&wire, HTTP_BODY_LIMIT).unwrap();
    assert_eq!(aad(&issued).unwrap(), aad(&parsed).unwrap());
    assert!(!format!("{issued:?}").contains(&issued.kem_ciphertext));
}

#[test]
fn delta_requires_a_parent_and_a_bounded_revision_window() {
    let mut context = context();
    let key = DerivedKey::from_secret_bytes(Zeroizing::new([5; 32]));
    let parent = Sha256Digest::of(b"parent");
    context.kind = UploadKind::Snapshot;
    context.base_revision = Revision::new(1);
    let mut delta = seal(b"patch", &context, &key, Some(parent.clone())).unwrap();
    assert_eq!(
        &*open(&delta, &context.owner_github_id, &key).unwrap(),
        b"patch"
    );
    delta.parent_sha256 = None;
    assert!(open(&delta, &context.owner_github_id, &key).is_err());
    context.base_revision = Revision::new(7);
    assert!(seal(b"patch", &context, &key, Some(parent)).is_err());
}

#[test]
fn maximum_payload_roundtrips_without_exceeding_wire_limit() {
    let context = context();
    let key = DerivedKey::from_secret_bytes(Zeroizing::new([3; 32]));
    let input = vec![b'x'; MAX_PLAINTEXT_JSON_BYTES];
    let issued = seal(&input, &context, &key, None).unwrap();
    assert!(serde_json::to_vec(&issued).unwrap().len() <= HTTP_BODY_LIMIT);
    assert_eq!(
        open(&issued, &context.owner_github_id, &key)
            .unwrap()
            .as_slice(),
        input
    );
}

#[test]
fn opens_independently_generated_python_vector() {
    #[derive(serde::Deserialize)]
    struct Vector {
        password: String,
        plaintext: String,
        snapshot: SnapshotUpload,
    }
    let vector: Vector = serde_json::from_slice(include_bytes!("../../interop/v2.json")).unwrap();
    let snapshot = vector.snapshot;
    snapshot.validate().unwrap();
    let password = NormalizedPassword::new(SecretInput::new(vector.password)).unwrap();
    password.validate_new().unwrap();
    let root = derive_key(&password, &snapshot.kdf).unwrap();
    let opened = open(&snapshot, &snapshot.owner_github_id, &root).unwrap();
    assert_eq!(opened.as_slice(), vector.plaintext.as_bytes());
}
