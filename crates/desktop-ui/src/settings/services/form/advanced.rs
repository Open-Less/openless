use super::*;

impl Workspace {
    fn protocol_options(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.scope.provider_id();
        let formats = editor
            .scope
            .descriptor()
            .map(|d| d.supported_request_formats.as_slice())
            .unwrap_or_default();
        if formats.is_empty() || !editor.fields.contains_key("ark.request_format") {
            return div();
        }
        let default = openless_core::llm_protocol::LlmRequestFormat::default_for(id);
        let current = editor.value("ark.request_format", cx);
        let format = if current.is_empty() {
            default
        } else {
            openless_core::llm_protocol::LlmRequestFormat::parse(&current).unwrap_or(default)
        };
        use openless_core::llm_protocol::LlmRequestFormat::*;
        let name = |format| match format {
            Responses => "Responses",
            ChatCompletions => "Chat Completions",
            Messages => "Messages",
        };
        let options = formats
            .iter()
            .map(|v| (name(*v).into(), *v == format))
            .collect();
        let picker = self.picker(
            "request-format",
            name(format),
            options,
            cx,
            move |s, i, w, cx| {
                s.set_channel_field(
                    "ark.request_format",
                    json!(formats[i]).as_str().unwrap().to_owned(),
                    w,
                    cx,
                );
            },
        );
        let show_tier = id == "ark" || id == "openai" && format != Messages;
        let tier_block = show_tier.then(|| {
            let fast = editor.value("ark.service_tier", cx) == "fast";
            let (title, hint) = if id == "ark" {
                (
                    "settings.providers.serviceTierLabel",
                    "settings.providers.serviceTierHint",
                )
            } else {
                (
                    "settings.providers.openaiServiceTierLabel",
                    "settings.providers.openaiServiceTierHint",
                )
            };
            self.setting(
                title,
                hint,
                self.switch_control("service-tier", self.t(title), fast, cx, |s, on, w, cx| {
                    s.set_channel_field(
                        "ark.service_tier",
                        if on { "fast" } else { "" }.into(),
                        w,
                        cx,
                    )
                }),
            )
        });
        let format_extra = if format == Messages {
            Some(
                col()
                    .child(self.provider_pick(
                        editor,
                        "ark.messages_thinking",
                        "settings.providers.messagesThinkingLabel",
                        vec![
                            ("adaptive", self.t("settings.providers.thinkingAdaptive")),
                            ("budget", self.t("settings.providers.thinkingBudget")),
                        ],
                        "adaptive",
                        cx,
                    ))
                    .child(
                        col()
                            .child(self.provider_input(
                                editor,
                                "ark.max_tokens",
                                "settings.providers.maxTokensLabel",
                                "",
                                cx,
                            ))
                            .child(crate::motion::Disclosure {
                                id: "ark-thinking-budget".into(),
                                body: (editor.value("ark.messages_thinking", cx) == "budget").then(
                                    || {
                                        div().pt(dp(12.)).child(self.provider_input(
                                            editor,
                                            "ark.thinking_budget",
                                            "settings.providers.thinkingBudgetLabel",
                                            "settings.providers.messagesThinkingHint",
                                            cx,
                                        ))
                                    },
                                ),
                            }),
                    ),
            )
        } else if format == Responses {
            Some(div().child(paragraph(
                self.t("settings.providers.responsesThinkingHint"),
                12.,
                self.p.muted,
            )))
        } else {
            None
        };
        col()
            .child(self.setting("settings.providers.requestFormatLabel", "", picker))
            .child(crate::motion::Disclosure {
                id: "protocol-service-tier".into(),
                body: tier_block,
            })
            .child(crate::motion::Disclosure {
                id: "protocol-format-extra".into(),
                body: format_extra,
            })
    }
    fn advanced_asr(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.scope.provider_id();
        let body = col().gap(dp(12.));
        let p = self.p;
        match id {
            "volcengine" => {
                let plan = editor.value("volcengine.service", cx) == "agent_plan";
                let api_key = plan || editor.value("volcengine.auth_mode", cx) == "api_key";
                col()
                    .child(self.provider_pick(
                        editor,
                        "volcengine.service",
                        "settings.providers.volcengineServiceLabel",
                        vec![
                            (
                                "standard",
                                self.t("settings.providers.volcengineServiceStandard"),
                            ),
                            ("agent_plan", "Agent Plan".into()),
                        ],
                        "standard",
                        cx,
                    ))
                    .child(crate::motion::Disclosure {
                        id: "volcengine-auth-mode".into(),
                        body: (!plan).then(|| {
                            div().pt(dp(12.)).child(self.provider_pick(
                                editor,
                                "volcengine.auth_mode",
                                "settings.providers.volcengineAuthModeLabel",
                                vec![
                                    (
                                        "app_id_token",
                                        self.t("settings.providers.volcengineAuthModeAppIdToken"),
                                    ),
                                    (
                                        "api_key",
                                        self.t("settings.providers.volcengineAuthModeApiKey"),
                                    ),
                                ],
                                "app_id_token",
                                cx,
                            ))
                        }),
                    })
                    .child(div().pt(dp(12.)).child(self.provider_input(
                        editor,
                        "volcengine.resource_id",
                        "settings.providers.volcengineResourceIdLabel",
                        "",
                        cx,
                    )))
                    .child(crate::motion::Disclosure {
                        id: "volcengine-resource-note".into(),
                        body: (api_key && !plan).then(|| {
                            div().pt(dp(12.)).child(paragraph(
                                self.lang.fmt(
                                    "settings.providers.volcengineResourceIdNote",
                                    &[(
                                        "resourceId",
                                        openless_core::asr::VolcengineCredentials::default_resource_id()
                                            .into(),
                                    )],
                                ),
                                12.,
                                p.muted,
                            ))
                        }),
                    })
                    .child(div().pt(dp(12.)).child(self.advanced_toggle(
                        editor,
                        ToggleOption {
                            account: "asr.advanced_config",
                            key: "enableDdc",
                            default: false,
                            label: "settings.providers.asrAdvancedEnableDdcLabel",
                            hint: "settings.providers.asrAdvancedEnableDdcHint",
                        },
                        cx,
                    )))
                    .child(div().pt(dp(12.)).child(self.advanced_toggle(
                        editor,
                        ToggleOption {
                            account: "asr.advanced_config",
                            key: "enableNonstream",
                            default: false,
                            label: "settings.providers.asrAdvancedEnableNonstreamLabel",
                            hint: "settings.providers.asrAdvancedEnableNonstreamHint",
                        },
                        cx,
                    )))
            }
            _ => {
                let mut form = body;
                if id == "bailian" {
                    form = form
                        .child(self.option_pick(
                            editor,
                            SelectOption {
                                account: "asr.advanced_config",
                                key: "bailianProtocol",
                                label: "settings.providers.bailianProtocolLabel",
                                items: &[
                                    "auto",
                                    "dashscope-realtime",
                                    "qwen-realtime",
                                    "multimodal",
                                    "qwen-multimodal",
                                    "async-transcription",
                                ],
                                prefix: "settings.providers.bailianProtocolOptions",
                            },
                            cx,
                        ))
                        .child(self.provider_input(
                            editor,
                            "asr.vocabulary_id",
                            "settings.providers.bailianVocabularyIdLabel",
                            "settings.providers.bailianVocabularyIdNote",
                            cx,
                        ));
                }
                if id == "zenmux" {
                    form = form.child(self.advanced_toggle(
                        editor,
                        ToggleOption {
                            account: "asr.advanced_config",
                            key: "enableItn",
                            default: true,
                            label: "settings.providers.asrAdvancedEnableItnLabel",
                            hint: "settings.providers.asrAdvancedEnableItnHint",
                        },
                        cx,
                    ))
                }
                if id == "openai-compatible" {
                    let chunk = editor.json("asr.advanced_config", cx)["chunkDurationMs"]
                        .as_u64()
                        .map(|n| n.to_string())
                        .unwrap_or_default();
                    form = form
                        .child(self.advanced_toggle(
                            editor,
                            ToggleOption {
                                account: "asr.advanced_config",
                                key: "verboseJson",
                                default: false,
                                label: "settings.providers.asrAdvancedVerboseJsonLabel",
                                hint: "settings.providers.asrAdvancedVerboseJsonHint",
                            },
                            cx,
                        ))
                        .child(
                            self.setting(
                                "settings.providers.asrAdvancedChunkLabel",
                                "settings.providers.asrAdvancedChunkHint",
                                p.tabular(p.button(
                                    "chunk-size",
                                    if chunk.is_empty() {
                                        "—".into()
                                    } else {
                                        format!("{chunk}\u{00A0}ms")
                                    },
                                ))
                                .on_press(self.click(
                                    cx,
                                    move |s, w, cx| {
                                        let title = s.t("settings.providers.asrAdvancedChunkLabel");
                                        s.dialog(
                                            crate::actions::DialogSpec::new(
                                                title.clone(),
                                                s.t("settings.providers.asrAdvancedChunkHint"),
                                                s.t("channelEditor.save"),
                                            )
                                            .fields(
                                                vec![crate::actions::Field::new(
                                                    title,
                                                    chunk.clone(),
                                                )],
                                            ),
                                            w,
                                            cx,
                                            |s, v, w, cx| {
                                                let size = if v[0].trim().is_empty() {
                                                    Value::Null
                                                } else if let Ok(n) =
                                                    v[0].trim().parse::<std::num::NonZeroU32>()
                                                {
                                                    n.get().into()
                                                } else {
                                                    return s.problem(
                                                    s.t("settings.providers.asrAdvancedChunkHint"),
                                                    cx,
                                                );
                                                };
                                                s.set_channel_option(
                                                    "asr.advanced_config",
                                                    "chunkDurationMs",
                                                    size,
                                                    w,
                                                    cx,
                                                );
                                                s.confirmed(cx)
                                            },
                                        )
                                    },
                                )),
                            ),
                        );
                }
                let note = match id {
                    "elevenlabs" => Some("settings.providers.elevenLabsUploadNotice"),
                    "gemini" => Some("settings.providers.geminiTranscribeNotice"),
                    "zenmux" => Some("settings.providers.zenmuxVocabularyNote"),
                    _ => None,
                };
                form.when_some(note, |d, key| d.child(paragraph(self.t(key), 12., p.muted)))
            }
        }
    }

