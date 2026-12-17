//! Harmony's Omni runtime addresses one credential slot per provider type. Keep
//! channel metadata separate from the Asset vault and from Core's ASR/LLM IDs.
use super::{required, Host};
use openless_core::credentials::{ChannelSummary, ChannelTestSummary};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Mutex};

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct OmniChannels {
    pub(super) channels: Vec<ChannelSummary>,
    // None inherits the legacy selection. Some("") explicitly clears it, so
    // Core's preference fallback cannot run a channel the user just disabled.
    pub(super) selected: Option<String>,
    legacy_owner: Option<String>,
}

impl OmniChannels {
    pub(super) fn list(&self, configured: Vec<String>) -> Vec<ChannelSummary> {
        let mut out = self.channels.clone();
        for id in configured {
            if !out.iter().any(|entry| entry.id == id) {
                out.push(ChannelSummary {
                    name: String::new(),
                    provider_type: id.clone(),
                    id,
                    enabled: true,
                    order: out.len() as u32,
                    last_test: None,
                });
            }
        }
        out
    }

    pub(super) fn selected<'a>(&'a self, legacy: &'a str) -> &'a str {
        self.selected.as_deref().unwrap_or(legacy)
    }

    pub(super) fn legacy_owner<'a>(&'a self, legacy: &'a str) -> &'a str {
        if !legacy.is_empty() {
            legacy
        } else {
            self.legacy_owner
                .as_deref()
                .unwrap_or_else(|| self.selected(legacy))
        }
    }

    pub(super) fn select(&mut self, legacy: &str, id: String) {
        if legacy.is_empty() && self.legacy_owner.is_none() {
            self.legacy_owner = self.selected.clone().filter(|id| !id.is_empty());
        }
        self.selected = Some(id);
    }
}

pub(super) struct OmniDirectory {
    path: PathBuf,
    gate: Mutex<()>,
}

impl OmniDirectory {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            gate: Mutex::new(()),
        }
    }

    pub(super) fn load(&self) -> Result<OmniChannels, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(OmniChannels::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, channels: &OmniChannels) -> Result<(), String> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(channels).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::rename(tmp, &self.path).map_err(|e| e.to_string())
    }

    pub(super) fn update<T>(
        &self,
        edit: impl FnOnce(&mut OmniChannels) -> Result<T, String>,
    ) -> Result<T, String> {
        let _guard = self.gate.lock().map_err(|e| e.to_string())?;
        let mut channels = self.load()?;
        let result = edit(&mut channels)?;
        self.save(&channels)?;
        Ok(result)
    }
}

// Reuse the native channel command surface, but do not pass Omni IDs to Core's
// ASR/LLM channel mutation API. The provider type itself is the slot identity.
pub(super) fn dispatch(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    let permit = if command == "list_channels" {
        None
    } else {
        host.credentials
            .begin_sync_edit()
            .map_err(|e| e.to_string())?
    };
    let result = dispatch_inner(host, command, args);
    if let Some(permit) = permit {
        permit
            .commit(openless_core::credentials::ChangeOrigin::User)
            .map_err(|e| e.to_string())?;
    }
    result
}

