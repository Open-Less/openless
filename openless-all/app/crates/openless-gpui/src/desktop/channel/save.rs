use super::*;

impl Editor {
    pub(super) fn build_save_request(&self, view: &Desktop, cx: &Context<Desktop>) -> Result<ChannelSaveRequest, String> {
        let mut name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() && self.kind != ProviderKind::Omni {
            name = view.t(&format!(
                "settings.providers.presets.{}",
                self.provider.label_key
            ));
        }
        let provider_type = self.provider.provider_type.as_str().to_owned();
        let mut edits: Vec<(&'static str, Option<String>)> = Vec::new();
        for field in self.fields.iter().filter(|f| self.visible(f)) {
            let value = field.input.read(cx).value().trim().to_owned();
            let previous = self.original.get(field.account);
            if previous == Some(&value) || (value.is_empty() && previous.is_none()) {
                continue;
            }
            edits.push((field.account, (!value.is_empty()).then_some(value)));
        }

        let provider_changed = provider_type != self.original_provider_type;
        let is_new = self.new;
        let original = &self.original;
        let push_if_changed =
            |edits: &mut Vec<(&'static str, Option<String>)>,
             account: &'static str,
             next: String| {
                if is_new
                    || provider_changed
                    || original.get(account).map(String::as_str) != Some(next.as_str())
                {
                    edits.push((account, Some(next)));
                }
            };

        if self.provider.auth_requirement == AuthRequirement::Volcengine {
            push_if_changed(
                &mut edits,
                "volcengine.service",
                self.volcengine_service.clone(),
            );
            push_if_changed(
                &mut edits,
                "volcengine.auth_mode",
                if self.volcengine_service == "agent_plan" {
                    "api_key".into()
                } else {
                    self.volcengine_auth_mode.clone()
                },
            );
        }

        if self.kind == ProviderKind::Llm && !self.provider.supported_request_formats.is_empty() {
            push_if_changed(
                &mut edits,
                llm_protocol::REQUEST_FORMAT_ACCOUNT,
                app_service::format_request_format(self.llm_protocol.format).into(),
            );
            if matches!(provider_type.as_str(), "ark" | "openai") {
                push_if_changed(
                    &mut edits,
                    llm_protocol::SERVICE_TIER_ACCOUNT,
                    app_service::format_service_tier(self.llm_protocol.service_tier).into(),
                );
            }
            if self.llm_protocol.format == LlmRequestFormat::Messages {
                let max_tokens = self
                    .max_tokens_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| view.t("settings.providers.llmTokenLimitInvalid"))?;
                push_if_changed(
                    &mut edits,
                    llm_protocol::MESSAGES_THINKING_ACCOUNT,
                    app_service::format_messages_thinking(self.llm_protocol.messages_thinking)
                        .into(),
                );
                push_if_changed(
                    &mut edits,
                    llm_protocol::MAX_TOKENS_ACCOUNT,
                    max_tokens.to_string(),
                );
                if self.llm_protocol.messages_thinking == MessagesThinking::Budget {
                    let budget = self
                        .thinking_budget_input
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n >= 1024 && n < max_tokens)
                        .ok_or_else(|| view.t("settings.providers.llmThinkingBudgetInvalid"))?;
                    push_if_changed(
                        &mut edits,
                        llm_protocol::THINKING_BUDGET_ACCOUNT,
                        budget.to_string(),
                    );
                }
            }
        }

        if self.kind == ProviderKind::Asr
            && matches!(
                provider_type.as_str(),
                "bailian" | "volcengine" | "openai-compatible" | "zenmux"
            )
        {
            let mut adv = self.asr_advanced;
            if provider_type == "openai-compatible" {
                let raw_chunk = self.chunk_ms_input.read(cx).value().trim().to_owned();
                adv.chunk_duration_ms = raw_chunk.parse::<u64>().ok().filter(|&n| n > 0);
            }
            let serialized = app_service::serialize_asr_advanced_config(
                self.raw_asr_advanced.as_deref(),
                (provider_type == "bailian").then_some(self.bailian_protocol.as_str()),
                (provider_type != "bailian").then_some(adv),
            );
            if self.raw_asr_advanced.as_deref().unwrap_or("") != serialized {
                edits.push((
                    ASR_ADVANCED_CONFIG_ACCOUNT,
                    (!serialized.is_empty()).then_some(serialized),
                ));
            }
        }

        if self.kind == ProviderKind::Omni
            && provider_rules::is_realtime_omni_provider(&provider_type)
        {
            if let Ok(json) = serde_json::to_string(&self.realtime_options) {
                push_if_changed(
                    &mut edits,
                    openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
                    json,
                );
            }
        }

        Ok(ChannelSaveRequest {
            kind: self.kind,
            id: self.channel_id.clone(),
            provider_type,
            original_provider_type: self.original_provider_type.clone(),
            name,
            credential_edits: edits,
        })
    }
}