    fn advanced_omni(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let scope = &editor.scope;
        let realtime = provider_rules::is_realtime_omni_provider(scope.provider_id());
        let mut body = col().gap(dp(12.));
        if realtime {
            let account = "omni.realtime_options";
            let title = match scope.provider_id() {
                "openai-realtime" => "settings.providers.realtimeOptions.openaiNotice",
                "dashscope-realtime" => "settings.providers.realtimeOptions.dashscopeNotice",
                _ => "settings.providers.realtimeOptions.legacyNotice",
            };
            body = body
                .child(paragraph(self.t(title), 13., self.p.muted))
                .child(self.option_pick(
                    editor,
                    SelectOption {
                        account,
                        key: "authMode",
                        label: "settings.providers.realtimeOptions.authLabel",
                        items: &["bearer", "api-key", "headers"],
                        prefix: "settings.providers.realtimeOptions",
                    },
                    cx,
                ))
                .when(scope.provider_id() == "openai-realtime", |d| {
                    d.child(self.option_pick(
                        editor,
                        SelectOption {
                            account,
                            key: "reasoningEffort",
                            label: "settings.providers.realtimeOptions.effortLabel",
                            items: &[
                                "auto", "omit", "none", "minimal", "low", "medium", "high", "xhigh",
                            ],
                            prefix: "settings.providers.realtimeOptions",
                        },
                        cx,
                    ))
                    .child(self.advanced_toggle(
                        editor,
                        ToggleOption {
                            account,
                            key: "reasoningFallback",
                            default: true,
                            label: "settings.providers.realtimeOptions.fallbackLabel",
                            hint: "settings.providers.realtimeOptions.fallbackHint",
                        },
                        cx,
                    ))
                })
        } else {
            body = body.child(self.provider_input(
                editor,
                "omni.temperature",
                "settings.providers.temperatureLabel",
                "",
                cx,
            ))
        }
        body.child(self.provider_input(
            editor,
            "omni.extra_headers",
            "settings.providers.extraHeadersLabel",
            "",
            cx,
        ))
    }
    fn context_window_control(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let key = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
        let Some(field) = editor.fields.get(key) else {
            return div();
        };
        let p = self.p;
        let raw = editor.value(key, cx);
        let parsed = editor::parse_context_window_limit(&raw);
        let global = self.prefs.polish_context_window_minutes;
        let inherit_label = self.context_window_inherit_label();
        let off_label = self.t("settings.providers.contextWindowOff");
        let mut choices: Vec<(String, SharedString)> =
            vec![(String::new(), inherit_label), ("0".into(), off_label)];
        for minutes in editor::CONTEXT_WINDOW_PRESETS {
            choices.push((
                minutes.to_string(),
                self.lang.fmt(
                    "settings.providers.contextWindowMinutes",
                    &[("minutes", minutes.to_string())],
                ),
            ));
        }
        let current_choice = parsed.ok();
        let canonical = current_choice.map(editor::format_context_window_limit);
        let mut options: Vec<_> = choices
            .iter()
            .map(|(value, label)| {
                (
                    label.clone(),
                    !editor.custom_window && canonical.as_ref() == Some(value),
                )
            })
            .collect();
        options.push((
            self.t("settings.providers.contextWindowCustom"),
            editor.custom_window,
        ));
        let button_label = options
            .iter()
            .find(|(_, selected)| *selected)
            .map(|(label, _)| label.clone())
            .unwrap_or_else(|| self.t("settings.providers.contextWindowCustom"));
        let picker = self.picker_select(
            "context-window".into(),
            self.t("settings.providers.contextWindowLabel"),
            button_label,
            false,
            None,
            options,
            cx,
            move |s, index, w, cx| {
                let value = choices.get(index).map(|(value, _)| value.clone());
                s.set_context_window_choice(value, w, cx);
            },
        );
        let controls =
            row()
                .gap(dp(8.))
                .flex_wrap()
                .child(picker)
                .when(editor.custom_window, |d| {
                    let input = Input::new(field)
                        .h(dp(37.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .text_size(dp(13.))
                        .disabled(editor.blocked());
                    d.child(crate::access::input(
                        div().w(dp(106.)).child(input),
                        field,
                        self.t("settings.providers.contextWindowLabel"),
                        false,
                        editor.blocked(),
                    ))
                });
        let effective_note = match current_choice {
            Some(Some(minutes)) if minutes > 0 && global == 0 => {
                Some(self.t("settings.providers.contextWindowGlobalOff"))
            }
            Some(Some(minutes)) if global > 0 && minutes > global => Some(self.lang.fmt(
                "settings.providers.contextWindowCappedByGlobal",
                &[("minutes", global.to_string())],
            )),
            _ => None,
        };
        col()
            .gap(dp(5.))
            .flex_shrink_0()
            .child(
                label(self.t("settings.providers.contextWindowLabel"), 13., p.text)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(controls)
            .child(
                col()
                    .w_full()
                    .flex_shrink_0()
                    .child(paragraph(
                        self.t("settings.providers.contextWindowHint"),
                        12.,
                        p.muted,
                    ))
                    .child(crate::motion::Disclosure {
                        id: "context-window-effective-note".into(),
                        body: effective_note
                            .map(|note| div().pt(dp(5.)).child(paragraph(note, 12., p.muted))),
                    }),
            )
    }
    pub(super) fn advanced_channel(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let expanded = editor.advanced;
        let title = self.t("settings.channels.advanced");
        col()
            .child(
                row().child(
                    self.p
                        .control("channel-advanced")
                        .disclosure(title.clone(), expanded)
                        .h(dp(32.))
                        .px(dp(4.))
                        .child(crate::motion::chevron(
                            "channel-advanced-chevron",
                            "chevRight",
                            13.,
                            self.p.muted,
                            expanded,
                            0.25,
                        ))
                        .child(title)
                        .on_press(self.click(cx, |s, _, cx| {
                            if let Some(editor) = s.settings.services.editor.as_mut() {
                                editor.advanced = !editor.advanced;
                                cx.notify();
                            }
                        })),
                ),
            )
            .child(crate::motion::Disclosure {
                id: "channel-advanced-fields".into(),
                body: expanded.then(|| self.advanced_fields(editor, cx).pt(dp(12.))),
            })
    }

    fn advanced_fields(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let kind = editor.scope.provider_kind();
        let id = editor.scope.provider_id();
        let mut body = col()
            .gap(dp(12.))
            .when(kind != Provider::Omni, |d| {
                d.child(self.provider_input(
                    editor,
                    "name",
                    "settings.channels.nameLabel",
                    "settings.channels.nameHint",
                    cx,
                ))
            })
            .when(
                !editor.endpoint_in_form && editor.fields.contains_key(editor.scope.endpoint_key()),
                |d| d.child(self.endpoint_input(editor, cx)),
            );
        body = match kind {
            Provider::Asr => body.child(self.advanced_asr(editor, cx)),
            Provider::Omni => body.child(self.advanced_omni(editor, cx)),
            Provider::Llm => body
                .when(editor.fields.contains_key("ark.request_format"), |d| {
                    d.child(self.protocol_options(editor, cx))
                })
                .when(editor.fields.contains_key("ark.temperature"), |d| {
                    d.child(self.provider_input(
                        editor,
                        "ark.temperature",
                        "settings.providers.temperatureLabel",
                        "",
                        cx,
                    ))
                })
                .when(editor.fields.contains_key("ark.extra_headers"), |d| {
                    d.child(self.provider_input(
                        editor,
                        "ark.extra_headers",
                        "settings.providers.extraHeadersLabel",
                        "",
                        cx,
                    ))
                })
                .child(self.context_window_control(editor, cx)),
        };
        if kind != Provider::Asr && id != openless_core::siwc::PROVIDER_ID {
            body = body.child(self.switch_row(
                "/llmThinkingEnabled",
                "settings.providers.thinkingModeLabel",
                "settings.providers.thinkingModeHint",
                self.prefs.llm_thinking_enabled,
                cx,
            ));
        }
        for key in ["asr.advanced_config", "omni.realtime_options"] {
            if editor.fields.contains_key(key) {
                body = body.child(self.provider_input(
                    editor,
                    key,
                    "settings.channels.optionsJson",
                    "",
                    cx,
                ));
            }
        }
        body
    }
}
