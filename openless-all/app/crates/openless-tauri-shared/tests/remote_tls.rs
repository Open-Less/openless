use openless_tauri_shared::remote_server::tls_identity::{fingerprint_sha256, load_or_create};

#[test]
fn fingerprint_uses_full_sha256() {
    assert_eq!(
        fingerprint_sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[cfg(unix)]
#[test]
fn stored_private_keys_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    load_or_create(dir.path(), &["localhost".into()]).unwrap();
    assert_eq!(
        std::fs::metadata(dir.path().join("remote-tls-identity-v1.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}
