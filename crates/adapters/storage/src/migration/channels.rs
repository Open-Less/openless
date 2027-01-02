use super::*;
use openless_providers_contract::*;
use std::{borrow::Cow, collections::BTreeMap, fs};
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
// Legacy set_password used UTF-16LE on Windows. Only interpret text here,
// leaving binary vault items and the protected originals byte-for-byte intact.
fn password(raw: &[u8]) -> Option<Cow<'_, str>> {
    if !raw.starts_with(&[0xff, 0xfe]) && raw.get(1) != Some(&0) {
        return std::str::from_utf8(raw).ok().map(Cow::Borrowed);
    }
    let raw = raw.strip_prefix(&[0xff, 0xfe]).unwrap_or(raw);
    let (units, trailing) = raw.as_chunks::<2>();
    if !trailing.is_empty() {
        return None;
    }
    char::decode_utf16(units.iter().copied().map(u16::from_le_bytes))
        .collect::<Result<String, _>>()
        .ok()
        .map(Cow::Owned)
}

fn document(src: &mut Legacy, bytes: &[u8]) -> Value {
    password(bytes)
        .filter(|s| s.len() <= LIMIT)
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| {
            src.malformed(Credentials);
            Value::Null
        })
}

fn credential_file(store: &Storage) -> Import<Option<Vec<u8>>> {
    let local = store.legacy.join("credentials.json");
    for path in std::iter::once(&local).chain(store.legacy_credentials.iter()) {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta)
                if meta.is_file()
                    && meta.len() <= LIMIT as u64
                    && path
                        .parent()
                        .is_some_and(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())) =>
            {
                return source::file(path);
            }
            _ => return Err(SourceUnreadable),
        }
    }
    Ok(None)
}

