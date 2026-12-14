use super::*;

impl Editor {
    pub fn render(&self, panel: Div, view: &Desktop, cx: &Context<Desktop>) -> Div {
        let s = view.scale();
        let c = view.colors;
        if self.loading {
            return panel.child(
                div()
                    .py(px(24. * s))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(view.label(view.t("common.loading"))),
            );
        }

        let current_label = view.t(&format!(
            "settings.providers.presets.{}",
            self.provider.label_key
        ));
        let ptype = self.provider.provider_type.as_str();
        let mut content = div().w_full().min_w_0().flex().flex_col().gap(px(12. * s));

        if !self.failed_accounts.is_empty() {
            content = content.child(
                div()
                    .w_full()
                    .px(px(12. * s))
                    .py(px(8. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(c.warn_soft)
                    .border_1()
                    .border_color(c.warn.opacity(0.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8. * s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5 * s))
                            .text_color(c.warn)
                            .child(view.t("settings.providers.readFailed")),
                    )
                    .child(view.ol_button(
                        "channel-retry-load",
                        view.t("common.retry"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            if let Some(mut editor) = view.channel.take() {
                                editor.start_load(view, window, cx);
                                view.channel = Some(editor);
                                cx.notify();
                            }
                        },
                    )),
            );
        }

        // Provider selector (available for both creating and changing provider on ASR/LLM channels).
        if self.kind != ProviderKind::Omni {
            let preset_options: Vec<SelectOption> = self
                .presets
                .iter()
                .map(|p| {
                    SelectOption::new(
                        p.provider_type.as_str().to_owned(),
                        view.t(&format!("settings.providers.presets.{}", p.label_key)),
                    )
                })
                .collect();
            content = content
                .child(view.label(view.t("settings.channels.providerLabel")))
                .child(view.ol_select(
                    "channel-provider-select",
                    current_label.clone(),
                    ptype.to_owned(),
                    preset_options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    |view, next_type, window, cx| {
                        let Some(editor) = view.channel.as_mut() else {
                            return;
                        };
                        if editor.provider.provider_type.as_str() == next_type {
                            return;
                        }
                        if let Some(next) = editor
                            .presets
                            .iter()
                            .find(|p| p.provider_type.as_str() == next_type)
                            .cloned()
                        {
                            editor.provider = next;
                            // Reset stale provider-specific endpoint/model values so the newly
                            // chosen provider's defaults populate cleanly (`ChannelEditor.tsx`).
                            for key in [
                                "ark.endpoint",
                                "ark.model_id",
                                "asr.endpoint",
                                "asr.model",
                                "omni.endpoint",
                                "omni.model",
                            ] {
                                editor.original.remove(key);
                            }
                            editor.llm_protocol = LlmProtocolConfig {
                                format: LlmRequestFormat::default_for(
                                    editor.provider.provider_type.as_str(),
                                ),
                                ..LlmProtocolConfig::default()
                            };
                            editor.configure(window, cx);
                            cx.notify();
                        }
                    },
                ));
            content = content
                .child(view.label(view.t("settings.channels.nameLabel")))
                .child(view.text_field(&self.name));
        } else {
            content = content.child(
                div()
                    .text_size(px(14.5 * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(current_label.clone()),
            );
        }

        // LLM Protocol fields (Request Format + Service Tier + Messages Thinking)
        if self.kind == ProviderKind::Llm && !self.provider.supported_request_formats.is_empty() {
            let mut format_track = view.segmented_track().flex_nowrap();
            for (idx, &fmt) in self.provider.supported_request_formats.iter().enumerate() {
                let label = match fmt {
                    LlmRequestFormat::ChatCompletions => "Chat Completions",
                    LlmRequestFormat::Responses => "Responses",
                    LlmRequestFormat::Messages => "Messages",
                };
                format_track = format_track.child(view.segmented_option(
                    ("llm-fmt", idx),
                    label,
                    None,
                    self.llm_protocol.format == fmt,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.llm_protocol.format = fmt;
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.requestFormatLabel")))
                .child(format_track);

            if matches!(ptype, "ark" | "openai") {
                let fast = self.llm_protocol.service_tier == LlmServiceTier::Fast;
                let tier_label = if ptype == "openai" {
                    view.t("settings.providers.openaiServiceTierLabel")
                } else {
                    view.t("settings.providers.serviceTierLabel")
                };
                content = content.child(
                    view.row()
                        .justify_between()
                        .py(px(2. * s))
                        .child(view.label(tier_label))
                        .child(view.ol_switch(
                            "llm-service-tier",
                            fast,
                            false,
                            view.pending,
                            cx,
                            |view, next, _, cx| {
                                if let Some(editor) = view.channel.as_mut() {
                                    editor.llm_protocol.service_tier = if next {
                                        LlmServiceTier::Fast
                                    } else {
                                        LlmServiceTier::Off
                                    };
                                    cx.notify();
                                }
                            },
                        )),
                );
            }

            if self.llm_protocol.format == LlmRequestFormat::Messages {
                let mut think_track = view.segmented_track().flex_nowrap();
                for (idx, (mode, key)) in [
                    (MessagesThinking::Adaptive, "settings.providers.thinkingAdaptive"),
                    (MessagesThinking::Budget, "settings.providers.thinkingBudget"),
                ]
                .into_iter()
                .enumerate()
                {
                    think_track = think_track.child(view.segmented_option(
                        ("msg-think", idx),
                        view.t(key),
                        None,
                        self.llm_protocol.messages_thinking == mode,
                        true,
                        cx,
                        move |view, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.llm_protocol.messages_thinking = mode;
                                cx.notify();
                            }
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.messagesThinkingLabel")))
                    .child(think_track)
                    .child(
                        view.row()
                            .gap(px(10. * s))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4. * s))
                                    .child(view.label(view.t("settings.providers.maxTokensLabel")))
                                    .child(view.text_field(&self.max_tokens_input).mono()),
                            )
                            .when(
                                self.llm_protocol.messages_thinking == MessagesThinking::Budget,
                                |row| {
                                    row.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4. * s))
                                            .child(view.label(
                                                view.t("settings.providers.thinkingBudgetLabel"),
                                            ))
                                            .child(
                                                view.text_field(&self.thinking_budget_input).mono(),
                                            ),
                                    )
                                },
                            ),
                    );
            }
        }

        // Volcengine ASR service + auth mode selectors
        if self.provider.auth_requirement == AuthRequirement::Volcengine {
            let mut svc_track = view.segmented_track().flex_nowrap();
            for (idx, (val, label)) in [
                ("standard", view.t("settings.providers.volcengineServiceStandard")),
                ("agent_plan", "Agent Plan".into()),
            ]
            .into_iter()
            .enumerate()
            {
                svc_track = svc_track.child(view.segmented_option(
                    ("volc-svc", idx),
                    label,
                    None,
                    self.volcengine_service == val,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.volcengine_service = val.into();
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.volcengineServiceLabel")))
                .child(svc_track);

            if self.volcengine_service != "agent_plan" {
                let mut modes = view.segmented_track().flex_nowrap();
                for (key, mode) in [
                    ("volcengineAuthModeAppIdToken", "app_id_token"),
                    ("volcengineAuthModeApiKey", "api_key"),
                ] {
                    modes = modes.child(view.segmented_option(
                        key,
                        view.t(&format!("settings.providers.{key}")),
                        None,
                        self.volcengine_auth_mode == mode,
                        true,
                        cx,
                        move |view, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.volcengine_auth_mode = mode.into();
                                cx.notify();
                            }
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.volcengineAuthModeLabel")))
                    .child(modes);
            }
        }

        // Realtime Omni options
        if self.kind == ProviderKind::Omni && provider_rules::is_realtime_omni_provider(ptype) {
            let mut auth_track = view.segmented_track().flex_nowrap();
            for (idx, (mode, key)) in [
                (RealtimeAuthMode::Bearer, "settings.providers.realtimeOptions.bearer"),
                (RealtimeAuthMode::ApiKey, "settings.providers.realtimeOptions.apiKey"),
                (RealtimeAuthMode::Headers, "settings.providers.realtimeOptions.headers"),
            ]
            .into_iter()
            .enumerate()
            {
                auth_track = auth_track.child(view.segmented_option(
                    ("rt-auth", idx),
                    view.t(key),
                    None,
                    self.realtime_options.auth_mode == mode,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.realtime_options.auth_mode = mode;
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.realtimeOptions.authLabel")))
                .child(auth_track);

            if ptype == provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID {
                let efforts: [(RealtimeReasoningEffort, &str); 7] = [
                    (RealtimeReasoningEffort::Auto, "auto"),
                    (RealtimeReasoningEffort::Omit, "omit"),
                    (RealtimeReasoningEffort::None, "none"),
                    (RealtimeReasoningEffort::Minimal, "minimal"),
                    (RealtimeReasoningEffort::Low, "low"),
                    (RealtimeReasoningEffort::Medium, "medium"),
                    (RealtimeReasoningEffort::High, "high"),
                ];
                let current_effort = efforts
                    .iter()
                    .find(|(e, _)| *e == self.realtime_options.reasoning_effort)
                    .map(|(_, k)| view.t(&format!("settings.providers.realtimeOptions.{k}")))
                    .unwrap_or_else(|| "Auto".into());
                let effort_options: Vec<SelectOption> = efforts
                    .iter()
                    .map(|(_, k)| {
                        SelectOption::new(
                            *k,
                            view.t(&format!("settings.providers.realtimeOptions.{k}")),
                        )
                    })
                    .collect();
                let current_val = efforts
                    .iter()
                    .find(|(e, _)| *e == self.realtime_options.reasoning_effort)
                    .map(|(_, k)| (*k).to_owned())
                    .unwrap_or_else(|| "auto".into());
                content = content
                    .child(view.label(view.t("settings.providers.realtimeOptions.effortLabel")))
                    .child(view.ol_select(
                        "rt-effort",
                        current_effort,
                        current_val,
                        effort_options,
                        Corner::TopLeft,
                        Some(c.field_bg),
                        280.0,
                        cx,
                        |view, val, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.realtime_options.reasoning_effort = match val.as_str() {
                                    "omit" => RealtimeReasoningEffort::Omit,
                                    "none" => RealtimeReasoningEffort::None,
                                    "minimal" => RealtimeReasoningEffort::Minimal,
                                    "low" => RealtimeReasoningEffort::Low,
                                    "medium" => RealtimeReasoningEffort::Medium,
                                    "high" => RealtimeReasoningEffort::High,
                                    "xhigh" => RealtimeReasoningEffort::Xhigh,
                                    _ => RealtimeReasoningEffort::Auto,
                                };
                                cx.notify();
                            }
                        },
                    ));
            }
        }

        // Static notices for credential-less providers
        if self.provider.auth_requirement == AuthRequirement::None {
            content = content.child(view.label(view.t(if ptype == "apple-speech" {
                "settings.providers.appleSpeechLocalNote"
            } else {
                "settings.providers.localEngineNoCredentials"
            })));
        } else if self.provider.auth_requirement == AuthRequirement::Siwc {
            content = content.child(view.label(view.t("siwc.description")));
        } else if self.provider.auth_requirement == AuthRequirement::OAuth {
            content = content.child(view.label(view.t("settings.providers.codexOAuthNotice")));
        }

        let current_model_text = self
            .model_field_entity()
            .map(|e| e.read(cx).value().to_string())
            .unwrap_or_default();

        // Render credential input fields
        for (idx, field) in self.fields.iter().enumerate() {
            if !self.visible(field) {
                continue;
            }
            if field.account == "asr.vocabulary_id"
                && ptype == "bailian"
                && !bailian_supports_vocabulary(&self.bailian_protocol, &current_model_text)
            {
                continue;
            }

            // Ark endpoint presets right above Base URL
            if field.label == "baseUrlLabel"
                && ptype == "ark"
                && !self.provider.endpoint_presets.is_empty()
                && let Some(ep_entity) = self.endpoint_field_entity()
            {
                let mut preset_row = view.row().flex_wrap().gap(px(6. * s));
                if let Some(def_ep) = self.provider.default_endpoint.clone() {
                    let st = ep_entity.clone();
                    preset_row = preset_row.child(view.ol_button(
                        "ark-ep-default",
                        view.t("settings.providers.presets.ark"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |_, window, cx| {
                            st.update(cx, |f, cx| f.set_value(def_ep.clone(), window, cx));
                        },
                    ));
                }
                for (pi, preset) in self.provider.endpoint_presets.iter().enumerate() {
                    let ep = preset.endpoint.clone();
                    let st = ep_entity.clone();
                    preset_row = preset_row.child(view.ol_button(
                        ("ark-ep", pi),
                        preset.name.clone(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |_, window, cx| {
                            st.update(cx, |f, cx| f.set_value(ep.clone(), window, cx));
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.volcengineServiceLabel")))
                    .child(preset_row);
            }

            let val_now = field.input.read(cx).value().to_string();
            let mut tf = view.text_field(&field.input);
            if field.secret {
                tf = tf.mask_toggle();
            }
            if field.mono {
                tf = tf.mono();
            }

            let mut row = view
                .row()
                .gap(px(6. * s))
                .child(div().flex_1().min_w_0().child(tf));

            if let Some(def) = field.default_value.clone()
                && val_now.trim().is_empty()
            {
                let state = field.input.clone();
                row = row.child(view.ol_icon_button(
                    ("fill-default", idx),
                    "check",
                    view.t("settings.providers.fillDefault"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |_, window, cx| {
                        state.update(cx, |f, cx| f.set_value(def.clone(), window, cx));
                    },
                ));
            }
            if field.secret && !val_now.is_empty() {
                let secret_copy = val_now.clone();
                row = row.child(view.ol_icon_button(
                    ("copy-secret", idx),
                    "copy",
                    view.t("common.copy"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.copy(secret_copy.clone(), cx),
                ));
            }

            let label_text = if field.account == "omni.api_key"
                && provider_rules::is_realtime_omni_provider(ptype)
                && self.realtime_options.auth_mode == RealtimeAuthMode::Headers
            {
                view.t("settings.providers.realtimeOptions.optionalKey")
            } else {
                view.t(&format!("settings.providers.{}", field.label))
            };
            let mut label_row = view.row().justify_between().child(view.label(label_text));
            if field.secret && !val_now.trim().is_empty() {
                label_row = label_row.child(view.pill(
                    view.t("common.saved"),
                    PillTone::Ok,
                    PillSize::Sm,
                ));
            }

            content = content.child(label_row).child(row);

            // Insecure http:// warning
            if matches!(field.account, "asr.endpoint" | "ark.endpoint" | "omni.endpoint")
                && val_now.trim().to_ascii_lowercase().starts_with("http://")
            {
                content = content.child(
                    div()
                        .text_size(px(12. * s))
                        .text_color(c.warn)
                        .child(view.t("settings.providers.endpointHttpWarning")),
                );
            }

            // Static model choices + Thinking toggle right below model input
            if field.label == "modelLabel" {
                if !self.provider.static_models.is_empty() {
                    let mut models = view.row().flex_wrap().gap(px(6. * s));
                    for (index, model) in self.provider.static_models.iter().enumerate() {
                        let model = model.clone();
                        let state = field.input.clone();
                        let selected = val_now.trim() == model;
                        models = models.child(view.ol_button(
                            ("model-choice", index),
                            model.clone(),
                            if selected {
                                ButtonVariant::Blue
                            } else {
                                ButtonVariant::Secondary
                            },
                            ButtonSize::Sm,
                            cx,
                            move |_, window, cx| {
                                state.update(cx, |f, cx| f.set_value(model.clone(), window, cx))
                            },
                        ));
                    }
                    content = content.child(models);
                }
                if self.kind == ProviderKind::Llm
                    || (self.kind == ProviderKind::Omni && ptype == "gemini")
                {
                    let thinking = view.backend.get_preferences().llm_thinking_enabled;
                    content = content.child(
                        view.row()
                            .justify_between()
                            .py(px(2. * s))
                            .child(view.label(view.t("settings.providers.thinkingModeLabel")))
                            .child(view.ol_switch(
                                "channel-thinking-toggle",
                                thinking,
                                false,
                                view.pending,
                                cx,
                                |view, next, _, cx| {
                                    view.update_setting(cx, move |p| p.llm_thinking_enabled = next);
                                },
                            )),
                    );
                }
            }
        }

        // Bailian API protocol selector
        if self.kind == ProviderKind::Asr && ptype == "bailian" {
            let current_proto_label = view.t(&format!(
                "settings.providers.bailianProtocolOptions.{}",
                self.bailian_protocol
            ));
            let proto_options: Vec<SelectOption> = BAILIAN_PROTOCOLS
                .iter()
                .map(|&p| {
                    SelectOption::new(
                        p,
                        view.t(&format!("settings.providers.bailianProtocolOptions.{p}")),
                    )
                })
                .collect();
            content = content
                .child(view.label(view.t("settings.providers.bailianProtocolLabel")))
                .child(view.ol_select(
                    "bailian-protocol",
                    current_proto_label,
                    self.bailian_protocol.clone(),
                    proto_options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    |view, val, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.bailian_protocol = val;
                            cx.notify();
                        }
                    },
                ));
        }

        // Provider-specific ASR Advanced Options
        if self.kind == ProviderKind::Asr {
            match ptype {
                "volcengine" => {
                    content = content
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedEnableDdcLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-ddc",
                                    self.asr_advanced.enable_ddc,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.enable_ddc = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        )
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedEnableNonstreamLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-nonstream",
                                    self.asr_advanced.enable_nonstream,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.enable_nonstream = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        );
                }
                "zenmux" => {
                    content = content.child(
                        view.row()
                            .justify_between()
                            .child(
                                view.label(view.t("settings.providers.asrAdvancedEnableItnLabel")),
                            )
                            .child(view.ol_switch(
                                "asr-itn",
                                self.asr_advanced.enable_itn,
                                false,
                                view.pending,
                                cx,
                                |view, next, _, cx| {
                                    if let Some(ed) = view.channel.as_mut() {
                                        ed.asr_advanced.enable_itn = next;
                                        cx.notify();
                                    }
                                },
                            )),
                    );
                }
                "openai-compatible" => {
                    content = content
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedVerboseJsonLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-verbose-json",
                                    self.asr_advanced.verbose_json,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.verbose_json = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        )
                        .child(view.label(view.t("settings.providers.asrAdvancedChunkLabel")))
                        .child(view.text_field(&self.chunk_ms_input).mono());
                }
                _ => {}
            }
        }

        // Inline Provider Tools (Fetch Models + Test Connection) for saved/Omni providers
        let can_fetch_models = !self.new
            && self.model_field_entity().is_some()
            && !matches!(
                self.provider.auth_requirement,
                AuthRequirement::None
                    | AuthRequirement::Siwc
                    | AuthRequirement::Volcengine
                    | AuthRequirement::Xfyun
                    | AuthRequirement::TencentCloud
            );
        let can_validate = !self.new
            && self.provider.auth_requirement != AuthRequirement::None
            && self.provider.auth_requirement != AuthRequirement::Siwc;
        let can_delete = !self.new && self.kind != ProviderKind::Omni;
        if can_fetch_models || can_validate || can_delete {
            let busy = matches!(self.tool_status, InlineStatus::Loading(_));
            let mut tools = view
                .row()
                .flex_wrap()
                .gap(px(8. * s))
                .pt(px(8. * s))
                .border_t_1()
                .border_color(c.line_soft);
            if can_fetch_models {
                tools = tools.child(view.ol_button_icon(
                    "channel-fetch-models",
                    "refresh",
                    view.t("settings.providers.fetchModels"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.fetch_editor_models(window, cx),
                ));
            }
            if can_validate {
                tools = tools.child(view.ol_button_icon(
                    "channel-inline-verify",
                    "play",
                    view.t("settings.channels.verify"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.validate_editor_channel(window, cx),
                ));
            }
            if can_delete {
                let del_kind = match self.kind {
                    ProviderKind::Llm => ChannelKind::Llm,
                    ProviderKind::Asr | ProviderKind::Omni => ChannelKind::Asr,
                };
                let del_id = self.channel_id.clone();
                let del_name = {
                    let raw = self.name.read(cx).value().trim().to_owned();
                    if raw.is_empty() {
                        current_label.clone()
                    } else {
                        raw
                    }
                };
                tools = tools.child(view.ol_button_icon(
                    "channel-editor-delete",
                    "trash",
                    view.t("settings.channels.delete"),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    cx,
                    move |view, window, cx| {
                        let answer = window.prompt(
                            gpui::PromptLevel::Warning,
                            &view.t("settings.channels.delete"),
                            Some(
                                &view
                                    .t("settings.channels.deleteScope")
                                    .replace("{{name}}", &del_name),
                            ),
                            &[
                                gpui::PromptButton::ok(view.t("common.delete")),
                                gpui::PromptButton::cancel(view.t("common.cancel")),
                            ],
                            cx,
                        );
                        let backend = view.backend.clone();
                        let id = del_id.clone();
                        cx.spawn_in(window, async move |view, cx| {
                            if !matches!(answer.await, Ok(0)) {
                                return;
                            }
                            let _ = view.update_in(cx, |view, _, cx| {
                                view.perform(cx, async move {
                                    backend.delete_channel(del_kind, id).await?;
                                    Ok(())
                                });
                            });
                        })
                        .detach();
                    },
                ));
            }
            if !busy {
                match &self.tool_status {
                    InlineStatus::Ok(msg) => {
                        tools = tools.child(view.pill(msg.clone(), PillTone::Ok, PillSize::Sm));
                    }
                    InlineStatus::Error(msg) => {
                        tools = tools.child(
                            div()
                                .text_size(px(12. * s))
                                .text_color(c.err)
                                .child(msg.clone()),
                        );
                    }
                    _ => {}
                }
            } else if let InlineStatus::Loading(msg) = &self.tool_status {
                tools = tools.child(view.pill(msg.clone(), PillTone::Blue, PillSize::Sm));
            }
            content = content.child(tools);

            if !self.fetched_models.is_empty()
                && let Some(model_state) = self.model_field_entity()
            {
                let options: Vec<SelectOption> = self
                    .fetched_models
                    .iter()
                    .map(|m| SelectOption::new(m.clone(), m.clone()))
                    .collect();
                content = content.child(view.ol_select(
                    "fetched-model-picker",
                    view.t("settings.providers.selectModel"),
                    current_model_text,
                    options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    move |_, model, window, cx| {
                        model_state.update(cx, |f, cx| f.set_value(model, window, cx));
                    },
                ));
            }
        }

        panel.child(content)
    }
}
