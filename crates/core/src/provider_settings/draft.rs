//! A provider draft keeps the observed values and change set. A pending write
//! owns its validated values so subsequent edits can arrive independently.
use super::fields::value;
use super::*;
use crate::ProviderSlot;
use std::collections::BTreeSet;

// Only an unfinished LLM channel can carry a provider-owned default. An
// explicit edit permanently removes this permission, even for an empty value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContextWindow {
    Manual,
    Automatic(Option<u32>),
}

impl ContextWindow {
    fn for_created(kind: Kind, provider: &str) -> Self {
        match kind {
            Kind::Llm => Self::Automatic(llm_protocol::default_channel_context_limit(provider)),
            Kind::Asr => Self::Manual,
        }
    }

    fn reconcile(&mut self, stored: &str) {
        if let Self::Automatic(Some(previous)) = *self {
            if stored.trim() != previous.to_string() {
                *self = Self::Automatic(None);
            }
        }
    }
}

#[derive(Clone)]
pub struct ProviderTarget {
    scope: ProviderScope,
    draft: bool,
    context_window: ContextWindow,
}

impl ProviderTarget {
    pub fn existing(scope: ProviderScope) -> Self {
        Self {
            scope,
            draft: false,
            context_window: ContextWindow::Manual,
        }
    }

    pub fn omni_preference(&self) -> Option<(&'static str, String)> {
        match &self.scope {
            ProviderScope::Omni(id) => Some(("/activeOmniProvider", id.clone())),
            _ => None,
        }
    }

    pub fn channel_is_new(&self) -> Option<bool> {
        self.scope.kind().map(|_| self.draft)
    }

    pub fn created_channel(&self) -> Option<(Kind, String)> {
        match &self.scope {
            ProviderScope::Channel(kind, row) if self.draft => Some((*kind, row.id.clone())),
            _ => None,
        }
    }
}

pub enum ProviderSwitch {
    Reopen {
        target: ProviderTarget,
        failed: bool,
    },
    Failed {
        wrote_before: Option<u32>,
    },
}

type Changed = BTreeSet<&'static str>;

pub struct ProviderDraft {
    target: ProviderTarget,
    saved: ProviderFields,
    touched: bool,
    changed: Changed,
    saving: Changed,
    pub siwc: Option<crate::siwc::SiwcStatus>,
}

pub struct ProviderEdit {
    scope: ProviderScope,
    updates: Vec<(&'static str, SecretValue, SecretValue)>,
}

pub struct CommittedFields(ProviderFields);

impl ProviderDraft {
    pub fn scope(&self) -> &ProviderScope {
        &self.target.scope
    }
    pub fn target(&self) -> &ProviderTarget {
        &self.target
    }
    pub fn is_new(&self) -> bool {
        self.target.draft
    }
    pub fn untouched_channel(&self) -> Option<(Kind, String)> {
        if self.touched {
            None
        } else {
            self.target.created_channel()
        }
    }
    pub fn saving(&self) -> bool {
        !self.saving.is_empty()
    }
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty()
    }
    pub fn discard_changes(&mut self) {
        self.changed.clear();
    }
    pub fn saved_value(&self, key: &str) -> &str {
        value(&self.saved, key)
    }
    pub fn has_saved_value(&self, key: &str) -> bool {
        !self.changed.contains(key) && !self.saving() && !self.saved_value(key).trim().is_empty()
    }

    /// Keep the raw suite document private to the draft. Only the two editable
    /// fields may be bound by the host.
    pub fn inputs(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.saved
            .iter()
            .filter(|(key, _)| **key != deepseek_suite::CONFIG_ACCOUNT)
            .map(|(&key, raw)| {
                let text = if key == credentials::VOLCENGINE_AUTH_MODE_ACCOUNT
                    && raw.expose_secret().is_empty()
                    && self
                        .saved_value(credentials::VOLCENGINE_APP_KEY_ACCOUNT)
                        .is_empty()
                    && self
                        .saved_value(credentials::VOLCENGINE_ACCESS_KEY_ACCOUNT)
                        .is_empty()
                {
                    "api_key"
                } else {
                    raw.expose_secret()
                };
                (key, text)
            })
    }