async fn envelope(store: &Storage, src: &mut Legacy) -> Import<Value> {
    let bytes = if let Some(b) = read(store, "credentials.v2").await? {
        b
    } else if let Some(b) = read(store, "credentials.v1").await? {
        b
    } else if let Some(b) = credential_file(store)? {
        preserve(store, "credentials.json", &b).await?;
        b.into()
    } else {
        return Ok(json!({}));
    };
    let mut root = document(src, &bytes);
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
            if bytes.len() + chunk.len() > 2 * LIMIT {
                return Err(SourceUnreadable);
            }
            bytes.extend_from_slice(&chunk);
        }
        root = document(src, &bytes);
    }
    if root["version"].as_u64().is_some_and(|v| v > 2) {
        return Err(UnsupportedVersion);
    }
    for key in ["providers", "omni", "marketplace"] {
        if root.get(key).is_some_and(|v| !v.is_object()) {
            src.malformed(Credentials);
        }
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
fn dual_key(v: &Value) -> bool {
    v["volcengineService"] != "agent_plan"
        && match v["authMode"].as_str() {
            Some("api_key") => false,
            Some("app_id_token") => true,
            _ => text(v, "appKey").is_some() && text(v, "accessKey").is_some(),
        }
}
fn secret(v: &Value) -> Option<Box<[u8]>> {
    if json_field(&v["realtimeOptions"])["authMode"] == "headers" {
        return v["extraHeaders"]
            .as_object()
            .and_then(|map| serde_json::to_vec(map).ok())
            .map(Vec::into_boxed_slice);
    }
    if !dual_key(v)
        && let Some(key) = text(v, "volcengineApiKey").or_else(|| text(v, "apiKey"))
    {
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
async fn single_accounts(
    store: &Storage,
    src: &mut Legacy,
    v: &mut Value,
    prefs: &Value,
) -> Import<()> {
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
                if let Some(field) = password(&raw) {
                    entry[key] = Value::String(field.into_owned());
                } else {
                    src.malformed(Credentials);
                }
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
    let mut root = envelope(store, src).await?;
    // Remove even malformed PINs from the extension archive.
    if let Some(pin) = src
        .docs
        .get_mut("preferences.json")
        .and_then(Value::as_object_mut)
        .and_then(|prefs| prefs.remove("remoteInputPin"))
    {
        match pin {
            Value::String(pin) if pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()) => {
                adopt(
                    store,
                    src,
                    SecretPurpose::RemotePairing,
                    pin.into_bytes().into(),
                )
                .await?;
            }
            Value::String(pin) if pin.is_empty() => {}
            Value::Null => {}
            _ => src.malformed(Credentials),
        }
    }
    let prefs = src.preferences();
    if root == json!({}) {
        single_accounts(store, src, &mut root, &prefs).await?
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
            _ => {
                src.malformed(Channels);
                continue;
            }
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
                let service = ServiceId(service);
                let credential = if service.is_oauth() {
                    // The original registration stays in the app's private account
                    // vault. This local marker is never an exportable API key.
                    Some(CredentialRef::provider_account(id))
                } else if let Some(bytes) = secret(&v) {
                    Some(adopt(store, src, SecretPurpose::Provider(id), bytes).await?)
                } else {
                    None
                };
                let endpoint = text(&v, "baseURL").filter(|s| valid_endpoint(s, false));
                ChannelTarget::Cloud(CloudChannel {
                    advanced: options(&v),
                    service,
                    endpoint,
                    model: model.map(ProviderModelId),
                    credential,
                })
            };
            let priority = v["order"]
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .unwrap_or_else(|| index.try_into().unwrap_or_default());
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
                    advanced: options(&v),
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
    // A legacy seed or token lacks the binding and metadata required by
    // current sync. Keep each in protected migration storage only.
    for key in [
        "sync.device_seed",
        "sync.session_token",
        "sync.dav_password",
    ] {
        if let Some(value) = text(&root["_macosLocalSyncKeys"], key) {
            preserve(store, key, value.as_bytes()).await?;
        } else if read(store, key).await?.is_none() {
            continue;
        }
        src.count(Credentials, false);
    }
    search(store, src, &root).await?;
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

fn json_field(value: &Value) -> Value {
    value
        .as_str()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_else(|| value.clone())
}
fn number(value: &Value) -> Option<u32> {
    value
        .as_str()
        .and_then(|s| s.trim().parse().ok())
        .or_else(|| value.as_u64().and_then(|n| n.try_into().ok()))
}
fn options(v: &Value) -> ProviderOptions {
    let config = json_field(&v["advancedConfig"]);
    let realtime = parse::<RealtimeOptions>(&json_field(&v["realtimeOptions"])).unwrap_or_default();
    let headers = if realtime.auth_mode == RealtimeAuthMode::Headers {
        Vec::new()
    } else {
        v["extraHeaders"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.to_owned())))
            .filter(|(name, value)| ProviderOptions::public_header(name, value))
            .collect()
    };
    ProviderOptions {
        volc_dual_auth: dual_key(v),
        headers,
        realtime,
        format: match v["requestFormat"].as_str() {
            Some("chat_completions" | "chatCompletions") => RequestFormat::ChatCompletions,
            Some("responses") => RequestFormat::Responses,
            Some("messages") => RequestFormat::Messages,
            _ => RequestFormat::Automatic,
        },
        thinking: match v["messagesThinking"].as_str() {
            Some("budget") => number(&v["thinkingBudget"])
                .map(Thinking::Budget)
                .unwrap_or_default(),
            Some("disabled" | "off") => Thinking::Off,
            _ => parse(&v["messagesThinking"]).unwrap_or_default(),
        },
        tier: parse(&v["serviceTier"]).unwrap_or_default(),
        max_tokens: number(&v["maxTokens"]),
        context_minutes: number(&v["polishContextWindowMinutes"]),
        temperature: text(v, "temperature")
            .or_else(|| v["temperature"].as_f64().map(|value| value.to_string())),
        vocabulary_id: text(v, "vocabularyId"),
        enable_itn: config["enableItn"].as_bool(),
        enable_nonstream: config["enableNonstream"] == true,
        enable_ddc: config["enableDdc"] == true,
        verbose_json: config["verboseJson"] == true,
        chunk_ms: number(&config["chunkDurationMs"]),
        bailian_protocol: parse(&config["bailianProtocol"]).unwrap_or_default(),
        volc_agent_plan: v["volcengineService"] == "agent_plan",
        volc_resource_id: text(v, "resourceId"),
    }
}

async fn search(store: &Storage, src: &mut Legacy, root: &Value) -> Import<()> {
    use openless_assist_contract::{SearchService, SearchSettings};
    let config = if let Some(bytes) = read(store, "web_search.config").await? {
        document(src, &bytes)
    } else {
        json_field(&root["web_search"])
    };
    if !config.is_object() {
        return Ok(());
    }
    let service = parse::<SearchService>(&config["provider"]).unwrap_or_default();
    let credential = match (service, text(&config, "apiKey")) {
        (SearchService::Tavily | SearchService::Brave | SearchService::Hybrid, Some(key)) => Some(
            adopt(
                store,
                src,
                SecretPurpose::SearchProvider,
                key.into_bytes().into(),
            )
            .await?,
        ),
        _ => None,
    };
    let endpoint = (service == SearchService::Searx)
        .then(|| text(&config, "endpoint"))
        .flatten();
    src.search = Some(SearchSettings {
        service,
        endpoint,
        credential,
    });
    Ok(())
}
