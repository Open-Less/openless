use super::*;

impl Desktop {
    fn update_options(&mut self, change: impl FnOnce(&mut ProviderOptions)) {
        self.cloud_editor(|c| change(&mut c.advanced))
    }
    fn edit_header(&mut self, edit: impl FnOnce(&mut Vec<(String, String)>)) {
        self.change_editor(|e| {
            if let ChannelTarget::Cloud(c) = &mut e.channel.target {
                edit(&mut c.advanced.headers);
                e.credentials = Credentials::default();
                c.credential = None;
                e.models.clear();
            }
        })
    }
    fn number_option(
        &self,
        u: &Ui,
        key: &'static str,
        current: Option<u32>,
        set: fn(&mut ProviderOptions, Option<u32>),
    ) -> Control {
        u.field(
            key,
            &current.map_or_else(String::new, |v| v.to_string()),
            move |d, text| {
                if text.is_empty() {
                    d.update_options(|p| set(p, None))
                } else if let Ok(v) = text.parse() {
                    d.update_options(|p| set(p, Some(v)))
                } else {
                    d.error("settings.invalidNumber")
                }
            },
        )
    }
    pub(super) fn channel_advanced(
        &self,
        u: &Ui,
        editor: &Editor,
        cloud: &CloudChannel,
    ) -> Option<Control> {
        let options = &cloud.advanced;
        let caps = cloud.controls(editor.channel.role);
        let mut children = vec![];
        if caps.volcengine {
            children.extend([
                u.toggle(
                    "settings.providers.asrAdvancedEnableDdcLabel",
                    options.enable_ddc,
                    |d, v| d.update_options(|o| o.enable_ddc = v),
                ),
                u.toggle(
                    "settings.providers.asrAdvancedEnableNonstreamLabel",
                    options.enable_nonstream,
                    |d, v| d.update_options(|o| o.enable_nonstream = v),
                ),
            ]);
        }
        if caps.bailian {
            use BailianProtocol::*;
            let protocols = [
                (Auto, "auto"),
                (DashscopeRealtime, "dashscope-realtime"),
                (QwenRealtime, "qwen-realtime"),
                (Multimodal, "multimodal"),
                (QwenMultimodal, "qwen-multimodal"),
                (AsyncTranscription, "async-transcription"),
            ];
            children.push(
                u.picker(
                    "settings.providers.bailianProtocolLabel",
                    protocols
                        .into_iter()
                        .map(|(v, k)| {
                            (
                                v,
                                u.t(&format!("settings.providers.bailianProtocolOptions.{k}")),
                            )
                        })
                        .collect(),
                    &options.bailian_protocol,
                    |d, v| d.update_options(|o| o.bailian_protocol = v),
                ),
            );
            children.push(u.field(
                "settings.providers.bailianVocabularyIdLabel",
                options.vocabulary_id.as_deref().unwrap_or_default(),
                |d, v| d.update_options(|o| o.vocabulary_id = (!v.is_empty()).then_some(v)),
            ));
        }
        if caps.itn {
            children.push(u.picker(
                "settings.providers.asrAdvancedEnableItnLabel",
                vec![
                    (None, u.t("settings.recording.modeAuto")),
                    (Some(true), u.t("settings.channels.enabled")),
                    (Some(false), u.t("settings.channels.disabled")),
                ],
                &options.enable_itn,
                |d, v| d.update_options(|o| o.enable_itn = v),
            ));
        }
        if caps.chunking {
            children.push(u.toggle(
                "settings.providers.asrAdvancedVerboseJsonLabel",
                options.verbose_json,
                |d, v| d.update_options(|o| o.verbose_json = v),
            ));
            children.push(self.number_option(
                u,
                "settings.providers.asrAdvancedChunkLabel",
                options.chunk_ms,
                |o, v| o.chunk_ms = v,
            ));
        }
        if caps.format {
            children.push(u.picker(
                "settings.providers.requestFormatLabel",
                vec![
                    (RequestFormat::Automatic, u.t("settings.recording.modeAuto")),
                    (RequestFormat::ChatCompletions, u.t("protocol.chat")),
                    (RequestFormat::Responses, u.t("protocol.responses")),
                    (RequestFormat::Messages, u.t("protocol.messages")),
                ],
                &options.format,
                |d, v| d.update_options(|o| o.format = v),
            ));
        }
        if caps.tier {
            children.push(u.picker(
                "settings.providers.serviceTierLabel",
                vec![
                    (ServiceTier::Standard, u.t("tier.standard")),
                    (ServiceTier::Fast, u.t("tier.fast")),
                    (ServiceTier::Priority, u.t("tier.priority")),
                    (ServiceTier::Flex, u.t("tier.flex")),
                ],
                &options.tier,
                |d, v| d.update_options(|o| o.tier = v),
            ));
        }
        if caps.thinking || caps.messages {
            let mut choices = vec![
                (Thinking::Automatic, u.t("settings.recording.modeAuto")),
                (Thinking::Off, u.t("settings.providers.thinkingModeOff")),
            ];
            if caps.messages {
                let budget = if let Thinking::Budget(n) = options.thinking {
                    n
                } else {
                    0
                };
                choices.extend([
                    (
                        Thinking::Adaptive,
                        u.t("settings.providers.thinkingAdaptive"),
                    ),
                    (
                        Thinking::Budget(budget),
                        u.t("settings.providers.thinkingBudget"),
                    ),
                ]);
            } else {
                choices.extend([
                    (Thinking::Low, u.t("thinking.low")),
                    (Thinking::Medium, u.t("thinking.medium")),
                    (Thinking::High, u.t("thinking.high")),
                ])
            }
            children.push(u.picker(
                "settings.providers.thinkingModeLabel",
                choices,
                &options.thinking,
                |d, v| d.update_options(|o| o.thinking = v),
            ));
        }
        if caps.messages {
            children.push(self.number_option(
                u,
                "settings.providers.maxTokensLabel",
                options.max_tokens,
                |o, v| o.max_tokens = v,
            ));
            if let Thinking::Budget(v) = options.thinking {
                children.push(self.number_option(
                    u,
                    "settings.providers.thinkingBudgetLabel",
                    Some(v),
                    |o, v| o.thinking = Thinking::Budget(v.unwrap_or_default()),
                ))
            }
        }
        if caps.context {
            children.push(self.number_option(
                u,
                "settings.providers.contextWindowLabel",
                options.context_minutes,
                |o, v| o.context_minutes = v,
            ));
        }
        if caps.temperature {
            children.push(u.field(
                "settings.providers.temperatureLabel",
                options.temperature.as_deref().unwrap_or_default(),
                |d, v| d.update_options(|o| o.temperature = (!v.is_empty()).then_some(v)),
            ));
        }
        if caps.realtime {
            let modes = [
                (RealtimeAuthMode::Bearer, "bearer"),
                (RealtimeAuthMode::ApiKey, "apiKey"),
                (RealtimeAuthMode::Headers, "headers"),
            ];
            children.push(
                u.picker(
                    "settings.providers.realtimeOptions.authLabel",
                    modes
                        .into_iter()
                        .map(|(v, k)| (v, u.t(&format!("settings.providers.realtimeOptions.{k}"))))
                        .collect(),
                    &options.realtime.auth_mode,
                    |d, v| {
                        d.change_editor(|e| {
                            e.credentials = Default::default();
                            e.models.clear();
                            if let ChannelTarget::Cloud(cloud) = &mut e.channel.target {
                                cloud.credential = None;
                                cloud.advanced.realtime.auth_mode = v;
                            }
                        })
                    },
                ),
            );
            if caps.effort {
                use RealtimeEffort as Effort;
                let efforts = [
                    (Effort::Auto, "auto"),
                    (Effort::Omit, "omit"),
                    (Effort::None, "none"),
                    (Effort::Minimal, "minimal"),
                    (Effort::Low, "low"),
                    (Effort::Medium, "medium"),
                    (Effort::High, "high"),
                    (Effort::Xhigh, "xhigh"),
                ];
                children.push(
                    u.picker(
                        "settings.providers.realtimeOptions.effortLabel",
                        efforts
                            .into_iter()
                            .map(|(v, k)| {
                                (v, u.t(&format!("settings.providers.realtimeOptions.{k}")))
                            })
                            .collect(),
                        &options.realtime.reasoning_effort,
                        |d, v| d.update_options(|o| o.realtime.reasoning_effort = v),
                    ),
                );
                children.push(u.toggle(
                    "settings.providers.realtimeOptions.fallbackLabel",
                    options.realtime.reasoning_fallback,
                    |d, v| d.update_options(|o| o.realtime.reasoning_fallback = v),
                ));
            }
        }
        if caps.headers
            && !(caps.realtime && options.realtime.auth_mode == RealtimeAuthMode::Headers)
        {
            for (i, (key, value)) in options.headers.iter().enumerate() {
                children.push(u.row(vec![
                    u.editor(
                        ("header-key", i),
                        "settings.argumentName",
                        key,
                        Field::Single,
                        move |d, v| d.edit_header(|headers|headers[i].0=v),
                    )
                    .grow(),
                    u.editor(
                        ("header-val", i),
                        "settings.argumentValue",
                        value,
                        Field::Secret,
                        move |d, v| d.edit_header(|headers|headers[i].1=v),
                    )
                    .grow(),
                    u.icon(("remove-header", i), "common.delete", "trash", move |d| {
                        d.edit_header(|headers|{headers.remove(i);})
                    }),
                ]))
            }
            children.push(u.hint("settings.providers.publicHeadersHint"));
            children.push(u.button(
                "settings.providers.extraHeadersLabel",
                Button::Secondary,
                |d| d.edit_header(|headers| headers.push(Default::default())),
            ));
        }
        if children.is_empty() {
            return None;
        }
        Some(u.tap(
            "advanced",
            u.t("settings.channels.advanced"),
            Kind::Section {
                expanded: editor.expanded,
                children,
            },
            |d| d.editor(|e| e.expanded = !e.expanded),
        ))
    }
}