    pub fn mark_change(&mut self, key: &'static str) {
        if !self.saved.contains_key(key) || key == deepseek_suite::CONFIG_ACCOUNT {
            return;
        }
        if key == llm_protocol::CONTEXT_WINDOW_ACCOUNT {
            self.target.context_window = ContextWindow::Manual;
        }
        self.touched = true;
        self.changed.insert(key);
    }

    pub fn validate(&self, fields: &ProviderFields) -> Result<(), FieldError> {
        fields::validate(self.scope(), fields).map(|_| ())
    }

    pub fn prepare_save(
        &mut self,
        fields: &ProviderFields,
    ) -> Result<Option<ProviderEdit>, FieldError> {
        if self.saving() || !self.has_changes() {
            return Ok(None);
        }
        // An omitted input must never clear a previously stored credential.
        if self.inputs().any(|(key, _)| !fields.contains_key(key)) {
            return Err(FieldError::MissingInput);
        }
        let window = fields::validate(self.scope(), fields)?;
        if self
            .changed
            .contains(credentials::VOLCENGINE_API_KEY_ACCOUNT)
            && value(fields, credentials::VOLCENGINE_AUTH_MODE_ACCOUNT) == "api_key"
        {
            self.changed
                .insert(credentials::VOLCENGINE_AUTH_MODE_ACCOUNT);
        }
        let mut updates = Vec::new();
        let mut add = |key, text: String| {
            let before = self.saved_value(key);
            if text != before {
                updates.push((key, SecretValue::new(before), SecretValue::new(text)));
            }
        };
        if self.scope() == &ProviderScope::Suite {
            let config = deepseek_suite::DeepSeekSuiteConfig {
                api_key: value(fields, "suite.key").trim().into(),
                voice: value(fields, "suite.voice").into(),
            };
            add(
                deepseek_suite::CONFIG_ACCOUNT,
                serde_json::to_string(&config).map_err(|_| FieldError::Options)?,
            );
        } else {
            for &key in &self.changed {
                let text = if key == llm_protocol::CONTEXT_WINDOW_ACCOUNT {
                    window.map(|m| m.to_string()).unwrap_or_default()
                } else {
                    value(fields, key).trim().to_owned()
                };
                add(key, text);
            }
        }
        if updates.is_empty() {
            self.changed.clear();
            return Ok(None);
        }
        self.saving = std::mem::take(&mut self.changed);
        Ok(Some(ProviderEdit {
            scope: self.scope().clone(),
            updates,
        }))
    }

    pub fn accept_save(&mut self, committed: CommittedFields) {
        let values = committed.0;
        if let (ProviderScope::Channel(_, channel), Some(name)) =
            (&mut self.target.scope, values.get("name"))
        {
            channel.name = name.expose_secret().into();
        }
        self.saved.extend(values);
        self.saving.clear();
    }

    pub fn retry_save(&mut self) {
        self.changed.append(&mut self.saving);
    }

    pub fn record_written_limit(&mut self, minutes: u32) {
        self.target.context_window = ContextWindow::Automatic(Some(minutes));
        self.saved.insert(
            llm_protocol::CONTEXT_WINDOW_ACCOUNT,
            SecretValue::new(minutes.to_string()),
        );
    }
}

