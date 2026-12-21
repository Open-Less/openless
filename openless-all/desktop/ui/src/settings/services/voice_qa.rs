use super::*;
use openless_core::ask::{ASK_MODEL_CONFIG_ACCOUNT, AskModelConfig};

#[derive(Default)]
pub(super) struct VoiceQaModelSetting {
    loaded: bool,
    saving: bool,
    provider_id: String,
    deepseek_configured: bool,
}

impl VoiceQaModelSetting {
    pub(super) fn set_deepseek_configured(&mut self, configured: bool) {
        self.deepseek_configured = configured;
    }
}

fn supports_ask_protocol(provider_type: &str) -> bool {
    !matches!(
        provider_type,
        openless_core::polish::CODEX_OAUTH_PROVIDER_ID | openless_core::siwc::PROVIDER_ID
    )
}

impl Workspace {
    pub(super) fn fetch_voice_qa_model(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let raw = read(&core, None, ASK_MODEL_CONFIG_ACCOUNT).await?;
                let config = match raw.as_ref() {
                    Some(secret) => AskModelConfig::parse(secret.expose_secret())?,
                    None => AskModelConfig::default(),
                };
                let ds_raw = read(&core, None, openless_core::deepseek_suite::CONFIG_ACCOUNT).await?;
                let deepseek_configured = ds_raw
                    .as_ref()
                    .and_then(|s| {
                        openless_core::deepseek_suite::DeepSeekSuiteConfig::parse(s.expose_secret())
                            .ok()
                    })
                    .is_some_and(|c| c.configured());
                Ok((config.provider_id, deepseek_configured))
            },
            |s, result, _| {
                let state = &mut s.settings.services.voice_qa;
                state.loaded = true;
                if let Ok((provider_id, deepseek_configured)) = result {
                    state.provider_id = provider_id;
                    state.deepseek_configured = deepseek_configured;
                }
            },
        );
    }

    fn save_voice_qa_model(&mut self, next_provider_id: String, cx: &mut Context<Self>) {
        if self.settings.services.voice_qa.saving
            || self.settings.services.voice_qa.provider_id == next_provider_id
        {
            return;
        }
        self.settings.services.voice_qa.saving = true;
        let payload = if next_provider_id.trim().is_empty() {
            String::new()
        } else {
            serde_json::json!({ "providerId": next_provider_id }).to_string()
        };
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                write(&core, None, ASK_MODEL_CONFIG_ACCOUNT, payload).await?;
                Ok(next_provider_id)
            },
            |s, result, cx| {
                s.settings.services.voice_qa.saving = false;
                match result {
                    Ok(provider_id) => {
                        s.settings.services.voice_qa.provider_id = provider_id;
                        s.toast(s.t("common.saved"), false, cx);
                    }
                    Err(_) => {
                        s.toast(s.t("channelEditor.saveFailed"), true, cx);
                    }
                }
            },
        );
        cx.notify();
    }

    pub(super) fn voice_qa_settings_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let p = self.p;
        let state = &self.settings.services.voice_qa;
        let ready = state.loaded && self.settings.services.loaded;
        let mut choice_ids = vec![String::new()];
        let mut options = vec![(self.t("desktop.voiceQaModelFollowActive"), state.provider_id.is_empty())];
        let mut stale_override = false;
        let disabled_tag = self.t("desktop.voiceQaModelDisabled");
        if state.deepseek_configured || state.provider_id == openless_core::deepseek_suite::CHANNEL_ID {
            let id = openless_core::deepseek_suite::CHANNEL_ID.to_string();
            let active = state.provider_id == id;
            let base = self.t("settings.providers.pipelineModeDeepseek");
            let label = if active && !state.deepseek_configured && ready {
                stale_override = true;
                SharedString::from(format!("{base} ({disabled_tag})"))
            } else {
                base
            };
            choice_ids.push(id);
            options.push((label, active));
        }
        for row in &self.settings.services.directory.llm {
            let active = state.provider_id == row.value.id;
            if !supports_ask_protocol(&row.value.provider_type) || (!row.value.enabled && !active) {
                continue;
            }
            let base = if row.value.name.trim().is_empty() {
                self.provider_label(Provider::Llm, &row.value.provider_type)
            } else {
                SharedString::from(row.value.name.clone())
            };
            let name = if row.value.enabled {
                base
            } else {
                stale_override = true;
                SharedString::from(format!("{base} ({disabled_tag})"))
            };
            choice_ids.push(row.value.id.clone());
            options.push((name, active));
        }
        let selected = match options.iter().find(|(_, active)| *active).map(|(t, _)| t.clone()) {
            Some(title) => title,
            None if !state.provider_id.is_empty() && ready => {
                stale_override = true;
                let unavailable = self.t("desktop.voiceQaModelUnavailable");
                choice_ids.push(state.provider_id.clone());
                options.push((unavailable.clone(), true));
                unavailable
            }
            None => self.t("desktop.voiceQaModelFollowActive"),
        };
        let picker = self.picker("voice-qa-dedicated-model", selected, options, cx, move |s, index, _, cx| {
            if let Some(id) = choice_ids.get(index).cloned() {
                s.save_voice_qa_model(id, cx);
            }
        });
        let card = self
            .group_card("desktop.voiceQaSettingsTitle")
            .child(paragraph(self.t("desktop.voiceQaShortcutHint"), 12., p.muted))
            .child(self.setting("desktop.voiceQaModelLabel", "desktop.voiceQaModelDesc", picker))
            .when(stale_override, |c| c.child(paragraph(self.t("desktop.voiceQaModelStaleHint"), 12., p.red)));
        Some(card)
    }
}
