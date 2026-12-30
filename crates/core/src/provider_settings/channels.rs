//! Channel snapshots, ordering, fallback consent and provider checks.
use super::*;
use crate::{shared_types::BackupChannel, ProviderRequest, UserPreferences};
use std::time::Instant;

pub struct Channel {
    pub value: ChannelSummary,
    pub model: String,
}

#[derive(Default)]
pub struct ChannelDirectory {
    pub asr: Vec<Channel>,
    pub llm: Vec<Channel>,
}

impl ChannelDirectory {
    pub fn active_id(&self, kind: Kind) -> Option<&str> {
        crate::credentials::first_enabled_channel(self.rows(kind).iter().map(|row| &row.value))
            .map(|channel| channel.id.as_str())
    }

    fn rows_mut(&mut self, kind: Kind) -> &mut Vec<Channel> {
        if kind == Kind::Llm {
            &mut self.llm
        } else {
            &mut self.asr
        }
    }

    pub fn rows(&self, kind: Kind) -> &[Channel] {
        if kind == Kind::Llm {
            &self.llm
        } else {
            &self.asr
        }
    }

    pub fn remove(&mut self, kind: Kind, id: &str) {
        self.rows_mut(kind).retain(|row| row.value.id != id);
    }

    pub fn move_channel(
        &mut self,
        platform: DesktopPlatform,
        kind: Kind,
        from: &str,
        to: &str,
    ) -> Option<Vec<String>> {
        let list = self.rows_mut(kind);
        let a = list.iter().position(|row| row.value.id == from)?;
        let b = list.iter().position(|row| row.value.id == to)?;
        if !platform.can_reorder(&list[a].value, &list[b].value) {
            return None;
        }
        let row = list.remove(a);
        list.insert(b, row);
        Some(list.iter().map(|v| v.value.id.clone()).collect())
    }

    pub fn toggle(
        &mut self,
        platform: DesktopPlatform,
        kind: Kind,
        id: &str,
        enabled: bool,
    ) -> bool {
        let Some(row) = self.rows_mut(kind).iter_mut().find(|r| r.value.id == id) else {
            return false;
        };
        if platform.retired(&row.value.provider_type) {
            return false;
        }
        row.value.enabled = enabled;
        true
    }

    pub fn backups(
        &self,
        platform: DesktopPlatform,
        kind: Kind,
        prefs: &UserPreferences,
    ) -> Vec<(usize, &ChannelSummary, bool)> {
        let rows = self.rows(kind);
        let Some(primary) =
            crate::credentials::first_enabled_channel(rows.iter().map(|row| &row.value))
        else {
            return vec![];
        };
        let eligible = |row: &ChannelSummary| {
            row.enabled
                && !platform.retired(&row.provider_type)
                && descriptor(provider(kind), &row.provider_type).is_some_and(|_| match kind {
                    Kind::Asr => crate::channel_failover::backup_capable_asr(&row.provider_type),
                    Kind::Llm => crate::channel_failover::backup_capable_llm(&row.provider_type),
                })
        };
        if !eligible(primary) || primary.provider_type == "lmstudio" {
            return vec![];
        }
        let (_, approved) = backup_list(kind, prefs);
        rows.iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let item = &row.value;
                if primary.id == item.id || !eligible(item) {
                    return None;
                }
                let selected = approved
                    .iter()
                    .any(|v| v.id == item.id && v.provider_type == item.provider_type);
                Some((index, item, selected))
            })
            .collect()
    }
}

fn backup_list(kind: Kind, prefs: &UserPreferences) -> (&'static str, &[BackupChannel]) {
    match kind {
        Kind::Asr => ("/asrFailoverChannels", &prefs.asr_failover_channels),
        Kind::Llm => ("/llmFailoverChannels", &prefs.llm_failover_channels),
    }
}

pub fn backup_change(
    prefs: &UserPreferences,
    kind: Kind,
    entry: BackupChannel,
    enabled: bool,
) -> (&'static str, serde_json::Value) {
    let (key, approved) = backup_list(kind, prefs);
    let mut next = approved.to_vec();
    next.retain(|v| v.id != entry.id);
    if enabled {
        next.push(entry);
    }
    (key, serde_json::json!(next))
}

impl DesktopPlatform {
    pub fn can_reorder(self, a: &ChannelSummary, b: &ChannelSummary) -> bool {
        a.id != b.id
            && a.enabled == b.enabled
            && !self.retired(&a.provider_type)
            && !self.retired(&b.provider_type)
    }
}

pub use openless_domain::channel::channel_matches;

#[derive(Debug)]
pub enum ChannelCheck {
    Changed,
    Passed,
    Failed {
        code: String,
        error: Option<BackendError>,
    },
}

impl ProviderScope {
    fn request(&self, thinking_enabled: bool) -> ProviderRequest {
        ProviderRequest {
            kind: self.provider_kind(),
            channel_id: self.id().map(str::to_owned),
            thinking_enabled,
        }
    }
}

impl OpenLessBackend {
    pub async fn channel_directory(&self) -> Result<ChannelDirectory, BackendError> {
        let (llm, asr) = tokio::try_join!(
            self.channels_with_models(Kind::Llm),
            self.channels_with_models(Kind::Asr)
        )?;
        Ok(ChannelDirectory { llm, asr })
    }

