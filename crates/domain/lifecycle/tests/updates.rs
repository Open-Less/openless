use base64::{Engine, engine::general_purpose::STANDARD};
use minisign::{KeyPair, sign};
use openless_domain_lifecycle::{ReleasePolicy, UpdateChannel};
use openless_lifecycle_contract::{SignedUpdate, UpdateError, UpdateSource};
use openless_values::BoxFuture;
#[path = "support/run.rs"]
mod ready;
use openless_values::LocationId;
use serde_json::json;

const ARTIFACT: &[u8] = b"synthetic update archive";
const FILE: &str = "OpenLess-gpui-darwin-aarch64.app.tar.gz";
const URL: &str = "https://dl.aeoform.com/releases/v2.1.0/OpenLess_aarch64.app.tar.gz";

fn public_key(pair: &KeyPair) -> String {
    STANDARD.encode(pair.pk.to_box().unwrap().to_string())
}

fn manifest(pair: &KeyPair, version: &str, comment: &str) -> serde_json::Value {
    let signature = sign(Some(&pair.pk), &pair.sk, ARTIFACT, Some(comment), None).unwrap();
    json!({"version": version, "url": URL, "signature": STANDARD.encode(signature.to_string()), "notes": "What's new"})
}

struct Cached(SignedUpdate);

