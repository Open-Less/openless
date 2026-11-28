//! Read-only compatibility projection of the EXISTING Android encrypted vault.
//! No replacement metadata file, key reset, legacy migration or destructive recovery.
//! Writes/E2EE restore remain fail-closed until the complete old transaction is ported.
use base64::Engine;
use futures_util::future::BoxFuture;
use openless_core::{
    credentials::*, BackendError, BackendErrorCode, CredentialsStatus, UserPreferences,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

const AAD: &[u8] = b"openless-android-credentials\x002\x00com.openless.app\x00credentials.v1";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    version: u32,
    account: String,
    nonce: String,
    ciphertext: String,
}
fn failure() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "Android credential vault unavailable; data has not been modified",
    )
}
fn unsupported<T>() -> Result<T, BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "standalone Android credential mutations/restore are not ported; existing vault preserved",
    ))
}
fn read_candidate(path: &Path) -> Result<Option<Vec<u8>>, BackendError> {
    // A recovery journal is not ours to finish in this first read-only slice.
    // Never reinterpret an empty/corrupt/recovery vault as an unconfigured user.
    for pending in [
        path.with_extension("json.pending"),
        path.with_extension("legacy.tmp"),
    ] {
        match std::fs::metadata(pending) {
            Ok(_) => return unsupported(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(failure()),
        }
    }
    match std::fs::read(path) {
        Ok(bytes) if !bytes.is_empty() => Ok(Some(bytes)),
        Ok(_) => Err(failure()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(failure()),
    }
}
fn decode(
    bytes: &[u8],
    open: impl FnOnce(&[u8], &[u8]) -> Result<Vec<u8>, String>,
) -> Result<Value, BackendError> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| failure())?;
    if envelope.format != "openless-android-credentials"
        || envelope.version != 2
        || envelope.account != "credentials.v1"
    {
        return Err(failure());
    }
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(envelope.nonce)
        .map_err(|_| failure())?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(envelope.ciphertext)
        .map_err(|_| failure())?;
    if nonce.len() != 12 || ciphertext.len() < 16 {
        return Err(failure());
    }
    let mut packet = vec![12];
    packet.extend(nonce);
    packet.extend(ciphertext);
    let response = Zeroizing::new(open(&packet, AAD).map_err(|_| failure())?);
    if response.first() != Some(&0) {
        return Err(failure());
    }
    let root: Value = serde_json::from_slice(&response[1..]).map_err(|_| failure())?;
    if !root.is_object() || !matches!(root.get("version").and_then(Value::as_u64), Some(1 | 2)) {
        return Err(failure());
    }
    // Do not admit legacy disk GitHub bearer tokens into a new authorization session.
    // Legacy sanitization/Keystore migration is intentionally NOT attempted here.
    if root
        .get("marketplace")
        .is_some_and(|v| v.as_object().is_some_and(|v| !v.is_empty()))
    {
        return unsupported();
    }
    Ok(root)
}
#[derive(Clone)]
pub struct AndroidCredentials {
    path: PathBuf,
}
impl AndroidCredentials {
    pub fn new(data: &Path) -> Self {
        Self {
            path: data.join("credentials.enc.json"),
        }
    }
    fn root(&self) -> Result<Value, BackendError> {
        let Some(bytes) = read_candidate(&self.path)? else {
            return Ok(
                json!({"version":2,"active":{"asr":"volcengine","llm":"ark"},"providers":{"asr":{},"llm":{}},"omni":{"active":"custom","providers":{}}}),
            );
        };
        decode(&bytes, |packet, aad| {
            crate::context::vault("open", Some((packet, aad)))
        })
    }
    fn active(root: &Value, slot: ProviderSlot) -> String {
        match slot {
            ProviderSlot::Asr => root["active"]["asr"].as_str().unwrap_or("volcengine"),
            ProviderSlot::Llm => root["active"]["llm"].as_str().unwrap_or("ark"),
            ProviderSlot::Omni => root["omni"]["active"].as_str().unwrap_or("custom"),
        }
        .into()
    }
    fn entry<'a>(root: &'a Value, key: &CredentialKey) -> Result<&'a Value, BackendError> {
        let slot = match key.namespace {
            CredentialNamespace::Asr => ProviderSlot::Asr,
            CredentialNamespace::Llm => ProviderSlot::Llm,
            CredentialNamespace::Omni => ProviderSlot::Omni,
            _ => return unsupported(),
        };
        let active = Self::active(root, slot);
        let id = key.provider_id.as_deref().unwrap_or(&active);
        Ok(match slot {
            ProviderSlot::Asr => &root["providers"]["asr"][id],
            ProviderSlot::Llm => &root["providers"]["llm"][id],
            ProviderSlot::Omni => &root["omni"]["providers"][id],
        })
    }
    fn get(root: &Value, key: &CredentialKey) -> Result<Option<SecretValue>, BackendError> {
        let entry = Self::entry(root, key)?;
        let field = match key.account.as_str() {
            "asr.api_key" | "ark.api_key" | "omni.api_key" => "apiKey",
            "asr.endpoint" | "ark.endpoint" | "omni.endpoint" => "baseURL",
            "asr.model" | "ark.model_id" | "omni.model" => "model",
            "volcengine.app_key" => "appKey",
            "volcengine.access_key" => "accessKey",
            "volcengine.resource_id" => "resourceId",
            "volcengine.service" => "volcengineService",
            "volcengine.auth_mode" => "authMode",
            "volcengine.api_key" => "volcengineApiKey",
            "asr.vocabulary_id" => "vocabularyId",
            "asr.advanced_config" => "advancedConfig",
            "xfyun.app_id" => "xfyunAppId",
            "xfyun.api_key" => "xfyunApiKey",
            "tencent_cloud.app_id" => "tencentCloudAppId",
            "tencent_cloud.secret_id" => "tencentCloudSecretId",
            "tencent_cloud.secret_key" => "tencentCloudSecretKey",
            _ => return unsupported(),
        };
        Ok(entry[field]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(SecretValue::new))
    }
    fn channels(root: &Value, kind: ChannelKind) -> Result<Vec<ChannelSummary>, BackendError> {
        let group = match kind {
            ChannelKind::Asr => "asr",
            ChannelKind::Llm => "llm",
        };
        if !root["providers"].is_null() && !root["providers"].is_object() {
            return Err(failure());
        }
        let group_value = &root["providers"][group];
        if !group_value.is_null() && !group_value.is_object() {
            return Err(failure());
        }
        let Some(map) = group_value.as_object() else {
            return Ok(vec![]);
        };
        let mut rows = Vec::new();
        for (id, entry) in map {
            if !entry.is_object() {
                return Err(failure());
            }
            rows.push(ChannelSummary {
                id: id.clone(),
                name: entry["displayName"].as_str().unwrap_or(id).into(),
                provider_type: entry["providerType"].as_str().unwrap_or(id).into(),
                enabled: entry["enabled"].as_bool().unwrap_or(true),
                order: entry["order"]
                    .as_u64()
                    .unwrap_or(u32::MAX as u64)
                    .min(u32::MAX as u64) as u32,
                last_test: if entry["lastTest"].is_null() {
                    None
                } else {
                    Some(serde_json::from_value(entry["lastTest"].clone()).map_err(|_| failure())?)
                },
            });
        }
        rows.sort_by(|a, b| (!a.enabled, a.order, &a.id).cmp(&(!b.enabled, b.order, &b.id)));
        Ok(rows)
    }
}
impl CredentialStore for AndroidCredentials {
    fn status(
        &self,
        _prefs: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        // A partial mapping cannot truthfully report existing provider readiness.
        Box::pin(async { unsupported() })
    }
    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let this = self.clone();
        Box::pin(async move { Self::get(&this.root()?, &key) })
    }
    fn write(
        &self,
        _key: CredentialKey,
        _value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { unsupported() })
    }
    fn remove(&self, _key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { unsupported() })
    }
    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let this = self.clone();
        Box::pin(async move { Self::channels(&this.root()?, kind) })
    }
    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let this = self.clone();
        Box::pin(async move { Ok(Self::active(&this.root()?, slot)) })
    }
    fn bind_sync_gate(&self, _gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_binds_existing_aad_and_never_exposes_secrets_in_metadata() {
        let raw = json!({"version":2,"providers":{"llm":{"c":{"providerType":"openai","displayName":"Mine","apiKey":"fixture-secret","order":1}}}});
        let envelope = json!({"format":"openless-android-credentials","version":2,"account":"credentials.v1","nonce":base64::engine::general_purpose::STANDARD.encode([0;12]),"ciphertext":base64::engine::general_purpose::STANDARD.encode([1;16])});
        let parsed = decode(envelope.to_string().as_bytes(), |packet, aad| {
            assert_eq!(aad, AAD);
            assert_eq!(packet[0], 12);
            let mut response = vec![0];
            response.extend(raw.to_string().as_bytes());
            Ok(response)
        })
        .unwrap();
        let rows = AndroidCredentials::channels(&parsed, ChannelKind::Llm).unwrap();
        assert_eq!(rows[0].provider_type, "openai");
        assert!(!serde_json::to_string(&rows)
            .unwrap()
            .contains("fixture-secret"));
    }
    #[test]
    fn malformed_metadata_is_not_reported_as_empty_channels() {
        for root in [
            json!({"providers":"corrupt"}),
            json!({"providers":{"llm":[]}}),
            json!({"providers":{"llm":{"bad":false}}}),
        ] {
            assert!(AndroidCredentials::channels(&root, ChannelKind::Llm).is_err());
        }
    }
    #[test]
    fn legacy_plaintext_and_bad_crypto_fail_closed() {
        assert!(decode(b"eyJ2ZXJzaW9uIjoxfQ==", |_, _| panic!(
            "must not decrypt legacy"
        ))
        .is_err());
        let envelope = json!({"format":"openless-android-credentials","version":2,"account":"credentials.v1","nonce":base64::engine::general_purpose::STANDARD.encode([0;12]),"ciphertext":base64::engine::general_purpose::STANDARD.encode([1;16])});
        assert!(decode(envelope.to_string().as_bytes(), |_, _| Ok(vec![3])).is_err());
    }
}
