use super::*;
use openless_providers_contract::*;
use std::collections::BTreeMap;
const LIMIT: usize = 8 * 1024 * 1024;
// Keep an immutable protected copy of every original segment. A single native
// item may have a strict size limit, so do not join chunks for this copy.
async fn preserve(store: &Storage, account: &str, raw: &[u8]) -> Import<()> {
    let key = ItemKey {
        namespace: format!("{}.migration.v1", store.identity),
        account: account.into(),
    };
    match store.items.read(key.clone()).await {
        Ok(_) => Ok(()),
        Err(CredentialError::Missing) => store
            .items
            .write(key, ProtectedValue(raw.into()))
            .await
            .map_err(credential_error),
        Err(e) => Err(credential_error(e)),
    }
}
async fn read(store: &Storage, account: &str) -> Import<Option<Box<[u8]>>> {
    let key = ItemKey {
        namespace: store.identity.clone(),
        account: account.into(),
    };
    match store.items.read(key).await {
        Ok(value) if value.0.len() <= LIMIT => {
            preserve(store, account, &value.0).await?;
            Ok(Some(value.0))
        }
        Ok(_) => Err(SourceUnreadable),
        Err(CredentialError::Missing) => Ok(None),
        Err(e) => Err(credential_error(e)),
    }
}
async fn envelope(store: &Storage) -> Import<Value> {
    let bytes = if let Some(b) = read(store, "credentials.v2").await? {
        b
    } else if let Some(b) = read(store, "credentials.v1").await? {
        b
    } else if let Some(b) = source::file(&store.legacy.join("credentials.json"))? {
        preserve(store, "credentials.json", &b).await?;
        b.into()
    } else {
        return Ok(json!({}));
    };
    let mut root: Value = serde_json::from_slice(&bytes).map_err(|_| SourceUnreadable)?;
    if let Some(storage) = root.get("openless_credentials_storage") {
        if storage != "chunked" || root["version"] != 1 {
            return Err(UnsupportedVersion);
        }
        let count = root["chunks"]
            .as_u64()
            .filter(|n| (1..=4096).contains(n))
            .ok_or(SourceUnreadable)?;
        let prefix = match root.get("generation") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(g))
                if !g.is_empty()
                    && g.len() <= 128
                    && g.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) =>
            {
                format!("{g}.")
            }
            _ => return Err(SourceUnreadable),
        };
        let mut bytes = vec![];
        for index in 0..count {
            let chunk = read(store, &format!("credentials.v1.chunk.{prefix}{index}"))
                .await?
                .ok_or(SourceUnreadable)?;
            if bytes.len() + chunk.len() > LIMIT {
                return Err(SourceUnreadable);
            }
            bytes.extend_from_slice(&chunk);
        }
        root = serde_json::from_slice(&bytes).map_err(|_| SourceUnreadable)?;
    }
    if root["version"].as_u64().is_some_and(|v| v > 2) {
        return Err(UnsupportedVersion);
    }
    if !root.is_object()
        || ["providers", "omni", "marketplace"]
            .iter()
            .any(|k| root.get(k).is_some_and(|v| !v.is_object()))
    {
        return Err(SourceUnreadable);
    }
    Ok(root)
}
async fn adopt(
    store: &Storage,
    src: &mut Legacy,
    p: SecretPurpose,
    v: Box<[u8]>,
) -> Import<CredentialRef> {
    let result = (store.adopt)(p, ProtectedInput(v))
        .await
        .map_err(credential_error)?;
    src.count(Credentials, matches!(result, AdoptionOutcome::Adopted(_)));
    match result {
        AdoptionOutcome::Adopted(r) | AdoptionOutcome::PreservedExisting(r) => Ok(r),
        AdoptionOutcome::MissingSource => Err(SourceUnreadable),
    }
}
fn secret(v: &Value) -> Option<Box<[u8]>> {
    if let Some(key) = text(v, "apiKey").or_else(|| text(v, "volcengineApiKey")) {
        return Some(key.into_bytes().into());
    }
    let keys = [
        "appKey",
        "accessKey",
        "resourceId",
        "xfyunAppId",
        "xfyunApiKey",
        "tencentCloudAppId",
        "tencentCloudSecretId",
        "tencentCloudSecretKey",
    ]
    .into_iter()
    .filter_map(|key| Some((key, text(v, key)?)))
    .collect::<BTreeMap<_, _>>();
    if keys.is_empty() {
        None
    } else {
        Some(serde_json::to_vec(&keys).ok()?.into())
    }
}
async fn single_accounts(store: &Storage, v: &mut Value, prefs: &Value) -> Import<()> {
    type Accounts = (
        &'static str,
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    );
    const SOURCES: &[Accounts] = &[
        (
            "asr",
            "volcengine",
            "volcengine",
            &[
                ("api_key", "apiKey"),
                ("app_key", "appKey"),
                ("access_key", "accessKey"),
                ("resource_id", "resourceId"),
                ("service", "volcengineService"),
                ("auth_mode", "authMode"),
            ],
        ),
        (
            "asr",
            "xfyun",
            "xfyun",
            &[("app_id", "xfyunAppId"), ("api_key", "xfyunApiKey")],
        ),
        (
            "asr",
            "tencent-cloud",
            "tencent_cloud",
            &[
                ("app_id", "tencentCloudAppId"),
                ("secret_id", "tencentCloudSecretId"),
                ("secret_key", "tencentCloudSecretKey"),
            ],
        ),
        (
            "llm",
            "ark",
            "ark",
            &[
                ("api_key", "apiKey"),
                ("endpoint", "baseURL"),
                ("model_id", "model"),
            ],
        ),
        (
            "asr",
            "custom",
            "asr",
            &[
                ("api_key", "apiKey"),
                ("endpoint", "baseURL"),
                ("model", "model"),
                ("vocabulary_id", "vocabularyId"),
                ("advanced_config", "advancedConfig"),
            ],
        ),
        (
            "omni",
            "custom",
            "omni",
            &[
                ("api_key", "apiKey"),
                ("endpoint", "baseURL"),
                ("model", "model"),
            ],
        ),
    ];
    for &(kind, id, prefix, keys) in SOURCES {
        let mut entry = json!({});
        for &(legacy, key) in keys {
            if let Some(raw) = read(store, &format!("{prefix}.{legacy}")).await? {
                entry[key] = json!(std::str::from_utf8(&raw).map_err(|_| SourceUnreadable)?);
            }
        }
        if entry != json!({}) {
            let name = if prefix == "asr" {
                text(prefs, "activeAsrProvider").unwrap_or_else(|| id.into())
            } else {
                id.into()
            };
            if kind == "omni" {
                v["omni"]["providers"][name] = entry
            } else {
                if v["providers"][kind][&name].is_null() {
                    v["providers"][kind][name] = entry
                } else {
                    v["providers"][kind][id] = entry
                }
            }
        }
    }
    Ok(())
}
pub(super) async fn load(
    store: &Storage,
    src: &mut Legacy,
) -> Import<Option<ProviderConfiguration>> {
    let prefs = src.preferences();
    let mut root = envelope(store).await?;
    if root == json!({}) {
        single_accounts(store, &mut root, &prefs).await?
    }
    let mut channels = vec![];
    for (kind, role, active_field) in [
        ("asr", ProviderRole::Asr, "activeAsrProvider"),
        ("llm", ProviderRole::LanguageModel, "activeLlmProvider"),
        ("omni", ProviderRole::Omni, "activeOmniProvider"),
    ] {
        let (group, active) = if kind == "omni" {
            (&root["omni"]["providers"], text(&root["omni"], "active"))
        } else {
            (&root["providers"][kind], text(&root["active"], kind))
        };
        let active = active.or_else(|| text(&prefs, active_field));
        let mut entries = match group {
            Value::Object(m) => m.clone(),
            Value::Null => Default::default(),
            _ => return Err(SourceUnreadable),
        };
        if let Some(id) = &active {
            entries.entry(id.clone()).or_insert(json!({}));
        }
        let mut ordered = entries.into_iter().collect::<Vec<_>>();
        ordered.sort_by_key(|(key, v)| {
            (
                v["order"].as_u64().unwrap_or(u64::MAX),
                Some(key) != active.as_ref(),
            )
        });
        for (index, (name, v)) in ordered.into_iter().enumerate() {
            if !v.is_object() || name.trim().is_empty() {
                src.count(Channels, false);
                continue;
            }
            let id = ChannelId(stable(kind, &name));
            let service = text(&v, "providerType").unwrap_or_else(|| name.clone());
            let model = text(&v, "model");
            let target = if role == ProviderRole::Asr
                && (service.starts_with("local-qwen3")
                    || matches!(
                        service.as_str(),
                        "sherpa-onnx"
                            | "sherpa-onnx-local"
                            | "foundry-local"
                            | "foundry-local-whisper"
                            | "apple-speech"
                            | "local-asr"
                            | "local-whisper"
                            | "qwen3-asr-local"
                    )) {
                ChannelTarget::LocalAsr {
                    model: LocalModelId(
                        model
                            .or_else(|| text(&prefs, "localAsrActiveModel"))
                            .unwrap_or(service),
                    ),
                }
            } else {
                let credential = match secret(&v) {
                    Some(bytes) => {
                        Some(adopt(store, src, SecretPurpose::Provider(id), bytes).await?)
                    }
                    None => None,
                };
                let endpoint = text(&v, "baseURL").filter(|s| valid_endpoint(s, false));
                ChannelTarget::Cloud(CloudChannel {
                    service: ServiceId(service),
                    endpoint,
                    model: model.map(ProviderModelId),
                    credential,
                })
            };
            let priority = v["order"]
                .as_u64()
                .unwrap_or(index as u64)
                .try_into()
                .map_err(|_| SourceUnreadable)?;
            channels.push(Channel {
                id,
                name: text(&v, "displayName").unwrap_or(name),
                role,
                target,
                enabled: v["enabled"].as_bool().unwrap_or(true),
                priority,
            });
            src.count(Channels, true);
        }
    }
    if let Some(raw) = text(&root, "deepseek_suite") {
        let v: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({"apiKey":raw}));
        let id = ChannelId(stable("unified", "deepseek"));
        if let Some(bytes) = secret(&v) {
            let credential = Some(adopt(store, src, SecretPurpose::Provider(id), bytes).await?);
            channels.push(Channel {
                id,
                name: "DeepSeek".into(),
                role: ProviderRole::DeepSeekUnified,
                enabled: true,
                priority: 0,
                target: ChannelTarget::Cloud(CloudChannel {
                    service: ServiceId("deepseek".into()),
                    endpoint: None,
                    model: text(&v, "model").map(ProviderModelId),
                    credential,
                }),
            });
            src.count(Channels, true);
        }
    }
    if let Some(token) = text(&root["marketplace"], "githubAccessToken") {
        adopt(
            store,
            src,
            SecretPurpose::Marketplace,
            token.into_bytes().into(),
        )
        .await?;
    }
    let mut account_imported = false;
    for (key, purpose) in [
        ("sync.device_seed", SecretPurpose::SyncDevice),
        ("sync.session_token", SecretPurpose::SyncAccount),
        ("sync.dav_password", SecretPurpose::SyncAccount),
    ] {
        let embedded = text(&root["_macosLocalSyncKeys"], key);
        let secret = if let Some(value) = embedded {
            Some(value.into_bytes().into())
        } else {
            read(store, key).await?
        };
        if let Some(bytes) = secret {
            if purpose == SecretPurpose::SyncAccount {
                if account_imported {
                    src.count(Credentials, false);
                    continue;
                }
                account_imported = true;
            }
            adopt(store, src, purpose, bytes).await?;
        }
    }
    if channels.is_empty() && prefs.is_null() {
        return Ok(None);
    }
    let pipeline = match prefs["pipelineMode"].as_str() {
        Some("multimodal") => Pipeline::Multimodal,
        Some("deepseek" | "deepSeekUnified") => Pipeline::DeepSeekUnified,
        _ => Pipeline::Traditional,
    };
    Ok(Some(ProviderConfiguration {
        revision: Revision(root["metadata_revision"].as_u64().unwrap_or(1)),
        channels,
        pipeline,
        local_asr_backup: prefs["localAsrFallbackEnabled"].as_bool().unwrap_or(false),
    }))
}