impl OpenLessBackend {
    pub async fn create_provider_draft(
        &self,
        kind: Kind,
        platform: DesktopPlatform,
    ) -> Result<ProviderDraft, BackendError> {
        let preset = descriptors(provider(kind))
            .iter()
            .find(|d| platform.selectable(d.provider_type.as_str()))
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::Unsupported, "No available provider")
            })?
            .provider_type
            .as_str()
            .to_owned();
        let id = self
            .create_channel(kind, preset.clone(), String::new())
            .await?;
        let context_window = ContextWindow::for_created(kind, &preset);
        let scope = ProviderScope::Channel(
            kind,
            ChannelSummary {
                id: id.clone(),
                name: String::new(),
                provider_type: preset,
                enabled: false,
                order: 0,
                last_test: None,
            },
        );
        let result = self
            .load_provider_draft(ProviderTarget {
                scope,
                draft: true,
                context_window,
            })
            .await;
        if result.is_err() {
            let _ = self.delete_channel_if_blank(kind, id).await;
        }
        result
    }
    pub async fn load_provider_draft(
        &self,
        mut target: ProviderTarget,
    ) -> Result<ProviderDraft, BackendError> {
        let scope = &target.scope;
        let mut saved = ProviderFields::new();
        let mut siwc = None;
        if scope.provider_id() == crate::siwc::PROVIDER_ID {
            if let Some(id) = scope.id() {
                siwc = self.siwc_for_channel(id).await?.status(id).await.ok();
            }
        }
        for key in scope.keys() {
            let value = match (key, scope) {
                ("name", ProviderScope::Channel(_, channel)) => {
                    SecretValue::new(channel.name.clone())
                }
                _ => read(self, scope.id(), key)
                    .await?
                    .unwrap_or_else(|| SecretValue::new("")),
            };
            saved.insert(key, value);
        }
        if let Some(raw) = saved.get(deepseek_suite::CONFIG_ACCOUNT) {
            let config = if raw.expose_secret().is_empty() {
                Default::default()
            } else {
                deepseek_suite::DeepSeekSuiteConfig::parse(raw.expose_secret())?
            };
            saved.insert("suite.key", SecretValue::new(config.api_key));
            saved.insert("suite.voice", SecretValue::new(config.voice));
        }
        target
            .context_window
            .reconcile(value(&saved, llm_protocol::CONTEXT_WINDOW_ACCOUNT));
        Ok(ProviderDraft {
            target,
            saved,
            touched: false,
            changed: Changed::new(),
            saving: Changed::new(),
            siwc,
        })
    }

    pub async fn save_provider_edit(
        &self,
        edit: ProviderEdit,
    ) -> Result<CommittedFields, BackendError> {
        let ProviderEdit { scope, updates } = edit;
        let channel = if let ProviderScope::Channel(kind, expected) = &scope {
            let current = self
                .list_channels(*kind)
                .await?
                .into_iter()
                .find(|v| v.id == expected.id && v.provider_type == expected.provider_type);
            Some((
                *kind,
                current
                    .ok_or_else(|| BackendError::new(BackendErrorCode::Busy, "Channel changed"))?,
            ))
        } else {
            None
        };
        let mut committed = ProviderFields::new();
        // The vault supports individual writes. A retry accepts a field already
        // set to its target, but never overwrites another writer's value.
        for (key, before, desired) in updates {
            let name = channel.as_ref().filter(|_| key == "name");
            let actual = if let Some((_, record)) = name {
                SecretValue::new(record.name.clone())
            } else {
                read(self, scope.id(), key)
                    .await?
                    .unwrap_or_else(|| SecretValue::new(""))
            };
            if actual != desired {
                if actual != before {
                    return Err(BackendError::new(BackendErrorCode::Busy, "Field changed"));
                }
                if let Some((kind, record)) = name {
                    self.rename_channel(*kind, record.id.clone(), desired.expose_secret().into())
                        .await?;
                } else {
                    write(self, scope.id(), key, desired.expose_secret().into()).await?;
                }
            }
            if key == deepseek_suite::CONFIG_ACCOUNT {
                if let Ok(config) =
                    deepseek_suite::DeepSeekSuiteConfig::parse(desired.expose_secret())
                {
                    committed.insert("suite.key", SecretValue::new(config.api_key));
                    committed.insert("suite.voice", SecretValue::new(config.voice));
                }
            }
            committed.insert(key, desired);
        }
        if let ProviderScope::Channel(kind, row) = scope {
            self.invalidate_channel_test(kind, row.id).await?;
        }
        Ok(CommittedFields(committed))
    }

    pub async fn switch_provider(
        &self,
        target: ProviderTarget,
        id: String,
        default_name: String,
    ) -> ProviderSwitch {
        let ProviderTarget {
            scope,
            draft,
            mut context_window,
        } = target;
        let prev_provider = scope.provider_id().to_owned();
        let (scope, failed) = match scope {
            ProviderScope::Channel(kind, mut value) => {
                let (switched, wrote_before) = match &mut context_window {
                    ContextWindow::Automatic(limit) => {
                        let previous = *limit;
                        let result = self.switch_llm_draft_provider(&value.id, &id, limit).await;
                        (result, limit.filter(|n| Some(*n) != previous))
                    }
                    ContextWindow::Manual => (
                        self.set_channel_provider_type(kind, value.id.clone(), id.clone())
                            .await,
                        None,
                    ),
                };
                if switched.is_err() {
                    // A late cleanup failure can occur after the protocol
                    // was saved. Re-open its actual settings in that case.
                    if let Some(saved) = self
                        .list_channels(kind)
                        .await
                        .ok()
                        .and_then(|channels| channels.into_iter().find(|c| c.id == value.id))
                    {
                        return ProviderSwitch::Reopen {
                            target: ProviderTarget {
                                scope: ProviderScope::Channel(kind, saved),
                                draft,
                                context_window,
                            },
                            failed: true,
                        };
                    }
                    return ProviderSwitch::Failed { wrote_before };
                }
                value.provider_type = id;
                let mut failed = false;
                if value.name.trim().is_empty() {
                    // Give blank drafts a visible name so they survive
                    // `delete_channel_if_blank` when the user leaves.
                    if self
                        .rename_channel(kind, value.id.clone(), default_name.clone())
                        .await
                        .is_ok()
                    {
                        value.name = default_name
                    } else {
                        failed = true
                    }
                }
                let scope = ProviderScope::Channel(kind, value);
                if defaults(self, &scope, &prev_provider).await.is_err() {
                    failed = true;
                }
                (scope, failed)
            }
            ProviderScope::Omni(_) => {
                let scope = ProviderScope::Omni(id.clone());
                if id != "custom" && defaults(self, &scope, &prev_provider).await.is_err() {
                    return ProviderSwitch::Failed { wrote_before: None };
                }
                if self
                    .set_active_provider(ProviderSlot::Omni, id)
                    .await
                    .is_err()
                {
                    return ProviderSwitch::Failed { wrote_before: None };
                }
                (scope, false)
            }
            ProviderScope::Suite => return ProviderSwitch::Failed { wrote_before: None },
        };
        ProviderSwitch::Reopen {
            target: ProviderTarget {
                scope,
                draft,
                context_window,
            },
            failed,
        }
    }
}