fn dispatch_inner(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    let credentials = &host.credentials;
    let configured = credentials
        .configured_omni_providers()
        .map_err(|e| e.to_string())?;
    if command == "list_channels" {
        return Ok(json!(credentials.omni.load()?.list(configured)));
    }
    let legacy = credentials
        .legacy_omni_selection()
        .map_err(|e| e.to_string())?;
    if command == "create_channel" {
        let provider = required(args, "providerType")?;
        if !openless_core::SHARED_OMNI_PROVIDER_TYPES.contains(&provider) {
            return Err("不支持的全模态服务商".into());
        }
        let name = args["name"].as_str().unwrap_or("").trim();
        return credentials.omni.update(|meta| {
            let channels = meta.list(configured);
            if channels.iter().any(|channel| channel.id == provider) {
                return Err("该服务商已有全模态渠道，请编辑现有渠道".into());
            }
            let channel = ChannelSummary {
                id: provider.into(),
                name: name.into(),
                provider_type: provider.into(),
                enabled: true,
                order: channels.len() as u32,
                last_test: None,
            };
            meta.channels.push(channel.clone());
            Ok(json!(channel))
        });
    }
    let id = required(args, "id")?;
    credentials.omni.update(|meta| {
        // Pull existing provider-scoped vault entries into the metadata on first edit.
        meta.channels = meta.list(configured);
        let index = meta
            .channels
            .iter()
            .position(|channel| channel.id == id)
            .ok_or("全模态渠道不存在")?;
        let channel = &mut meta.channels[index];
        match command {
            "rename_channel" => channel.name = required(args, "name")?.trim().into(),
            "set_channel_enabled" => {
                channel.enabled = args["enabled"].as_bool().ok_or("enabled required")?
            }
            "delete_channel" => {
                meta.channels.remove(index);
            }
            "record_channel_test" => {
                channel.last_test = Some(ChannelTestSummary {
                    ok: args["ok"].as_bool().ok_or("ok required")?,
                    latency_ms: serde_json::from_value(args["latencyMs"].clone())
                        .map_err(|e| e.to_string())?,
                    at: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or_default(),
                    error: args["error"].as_str().map(str::to_owned),
                });
            }
            _ => return Err("unsupported Omni channel action".into()),
        }
        if meta.selected(&legacy) == id && !meta.channels.iter().any(|c| c.id == id && c.enabled) {
            let next = meta
                .channels
                .iter()
                .find(|c| c.enabled)
                .map(|c| c.id.clone())
                .unwrap_or_default();
            meta.select(&legacy, next);
        }
        for (order, channel) in meta.channels.iter_mut().enumerate() {
            channel.order = order as u32;
        }
        Ok(())
    })?;
    if command == "delete_channel" {
        credentials
            .forget_omni_credentials(id)
            .map_err(|e| e.to_string())?;
    }
    if matches!(command, "delete_channel" | "set_channel_enabled") {
        host.runtime
            .block_on(host.backend.refresh_and_publish_credentials())
            .map_err(|e| e.to_string())?;
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_host, dispatch, voice_configuration};
    use std::sync::Arc;

    #[test]
    fn legacy_omni_slots_support_channel_actions_and_share_routing_with_ime() {
        let root = std::env::temp_dir().join(format!(
            "openless-omni-channel-actions-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let main = build_host(root.join("main"), root.join("cache"), runtime.clone()).unwrap();
        let send = |command, args| dispatch(&main, command, args).unwrap();
        send("set_active_omni_provider", json!({"provider":"gemini"}));
        send(
            "__hydrate_credential",
            json!({"account":"omni.api_key","value":"legacy-fixture"}),
        );
        send(
            "set_credential",
            json!({"account":"ark.api_key","provider":"gemini","value":"llm-fixture"}),
        );
        assert_eq!(
            send(
                "read_credential",
                json!({"account":"omni.api_key","provider":"gemini","presenceOnly":true})
            ),
            true
        );
        assert_eq!(
            send("list_channels", json!({"kind":"omni"}))[0]["id"],
            "gemini"
        );
        send(
            "rename_channel",
            json!({"kind":"omni","id":"gemini","name":"Renamed"}),
        );
        send(
            "record_channel_test",
            json!({"kind":"omni","id":"gemini","ok":true,"latencyMs":25}),
        );
        let list = send("list_channels", json!({"kind":"omni"}));
        assert_eq!(list[0]["name"], "Renamed");
        assert_eq!(list[0]["lastTest"]["ok"], true);
        assert!(!list.to_string().contains("legacy-fixture"));
        send(
            "set_credential",
            json!({"account":"omni.model","provider":"gemini","value":"test-model"}),
        );
        assert!(send("list_channels", json!({"kind":"omni"}))[0]["lastTest"].is_null());
        assert_eq!(
            send(
                "create_channel",
                json!({"kind":"omni","providerType":"openai","name":"Backup"})
            )["id"],
            "openai"
        );
        assert_eq!(
            send("get_credentials", json!({}))["activeOmniProvider"],
            "gemini"
        );
        send(
            "set_channel_enabled",
            json!({"kind":"omni","id":"gemini","enabled":false}),
        );
        assert_eq!(
            send("get_credentials", json!({}))["activeOmniProvider"],
            "openai"
        );
        assert!(dispatch(
            &main,
            "set_active_omni_provider",
            json!({"provider":"gemini"})
        )
        .is_err());
        send(
            "set_credential",
            json!({"account":"omni.endpoint","provider":"gemini","value":"invalid-endpoint"}),
        );
        let error = dispatch(
            &main,
            "validate_provider_credentials",
            json!({"kind":"omni","channelId":"gemini"}),
        )
        .unwrap_err();
        assert!(error.contains("provider endpoint is invalid"), "{error}");
        assert_eq!(
            send("get_credentials", json!({}))["activeOmniProvider"],
            "openai"
        );
        send(
            "set_channel_enabled",
            json!({"kind":"omni","id":"openai","enabled":false}),
        );
        assert_eq!(send("get_credentials", json!({}))["activeOmniProvider"], "");
        assert_eq!(send("get_credentials", json!({}))["omniConfigured"], false);
        let ime = build_host(root.join("ime"), root.join("ime-cache"), runtime).unwrap();
        voice_configuration::import(&ime, voice_configuration::export(&main).unwrap()).unwrap();
        assert_eq!(
            dispatch(&ime, "get_credentials", json!({})).unwrap()["activeOmniProvider"],
            ""
        );
        assert!(ime
            .runtime
            .block_on(
                ime.backend
                    .active_provider(openless_core::ProviderSlot::Omni)
            )
            .is_err());
        send("delete_channel", json!({"kind":"omni","id":"gemini"}));
        assert_eq!(
            send("list_channels", json!({"kind":"omni"}))
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            send(
                "read_credential",
                json!({"account":"omni.api_key","provider":"gemini","presenceOnly":true})
            ),
            false
        );
        assert_eq!(
            send(
                "read_credential",
                json!({"account":"ark.api_key","provider":"gemini","presenceOnly":true})
            ),
            true
        );
        let writes = send("__credential_writes", json!({}));
        assert!(writes
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["account"] == "omni.api_key"
                && entry["value"].is_null()
                && entry["provider"].is_null()));
        for host in [main, ime] {
            host.runtime.block_on(host.backend.shutdown()).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