impl UpdateSource for Cached {
    fn latest(
        &self,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<Option<SignedUpdate>, UpdateError>> {
        assert_eq!(channel, UpdateChannel::Stable);
        Box::pin(async {
            Ok(Some(SignedUpdate {
                version: self.0.version.clone(),
                artifact: self.0.artifact,
                signature: self.0.signature.clone(),
            }))
        })
    }
}

#[test]
fn release_verifies_only_the_pinned_key_version_build_and_exact_archive() {
    let pair = KeyPair::generate_unencrypted_keypair().unwrap();
    let policy =
        ReleasePolicy::new("2.0.0", UpdateChannel::Stable, FILE, &public_key(&pair)).unwrap();
    let document = manifest(
        &pair,
        "2.1.0",
        &format!("timestamp:42\tfile:{FILE}\tversion:2.1.0"),
    );
    let candidate = policy
        .parse(document.to_string().as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!((candidate.url(), candidate.notes()), (URL, "What's new"));
    let cached = Cached(candidate.bind(LocationId(41)));
    let update = ready::run(policy.latest(&cached)).unwrap().unwrap();
    let preference = openless_lifecycle_contract::DesktopSettings::default();
    assert_eq!(
        preference.effective_update_channel("2.1.0+build-2026"),
        UpdateChannel::Stable
    );
    assert_eq!(
        preference.effective_update_channel("2.1.0-beta.2"),
        UpdateChannel::Beta
    );
    let chosen = openless_lifecycle_contract::DesktopSettings {
        update_channel: Some(UpdateChannel::Stable),
        ..preference
    };
    assert_eq!(
        chosen.effective_update_channel("2.1.0-beta.2"),
        UpdateChannel::Stable
    );
    assert_eq!(
        policy
            .for_channel(UpdateChannel::Beta)
            .verify(&update, [ARTIFACT]),
        Err(UpdateError::Incompatible)
    );
    let altered_comment = SignedUpdate {
        version: "2.2.0".into(),
        signature: String::from_utf8(update.signature.clone())
            .unwrap()
            .replace("version:2.1.0", "version:2.2.0")
            .into_bytes(),
        artifact: update.artifact,
    };
    assert_eq!(
        policy.verify(&altered_comment, [ARTIFACT]),
        Err(UpdateError::InvalidSignature)
    );
    assert_eq!(policy.verify(&update, ARTIFACT.chunks(3)), Ok(()));
    assert_eq!(
        policy.verify(&update, [b"another".as_slice()]),
        Err(UpdateError::InvalidSignature)
    );
    let another_key = KeyPair::generate_unencrypted_keypair().unwrap();
    let other = ReleasePolicy::new(
        "2.0.0",
        UpdateChannel::Stable,
        FILE,
        &public_key(&another_key),
    )
    .unwrap();
    assert_eq!(
        other.verify(&update, [ARTIFACT]),
        Err(UpdateError::InvalidSignature)
    );
    let windows = ReleasePolicy::new(
        "2.0.0",
        UpdateChannel::Stable,
        "OpenLess-gpui-windows-x86_64.exe",
        &public_key(&pair),
    )
    .unwrap();
    assert_eq!(
        windows.verify(&update, [ARTIFACT]),
        Err(UpdateError::InvalidSignature)
    );
    assert!(matches!(
        ready::run(windows.latest(&cached)),
        Err(UpdateError::InvalidSignature)
    ));
    let forged = SignedUpdate {
        version: "2.2.0".into(),
        ..update
    };
    assert_eq!(
        policy.verify(&forged, [ARTIFACT]),
        Err(UpdateError::InvalidSignature)
    );
    let rollback = SignedUpdate {
        version: "2.0.0+metadata".into(),
        ..forged
    };
    assert_eq!(
        policy.verify(&rollback, [ARTIFACT]),
        Err(UpdateError::RollbackRejected)
    );
}

#[test]
fn channels_filter_by_precedence_and_reject_untrusted_metadata_before_download() {
    let pair = KeyPair::generate_unencrypted_keypair().unwrap();
    let beta = ReleasePolicy::new(
        "2.0.0-beta.2",
        UpdateChannel::Beta,
        FILE,
        &public_key(&pair),
    )
    .unwrap();
    let stable =
        ReleasePolicy::new("2.0.0", UpdateChannel::Stable, FILE, &public_key(&pair)).unwrap();
    let mut document = manifest(
        &pair,
        "2.0.0-beta.10",
        &format!("file:{FILE}\tversion:2.0.0-beta.10"),
    );
    document["url"] = json!(
        "https://github.com/Open-Less/openless/releases/download/v2.0.0-beta.10/OpenLess_aarch64.app.tar.gz"
    );
    let bytes = document.to_string();
    let update = beta
        .parse(bytes.as_bytes())
        .unwrap()
        .unwrap()
        .bind(LocationId(9));
    assert_eq!(beta.verify(&update, [ARTIFACT]), Ok(()));
    assert!(matches!(
        stable.parse(bytes.as_bytes()),
        Err(UpdateError::Incompatible)
    ));
    for invalid in ["1.2", "2.0.0-rc.4", "2.1.0"] {
        document["version"] = json!(invalid);
        assert!(matches!(
            beta.parse(document.to_string().as_bytes()),
            Err(UpdateError::Incompatible)
        ));
    }
    document["version"] = json!("2.0.0+build.1");
    assert!(
        stable
            .parse(document.to_string().as_bytes())
            .unwrap()
            .is_none()
    );
    document["version"] = json!("2.0.0-beta.10");
    for invalid in [
        "http://dl.aeoform.com/releases/v1/app",
        "https://evil.invalid/releases/v1/app",
        "https://github.com/other/releases/download/v1/app",
        "https://dl.aeoform.com/releases/v1/%2Fapp",
        "https://user@dl.aeoform.com/releases/v1/app",
        "https://dl.aeoform.com/releases/v1/app?other",
    ] {
        document["url"] = json!(invalid);
        assert!(
            matches!(
                beta.parse(document.to_string().as_bytes()),
                Err(UpdateError::Incompatible)
            ),
            "{invalid}"
        );
    }
    document["url"] = json!(URL);
    document["signature"] = json!("invalid");
    assert!(matches!(
        beta.parse(document.to_string().as_bytes()),
        Err(UpdateError::InvalidSignature)
    ));
}

#[test]
fn duplicate_signed_fields_are_ambiguous_even_with_valid_signature() {
    let pair = KeyPair::generate_unencrypted_keypair().unwrap();
    let policy =
        ReleasePolicy::new("1.0.0", UpdateChannel::Stable, FILE, &public_key(&pair)).unwrap();
    let doc = manifest(
        &pair,
        "2.1.0",
        &format!("file:{FILE}\tversion:2.1.0\tversion:1.1.0"),
    );
    assert!(matches!(
        policy.parse(doc.to_string().as_bytes()),
        Err(UpdateError::InvalidSignature)
    ));
}