async fn defaults(
    core: &OpenLessBackend,
    scope: &ProviderScope,
    previous_provider: &str,
) -> Result<(), BackendError> {
    let Some(descriptor) = scope.descriptor() else {
        return Ok(());
    };
    let prev = super::descriptor(scope.provider_kind(), previous_provider);
    let id = scope.id();
    let keys = scope.keys();
    let overwrite = scope.provider_id() == "orcarouter";
    for (key, value, prev_default, is_endpoint) in [
        (
            scope.endpoint_key(),
            &descriptor.default_endpoint,
            prev.and_then(|d| d.default_endpoint.as_deref()),
            true,
        ),
        (
            scope.model_key(),
            &descriptor.default_model,
            prev.and_then(|d| d.default_model.as_deref()),
            false,
        ),
    ] {
        if !keys.contains(&key) {
            continue;
        }
        let current = read(core, id, key)
            .await?
            .map(SecretValue::into_exposed)
            .unwrap_or_default();
        let should_replace =
            overwrite || should_reset_field_on_provider_switch(&current, prev_default, is_endpoint);
        if should_replace {
            if let Some(value) = value.as_ref().filter(|v| !v.is_empty()) {
                write(core, id, key, value.clone()).await?;
            } else if prev_default.is_some() && !current.trim().is_empty() {
                write(core, id, key, String::new()).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_belong_only_to_new_unedited_llm_drafts() {
        assert_eq!(
            ContextWindow::for_created(Kind::Asr, "custom"),
            ContextWindow::Manual
        );
        let mut automatic = ContextWindow::for_created(Kind::Llm, "custom");
        automatic.reconcile("0");
        assert_eq!(automatic, ContextWindow::Automatic(Some(0)));
        automatic.reconcile("15");
        assert_eq!(automatic, ContextWindow::Automatic(None));
        for explicit in ["", "0", "15"] {
            let mut manual = ContextWindow::Manual;
            manual.reconcile(explicit);
            assert_eq!(manual, ContextWindow::Manual);
        }
    }
}