    async fn channels_with_models(&self, kind: Kind) -> Result<Vec<Channel>, BackendError> {
        let rows = self.list_channels(kind).await?;
        let account = if kind == Kind::Asr {
            crate::credentials::ASR_MODEL_ACCOUNT
        } else {
            crate::credentials::LLM_MODEL_ACCOUNT
        };
        let mut result = Vec::with_capacity(rows.len());
        for value in rows {
            let model = read(self, Some(&value.id), account)
                .await
                .ok()
                .flatten()
                .map(SecretValue::into_exposed)
                .unwrap_or_default();
            result.push(Channel { value, model })
        }
        Ok(result)
    }

    pub async fn check_channel(
        &self,
        kind: Kind,
        target: ChannelSummary,
        thinking_enabled: bool,
    ) -> Result<ChannelCheck, BackendError> {
        let binding = credentials::ProviderBinding::from(&target);
        if !self
            .list_channels(kind)
            .await?
            .iter()
            .any(|row| binding.matches(row))
        {
            return Ok(ChannelCheck::Changed);
        }
        let channel = target.id;
        let provider_id = target.provider_type;
        let request = ProviderRequest {
            kind: provider(kind),
            channel_id: Some(channel.clone()),
            thinking_enabled,
        };
        let started = Instant::now();
        let result = if kind == Kind::Asr && local(&provider_id) {
            self.services()
                .local_asr
                .test_channel(channel.clone())
                .await
                .map(|_| true)
        } else {
            self.services()
                .provider
                .validate(request)
                .await
                .map(|value| value.ok)
        };
        let elapsed = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
        let (ok, code, failure) = match result {
            Ok(true) => (true, None, None),
            Ok(false) => (false, Some("validateFailed".to_owned()), None),
            Err(error) => (false, Some(channel_test_error_code(&error)), Some(error)),
        };
        if !self
            .record_matching_channel_test(kind, binding, ok, ok.then_some(elapsed), code.clone())
            .await?
        {
            return Ok(ChannelCheck::Changed);
        }
        Ok(match code {
            None => ChannelCheck::Passed,
            Some(code) => ChannelCheck::Failed {
                code,
                error: failure,
            },
        })
    }

    pub async fn provider_models(
        &self,
        scope: &ProviderScope,
        thinking_enabled: bool,
    ) -> Result<Vec<String>, BackendError> {
        if scope.provider_id() == crate::siwc::PROVIDER_ID {
            let id = scope
                .id()
                .ok_or_else(|| crate::siwc::error("channel_missing").into_backend())?;
            let result = self
                .siwc_for_channel(id)
                .await?
                .list_models(id)
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
            return Ok(result.into_iter().map(|item| item.slug).collect());
        }
        Ok(self
            .services()
            .provider
            .list_models(scope.request(thinking_enabled))
            .await?
            .models)
    }

    pub async fn validate_provider_settings(
        &self,
        scope: &ProviderScope,
        thinking_enabled: bool,
    ) -> Result<(), BackendError> {
        let check = self
            .services()
            .provider
            .validate(scope.request(thinking_enabled))
            .await?;
        if !check.ok {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "Validation failed",
            ));
        }
        Ok(())
    }
}

/// Persistable, privacy-safe code describing a provider check or runtime error.
pub fn split_channel_error_code(code: &str) -> (&str, Option<u16>) {
    match code.split_once(':') {
        Some((reason, status)) => (
            reason,
            status
                .parse::<u16>()
                .ok()
                .filter(|value| (100..600).contains(value)),
        ),
        None => (code, None),
    }
}

pub fn channel_test_error_code(error: &BackendError) -> String {
    let status = error.http_status();
    if let Some(reason) = error.provider_reason() {
        if let Some(status) = status.filter(|_| http_status_relevant(reason)) {
            return format!("{reason}:{status}");
        }
        return reason.to_owned();
    }
    let message = error.message.as_str();
    let lower = message.to_ascii_lowercase();
    if message.ends_with("API key is not configured") || lower.contains("missing credentials") {
        "api_key_missing".to_owned()
    } else if message.ends_with("model is not configured") {
        "model_missing".to_owned()
    } else if message.ends_with("endpoint is not configured") {
        "endpoint_missing".to_owned()
    } else if lower.contains("endpoint is invalid") || lower.contains("invalid url") {
        "endpoint_invalid".to_owned()
    } else if message.ends_with("channel is not configured") {
        "channel_not_configured".to_owned()
    } else if error.code == BackendErrorCode::Unsupported {
        "unsupported".to_owned()
    } else if lower.contains("timeout") || lower.contains("timed out") {
        "timeout".to_owned()
    } else if lower.contains("network") || lower.contains("connect") || lower.contains("dns") {
        "network".to_owned()
    } else if lower.contains("too large") {
        "response_too_large".to_owned()
    } else if lower.contains("invalid json")
        || lower.contains("missing data")
        || lower.contains("missing models")
    {
        "invalid_response".to_owned()
    } else {
        "validation_failed".to_owned()
    }
}

fn http_status_relevant(reason: &str) -> bool {
    matches!(
        reason,
        "auth_failed"
            | "quota_exhausted"
            | "model_invalid"
            | "rate_limited"
            | "context_too_large"
            | "endpoint_not_found"
            | "bad_request"
            | "server_error"
            | "timeout"
            | "validation_failed"
    )
}
