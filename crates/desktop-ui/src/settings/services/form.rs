use super::{
    editor::{self, Editor, Scope, masked},
    *,
};
use gpui_component::{Disableable, input::Input};
use serde_json::{Value, json};

struct ToggleOption {
    account: &'static str,
    key: &'static str,
    default: bool,
    label: &'static str,
    hint: &'static str,
}

struct SelectOption {
    account: &'static str,
    key: &'static str,
    label: &'static str,
    items: &'static [&'static str],
    prefix: &'static str,
}

impl Workspace {
    fn provider_input(
        &self,
        editor: &Editor,
        key: &'static str,
        label_key: &str,
        hint: &str,
        cx: &Context<Self>,
    ) -> Div {
        let Some(value) = editor.fields.get(key) else {
            return div();
        };
        let p = self.p;
        let hidden = masked(key);
        let input = Input::new(value)
            .h(dp(37.))
            .rounded(radius::inner(radius::CARD, 16.))
            .text_size(dp(13.))
            .disabled(editor.blocked())
            .when(hidden, |input| input.mask_toggle());
        let default = if key == "volcengine.resource_id" {
            Some(openless_core::asr::VolcengineCredentials::default_resource_id().to_owned())
        } else {
            editor.scope.descriptor().and_then(|d| {
                if editor.scope.model_key() == key {
                    d.default_model.clone()
                } else if editor.scope.endpoint_key() == key {
                    d.default_endpoint.clone()
                } else {
                    None
                }
            })
        };
        let mut controls = row().gap(dp(8.)).child(crate::access::input(
            div().min_w_0().flex_1().child(input),
            value,
            self.t(label_key),
            hidden,
            editor.blocked(),
        ));
        if let Some(default) = default.filter(|value| !value.is_empty()) {
            controls = controls.child(
                p.tool(
                    SharedString::from(format!("default-{key}")),
                    "restore",
                    self.t("settings.providers.fillDefault"),
                )
                .on_press(self.click(cx, move |s, w, cx| {
                    s.set_channel_field(key, default.clone(), w, cx)
                })),
            )
        }
        if key == editor.scope.endpoint_key() {
            let endpoints = editor
                .scope
                .descriptor()
                .map(|d| d.endpoint_presets.as_slice())
                .unwrap_or_default();
            if !endpoints.is_empty() {
                let current = editor.value(key, cx);
                let options: Vec<(SharedString, bool)> = endpoints
                    .iter()
                    .map(|item| {
                        (
                            item.name.clone().into(),
                            provider_rules::matches_endpoint_preset(&current, &item.endpoint),
                        )
                    })
                    .collect::<Vec<_>>();
                let name = options
                    .iter()
                    .find(|v| v.1)
                    .map(|v| v.0.clone())
                    .unwrap_or_else(|| self.t("settings.providers.presetListLabel"));
                controls = controls.child(self.picker(
                    "endpoints",
                    name,
                    options,
                    cx,
                    move |s, i, w, cx| {
                        s.set_channel_field(key, endpoints[i].endpoint.clone(), w, cx)
                    },
                ));
            }
        }
        let mut block = col()
            .gap(dp(5.))
            .flex_shrink_0()
            .child(label(self.t(label_key), 13., p.text).font_weight(FontWeight::MEDIUM))
            .child(controls);
        if !hint.is_empty() {
            block = block.child(paragraph(self.t(hint), 12., p.muted))
        }
        block
    }
    fn provider_pick(
        &self,
        editor: &Editor,
        key: &'static str,
        label: &str,
        items: Vec<(&'static str, SharedString)>,
        default: &str,
        cx: &Context<Self>,
    ) -> Div {
        let raw = editor.value(key, cx);
        let current = if raw.is_empty() {
            default
        } else {
            raw.as_str()
        };
        let options = items
            .iter()
            .map(|(id, name)| (name.clone(), *id == current))
            .collect::<Vec<_>>();
        let title = options
            .iter()
            .find(|v| v.1)
            .map(|v| v.0.clone())
            .unwrap_or_else(|| current.to_owned().into());
        let picker = self.picker(key, title, options, cx, move |s, i, w, cx| {
            s.set_channel_field(key, items[i].0.into(), w, cx)
        });
        self.setting(label, "", picker)
    }
    fn advanced_toggle(
        &self,
        editor: &Editor,
        opt: ToggleOption,
        cx: &Context<Self>,
    ) -> Div {
        let ToggleOption {
            account,
            key,
            default,
            label,
            hint,
        } = opt;
        let checked = editor.json(account, cx)[key].as_bool().unwrap_or(default);
        self.setting(
            label,
            hint,
            self.switch_control(key, self.t(label), checked, cx, move |s, next, w, cx| {
                s.set_channel_option(account, key, next.into(), w, cx)
            })
            .disabled(editor.blocked()),
        )
    }
    fn set_channel_option(
        &mut self,
        account: &'static str,
        key: &str,
        value: Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.settings.services.editor.as_ref() else {
            return;
        };
        let raw = editor.value(account, cx);
        let mut config = if raw.trim().is_empty() {
            json!({})
        } else {
            let Ok(Value::Object(map)) = serde_json::from_str(&raw) else {
                let err = self.t("settings.providers.realtimeOptions.configError");
                if let Some(ed) = self.settings.services.editor.as_mut() {
                    ed.notice = Some((err, true));
                    ed.json_reset = Some(account);
                }
                cx.notify();
                return;
            };
            Value::Object(map)
        };
        if let Some(ed) = self.settings.services.editor.as_mut() {
            ed.json_reset = None;
        }
        config[key] = value;
        self.set_channel_field(account, config.to_string(), w, cx)
    }
    fn option_pick(
        &self,
        editor: &Editor,
        opt: SelectOption,
        cx: &Context<Self>,
    ) -> Div {
        let SelectOption {
            account,
            key,
            label,
            items,
            prefix,
        } = opt;
        let config = editor.json(account, cx);
        let selected = config[key].as_str().unwrap_or(items[0]);
        let options: Vec<_> = items
            .iter()
            .map(|item| {
                let slug = if *item == "api-key" { "apiKey" } else { *item };
                (
                    self.lang
                        .find(&format!("{prefix}.{slug}"))
                        .unwrap_or_else(|| SharedString::from(*item)),
                    selected == *item,
                )
            })
            .collect();
        let current = options
            .iter()
            .find(|v| v.1)
            .unwrap_or(&options[0])
            .0
            .clone();
        self.setting(
            label,
            "",
            self.picker(key, current, options, cx, move |s, i, w, cx| {
                s.set_channel_option(account, key, items[i].into(), w, cx)
            }),
        )
    }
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
    fn provider_asr(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.scope.provider_id();
        let body = col().gap(dp(12.));
        let p = self.p;
        match id {
            "volcengine" => {
                let plan = editor.value("volcengine.service", cx) == "agent_plan";
                let api_key = plan || editor.value("volcengine.auth_mode", cx) == "api_key";
                let auth_block = if api_key {
                    col().pt(dp(12.)).child(self.provider_input(
                        editor,
                        "volcengine.api_key",
                        "settings.providers.volcengineApiKeyLabel",
                        if plan {
                            "settings.providers.volcengineAgentPlanNote"
                        } else {
                            "settings.providers.volcengineApiKeyNote"
                        },
                        cx,
                    ))
                } else {
                    col()
                        .pt(dp(12.))
                        .gap(dp(12.))
                        .child(self.provider_input(
                            editor,
                            "volcengine.app_key",
                            "settings.providers.volcengineAppKeyLabel",
                            "",
                            cx,
                        ))
                        .child(self.provider_input(
                            editor,
                            "volcengine.access_key",
                            "settings.providers.volcengineAccessKeyLabel",
                            "settings.providers.volcengineMappingNote",
                            cx,
                        ))
                };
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
                    .child(crate::motion::Disclosure {
                        id: "volcengine-auth-fields".into(),
                        body: Some(auth_block),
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
            "iflytek" => body
                .child(self.provider_input(
                    editor,
                    "xfyun.app_id",
                    "settings.providers.xfyunAppIdLabel",
                    "",
                    cx,
                ))
                .child(self.provider_input(
                    editor,
                    "xfyun.api_key",
                    "settings.providers.xfyunApiKeyLabel",
                    "settings.providers.xfyunNote",
                    cx,
                )),
            "tencent-cloud" => body
                .child(self.provider_input(
                    editor,
                    "tencent_cloud.app_id",
                    "settings.providers.tencentCloudAppIdLabel",
                    "",
                    cx,
                ))
                .child(self.provider_input(
                    editor,
                    "tencent_cloud.secret_id",
                    "settings.providers.tencentCloudSecretIdLabel",
                    "",
                    cx,
                ))
                .child(self.provider_input(
                    editor,
                    "tencent_cloud.secret_key",
                    "settings.providers.tencentCloudSecretKeyLabel",
                    "settings.providers.tencentCloudNote",
                    cx,
                )),
            "apple-speech" => {
                use openless_core::LocalAsrPreparePhase as Phase;
                let model = self.settings.models.apple_speech.as_ref();
                let status = model.and_then(|update| match update.phase {
                    Phase::Finished => None,
                    Phase::Failed => Some(self.lang.fmt(
                        "settings.providers.appleSpeechModelFailed",
                        &[("error", update.error.clone().unwrap_or_default())],
                    )),
                    _ => Some(self.lang.fmt(
                        "settings.providers.appleSpeechModelDownloading",
                        &[("percent", format!("{:.0}", update.percent.unwrap_or(0.)))],
                    )),
                });
                body.child(paragraph(
                    self.t("settings.providers.appleSpeechLocalNote"),
                    13.,
                    p.muted,
                ))
                .children(status.map(|text| paragraph(text, 13., p.blue)))
            }
            _ if editor
                .scope
                .descriptor()
                .is_some_and(|v| v.auth_requirement == AuthRequirement::None) =>
            {
                body.child(paragraph(
                    self.t("settings.providers.localEngineNoCredentials"),
                    13.,
                    p.muted,
                ))
                .child(self.local_model_choice(id, cx))
                .child(
                    p.button("models", self.t("settings.providers.localAsrManage"))
                        .on_press(self.click(cx, |s, _, cx| {
                            if cfg!(target_os = "macos") {
                                s.route_settings("advanced", "localModels", cx)
                            } else {
                                s.route_settings("services", "models", cx)
                            }
                        })),
                )
            }
            _ => {
                let mut form = body
                    .child(self.provider_input(
                        editor,
                        "asr.api_key",
                        "settings.providers.apiKeyLabel",
                        "",
                        cx,
                    ))
                    .child(self.provider_input(
                        editor,
                        "asr.endpoint",
                        "settings.providers.baseUrlLabel",
                        "",
                        cx,
                    ));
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
                                            .fields(vec![crate::actions::Field::new(
                                                title,
                                                chunk.clone(),
                                            )]),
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

    fn provider_omni(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let scope = &editor.scope;
        let realtime = provider_rules::is_realtime_omni_provider(scope.provider_id());
        let mut body = col()
            .gap(dp(10.))
            .child(self.provider_input(
                editor,
                "omni.api_key",
                "settings.providers.apiKeyLabel",
                "",
                cx,
            ))
            .child(self.provider_input(
                editor,
                "omni.endpoint",
                "settings.providers.baseUrlLabel",
                "",
                cx,
            ));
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
    fn provider_llm(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.scope.provider_id();
        let p = self.p;
        let body = col().gap(dp(10.));
        if id == openless_core::siwc::PROVIDER_ID {
            return self.account_form(editor.siwc.as_ref(), cx);
        }
        if id == "codex_oauth" {
            return body.child(paragraph(
                self.t("settings.providers.codexOAuthNotice"),
                13.,
                p.muted,
            ));
        }
        let optional = editor
            .scope
            .descriptor()
            .is_some_and(|d| d.auth_requirement == AuthRequirement::EndpointModelOptionalApiKey);
        body.child(self.protocol_options(editor, cx))
            .child(self.provider_input(
                editor,
                "ark.api_key",
                if optional {
                    "settings.providers.apiKeyOptionalLabel"
                } else {
                    "settings.providers.apiKeyLabel"
                },
                "",
                cx,
            ))
            .child(self.provider_input(
                editor,
                "ark.endpoint",
                "settings.providers.baseUrlLabel",
                "",
                cx,
            ))
            .when(
                matches!(id, "custom" | "custom_responses" | "custom_messages"),
                |d| {
                    d.child(self.provider_input(
                        editor,
                        "ark.extra_headers",
                        "settings.providers.extraHeadersLabel",
                        "",
                        cx,
                    ))
                    .child(self.provider_input(
                        editor,
                        "ark.temperature",
                        "settings.providers.temperatureLabel",
                        "",
                        cx,
                    ))
                },
            )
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
        let options: Vec<(SharedString, bool)> = choices
            .iter()
            .map(|(value, label_text)| {
                let selected = current_choice
                    .is_some_and(|limit| editor::format_context_window_limit(limit) == *value);
                (label_text.clone(), selected)
            })
            .collect();
        let button_label = options
            .iter()
            .find(|(_, selected)| *selected)
            .map(|(label_text, _)| label_text.clone())
            .unwrap_or_else(|| match current_choice {
                Some(Some(minutes)) => self.lang.fmt(
                    "settings.providers.contextWindowMinutes",
                    &[("minutes", minutes.to_string())],
                ),
                _ => "—".into(),
            });
        let values: Vec<String> = choices.into_iter().map(|(value, _)| value).collect();
        let input = Input::new(field)
            .h(dp(37.))
            .rounded(radius::inner(radius::CARD, 16.))
            .text_size(dp(13.))
            .disabled(editor.blocked());
        let controls = row()
            .gap(dp(8.))
            .child(crate::access::input(
                div().min_w_0().flex_1().child(input),
                field,
                self.t("settings.providers.contextWindowLabel"),
                false,
                editor.blocked(),
            ))
            .child(self.picker(
                "context-window",
                button_label,
                options,
                cx,
                move |s, index, w, cx| {
                    s.set_context_window_choice(values[index].clone(), w, cx);
                },
            ));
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
                        body: effective_note.map(|note| {
                            div().pt(dp(5.)).child(paragraph(note, 12., p.muted))
                        }),
                    }),
            )
    }
    fn channel_fieldset(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        if editor.scope == Scope::Suite {
            return self
                .group_card("modal.serviceViews.deepseek")
                .gap(dp(12.))
                .child(paragraph(self.t("desktop.suite"), 13., self.p.muted))
                .child(self.provider_input(
                    editor,
                    "suite.key",
                    "settings.providers.apiKeyLabel",
                    "",
                    cx,
                ))
                .child(self.provider_pick(
                    editor,
                    "suite.voice",
                    "desktop.voice",
                    vec![
                        ("stella", self.t("desktop.stella")),
                        ("tide", self.t("desktop.tide")),
                    ],
                    "stella",
                    cx,
                ));
        }
        let p = self.p;
        let kind = editor.scope.provider_kind();
        let id = editor.scope.provider_id();
        let options = descriptors(kind)
            .iter()
            .filter(|d| {
                d.provider_type.as_str() == id
                    || kind != Provider::Asr
                    || selectable(d.provider_type.as_str())
            })
            .collect::<Vec<_>>();
        let names = options
            .iter()
            .map(|d| {
                (
                    self.provider_label(kind, d.provider_type.as_str()),
                    d.provider_type.as_str() == id,
                )
            })
            .collect();
        let picker = self.picker(
            "provider",
            self.provider_label(kind, id),
            names,
            cx,
            move |s, i, _, cx| {
                let ty = options[i].provider_type.as_str().to_owned();
                s.before_channel_change(Next::Provider(ty), cx);
            },
        );
        let fields = match kind {
            Provider::Asr => self.provider_asr(editor, cx),
            Provider::Llm => self.provider_llm(editor, cx),
            Provider::Omni => self.provider_omni(editor, cx),
        };
        let mut sheet = self
            .group_card("settings.channels.connectionTitle")
            .gap(dp(11.))
            .child(self.setting("settings.channels.providerLabel", "", picker))
            .when(kind != Provider::Omni, |d| {
                d.child(self.provider_input(
                    editor,
                    "name",
                    "settings.channels.nameLabel",
                    "settings.channels.nameHint",
                    cx,
                ))
            })
            .child(fields);
        let model = editor.scope.model_key();
        if editor.fields.contains_key(model) {
            let mut models = editor.models.clone();
            if models.is_empty()
                && let Some(descriptor) = editor.scope.descriptor()
            {
                models = descriptor.static_models.clone()
            }
            let current = editor.value(model, cx);
            sheet = sheet.child(self.provider_input(
                editor,
                model,
                "settings.providers.modelLabel",
                "",
                cx,
            ));
            let mut controls = row().gap(dp(8.)).justify_end();
            if !models.is_empty() {
                let entries = models
                    .iter()
                    .map(|m| (m.to_owned().into(), m == &current))
                    .collect::<Vec<_>>();
                let picker = self.picker(
                    "model-list",
                    self.t("settings.providers.presetListLabel"),
                    entries,
                    cx,
                    move |s, i, w, cx| s.set_channel_field(model, models[i].clone(), w, cx),
                );
                controls = controls.child(picker);
            }
            if !local_or_experimental(id) {
                let fetch_label = self.t("settings.providers.fetchModels");
                let fetch_name = self.t(if editor.pending {
                    "common.loading"
                } else {
                    "settings.providers.fetchModels"
                });
                controls = controls.child(
                    p.morph(
                        "models-fetch-morph",
                        p.control("models-fetch")
                            .bg(p.surface)
                            .named(fetch_name)
                            .when_else(
                                editor.pending,
                                |d| d.opacity(0.55).cursor_default(),
                                |d| {
                                    d.on_press(self.click(cx, |s, _, cx| {
                                        s.before_channel_change(Next::Models, cx);
                                    }))
                                },
                            ),
                        fetch_label,
                        p.text,
                    )
                    .busy(editor.pending),
                );
            }
            sheet = sheet.child(controls);
        }
        if kind != Provider::Asr && id != openless_core::siwc::PROVIDER_ID {
            sheet = sheet.child(self.switch_row(
                "/llmThinkingEnabled",
                "settings.providers.thinkingModeLabel",
                "settings.providers.thinkingModeHint",
                self.prefs.llm_thinking_enabled,
                cx,
            ));
        }
        if editor.scope.kind() == Some(Kind::Llm)
            && editor
                .fields
                .contains_key(openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT)
        {
            sheet = sheet.child(self.context_window_control(editor, cx));
        }
        let test = editor.scope.kind().is_none_or(|k| list::verifiable(k, id));
        let running = editor.scope.kind().is_some_and(|k| {
            self.settings
                .services
                .verifying
                .contains(&(k, editor.scope.id().unwrap().into()))
        });
        let hint = if provider_rules::is_realtime_omni_provider(id) {
            "settings.channels.validationHintRealtime"
        } else if kind == Provider::Omni {
            "settings.channels.validationHintOmni"
        } else {
            "settings.channels.validationHint"
        };
        let check_settled = self.t(if !test {
            "settings.channels.verificationUnavailable"
        } else {
            "settings.channels.verify"
        });
        let check_name = self.t(if !test {
            "settings.channels.verificationUnavailable"
        } else if running {
            "settings.channels.verifying"
        } else {
            "settings.channels.verify"
        });
        sheet
            .child(
                self.setting(
                    "settings.channels.validationTitle",
                    hint,
                    p.morph(
                        "channel-check-morph",
                        p.control("channel-check")
                            .bg(p.surface)
                            .named(check_name)
                            .when_else(
                                test && !running,
                                |d| {
                                    d.on_press(self.click(cx, |s, _, cx| {
                                        s.before_channel_change(Next::Test, cx);
                                    }))
                                },
                                |d| d.opacity(0.52).cursor_default(),
                            ),
                        check_settled,
                        p.text,
                    )
                    .busy(test && running),
                ),
            )
            .child(paragraph(
                self.t("settings.providers.credentialStorageNotice"),
                12.,
                p.muted,
            ))
    }
    pub(super) fn provider_form(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        self.bind_channel_inputs(w, cx);
        let p = self.p;
        let Some(editor) = self.settings.services.editor.as_ref() else {
            return self.group_card("").child(
                self.setting(
                    "settings.providers.readFailed",
                    "",
                    p.button("retry-provider", self.t("common.retry"))
                        .on_press(self.click(cx, |s, _, cx| s.services_enter(cx))),
                ),
            );
        };
        let channel = editor.scope.kind().is_some();
        let blocked = editor.blocked();
        let busy = blocked || editor.saving;
        let settled_save = self.t(if channel {
            "settings.channels.done"
        } else {
            "channelEditor.save"
        });
        let save_name = if busy {
            self.t("common.saving")
        } else {
            settled_save.clone()
        };
        let button = p
            .morph(
                ("save-provider", usize::from(channel)),
                p.solid("save-provider", p.ink)
                    .named(save_name)
                    .when_else(
                        !blocked,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                if channel {
                                    s.before_channel_change(Next::List, cx);
                                } else if s.channel_dirty() {
                                    s.flush_channel(cx)
                                }
                            }))
                        },
                        |d| d.opacity(0.5).cursor_default(),
                    ),
                settled_save,
                p.bg,
            )
            .pad_x(14.)
            .busy(busy);
        col()
            .gap(dp(13.))
            .child(self.channel_fieldset(editor, cx))
            .child(
                col()
                    .flex_shrink_0()
                    .child(crate::motion::Disclosure {
                        id: "provider-notice".into(),
                        body: Some(
                            div()
                                .w_full()
                                .min_h(dp(21.))
                                .flex_shrink_0()
                                .when_some(editor.notice.clone(), |d, (text, bad)| {
                                    let reset_account = editor.json_reset;
                                    d.child(
                                        row()
                                            .w_full()
                                            .gap(dp(10.))
                                            .child(
                                                paragraph(
                                                    text,
                                                    13.,
                                                    if bad { p.red } else { p.green },
                                                )
                                                .flex_1(),
                                            )
                                            .when_some(reset_account, |r, account| {
                                                r.child(
                                                    p.button(
                                                        "reset-advanced-json",
                                                        self.t("desktop.resetAdvancedJson"),
                                                    )
                                                    .on_press(self.click(cx, move |s, w, cx| {
                                                        if let Some(ed) =
                                                            s.settings.services.editor.as_mut()
                                                        {
                                                            ed.json_reset = None;
                                                            ed.notice = None;
                                                        }
                                                        s.set_channel_field(
                                                            account,
                                                            String::new(),
                                                            w,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                            }),
                                    )
                                }),
                        ),
                    })
                    .child(crate::motion::Disclosure {
                        id: "provider-problem".into(),
                        body: editor.problem.clone().map(|issue| {
                            row()
                                .pt(dp(8.))
                                .gap(dp(10.))
                                .child(paragraph(issue, 13., p.red).flex_1())
                                .child(
                                    p.button("retry-save", self.t("common.retry"))
                                        .on_press(self.click(cx, |s, _, cx| s.flush_channel(cx))),
                                )
                                .child(
                                    p.button("discard", self.t("desktop.discard")).on_press(
                                        self.click(cx, |s, w, cx| s.discard_channel(w, cx)),
                                    ),
                                )
                        }),
                    }),
            )
            .child(
                row()
                    .justify_between()
                    .gap(dp(12.))
                    .when(channel, |d| {
                        d.child(
                            p.button("delete-provider", self.t("settings.channels.delete"))
                                .text_color(p.red)
                                .on_press(
                                    self.click(cx, |s, w, cx| s.confirm_delete_channel(w, cx)),
                                ),
                        )
                    })
                    .when(!self.setup_open(), |d| {
                        d.child(div().flex_1())
                            .child(label(self.t("modal.autoSaveHint"), 12., p.muted))
                            .child(button)
                    }),
            )
    }
}
fn local_or_experimental(id: &str) -> bool {
    list::local(id) || id.starts_with("experimental-")
}
