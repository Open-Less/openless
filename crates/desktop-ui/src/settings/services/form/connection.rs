use super::*;

impl Workspace {
    pub(super) fn channel_fieldset(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        if editor.draft.scope() == &Scope::Suite {
            return self
                .group_card("modal.serviceViews.deepseek")
                .gap(dp(12.))
                .child(self.documentation_links(editor, cx))
                .child(paragraph(self.t("desktop.suite"), 13., self.p.muted))
                .child(
                    crate::ui::SemanticText::model(openless_core::deepseek_suite::MODEL).label(
                        self.p,
                        13.,
                        FontWeight::MEDIUM,
                        self.p.text,
                    ),
                )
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
        let kind = editor.draft.scope().provider_kind();
        let id = editor.draft.scope().provider_id();
        let options = DESKTOP.choices(editor.draft.scope());
        let names = options
            .iter()
            .map(|d| {
                (
                    self.provider_label(kind, d.provider_type.as_str()),
                    d.provider_type.as_str() == id,
                )
            })
            .collect();
        let picker = self.dropdown(
            crate::ui::Dropdown::new("provider", self.provider_label(kind, id), names),
            cx.weak_entity(),
            move |s, i, _, cx| {
                let ty = options[i].provider_type.as_str().to_owned();
                s.before_channel_change(Next::Provider(ty), cx);
            },
        );
        let fields = match kind {
            Provider::Asr => self.provider_asr(editor, cx),
            Provider::Llm => self.provider_llm(editor, cx),
            Provider::Omni => self.api_key_input(editor, "omni.api_key", cx),
        };
        let capabilities = editor.draft.scope().capabilities();
        let chinese = self.lang.code.starts_with("zh");
        let mut sheet = self
            .group_card("")
            .gap(dp(14.))
            .child(
                col()
                    .gap(dp(6.))
                    .child(self.setting("settings.channels.providerLabel", "", picker))
                    .when(!capabilities.is_empty(), |d| {
                        d.child(row().flex_wrap().gap(dp(6.)).children(
                            capabilities.into_iter().map(|cap| {
                                crate::ui::UiBadge::new(
                                    p,
                                    view_model::capability_label(cap, chinese),
                                )
                                .tone(crate::ui::StatusTone::Neutral)
                            }),
                        ))
                    })
                    .child(self.documentation_links(editor, cx)),
            )
            .child(fields)
            .when(editor.endpoint_in_form, |d| {
                d.child(self.endpoint_input(editor, cx))
            });
        let model = editor.draft.scope().model_key();
        if editor.fields.contains_key(model) {
            sheet = sheet.child(self.provider_input(
                editor,
                model,
                "settings.providers.modelLabel",
                "",
                cx,
            ));
        }
        sheet
            .child(self.test_connection(editor, cx))
            .child(p.divider())
            .child(self.advanced_channel(editor, cx))
    }

    pub(super) fn model_controls(
        &self,
        mut controls: Div,
        editor: &Editor,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let model = editor.draft.scope().model_key();
        let models = editor.draft.scope().model_choices(&editor.models);
        let current = editor.value(model, cx);
        if !models.is_empty() {
            let entries = models
                .iter()
                .map(|m| (m.to_owned().into(), m == &current))
                .collect::<Vec<_>>();
            let count_label = format!(
                "{} ({})",
                self.t("settings.providers.presetListLabel"),
                models.len()
            );
            let picker = self.dropdown(
                crate::ui::Dropdown::new("model-list", count_label, entries),
                cx.weak_entity(),
                move |s, i, w, cx| s.set_channel_field(model, models[i].clone(), w, cx),
            );
            controls = controls.child(div().min_w_0().max_w(relative(0.32)).child(picker));
        }
        if editor.draft.scope().allows_model_fetch() {
            let fetch_label = self.t("settings.providers.fetchModels");
            let fetch_name = self.t(if editor.activity == Some(Activity::Models) {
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
                            editor.blocked(),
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
                .busy(editor.activity == Some(Activity::Models)),
            );
        }
        controls
    }

    fn test_connection(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let p = self.p;
        let kind = editor.draft.scope().provider_kind();
        let id = editor.draft.scope().provider_id();
        let test = editor
            .draft
            .scope()
            .kind()
            .is_none_or(|k| DESKTOP.verifiable(k, id));
        let running = editor.activity == Some(Activity::Test)
            || editor.draft.scope().kind().is_some_and(|k| {
                self.settings
                    .services
                    .verifying
                    .contains(&(k, editor.draft.scope().id().unwrap().into()))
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
            "settings.channels.testConnection"
        });
        let check_name = self.t(if !test {
            "settings.channels.verificationUnavailable"
        } else if running {
            "settings.channels.verifying"
        } else {
            "settings.channels.testConnection"
        });
        col()
            .w_full()
            .gap(dp(8.))
            .p(dp(12.))
            .rounded(radius::md())
            .bg(p.bg)
            .border_1()
            .border_color(p.hairline())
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
                                test && !running && !editor.blocked(),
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
            .when_some(editor.test_result.clone(), |d, (message, bad)| {
                let (fg, bg) = p.tone_colors(if bad {
                    crate::ui::StatusTone::Danger
                } else {
                    crate::ui::StatusTone::Success
                });
                d.child(
                    row()
                        .gap(dp(8.))
                        .px(dp(10.))
                        .py(dp(8.))
                        .rounded(radius::sm())
                        .bg(bg)
                        .items_start()
                        .child(icon(if bad { "x" } else { "check" }, 14., fg))
                        .child(paragraph(message, 12.5, fg).flex_1()),
                )
            })
    }
    fn provider_asr(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.draft.scope().provider_id();
        let body = col().gap(dp(12.));
        let p = self.p;
        match id {
            "volcengine" => {
                let (service, auth) = editor.volcengine_auth(cx);
                if auth == provider_settings::VolcengineAuthMode::ApiKey {
                    col().child(self.provider_input(
                        editor,
                        "volcengine.api_key",
                        "settings.providers.volcengineApiKeyLabel",
                        if service == provider_settings::VolcengineService::AgentPlan {
                            "settings.providers.volcengineAgentPlanNote"
                        } else {
                            "settings.providers.volcengineApiKeyNote"
                        },
                        cx,
                    ))
                } else {
                    col()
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
                }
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
                .draft
                .scope()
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
            _ => self.api_key_input(editor, "asr.api_key", cx),
        }
    }
    fn provider_llm(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let id = editor.draft.scope().provider_id();
        let p = self.p;
        let body = col().gap(dp(10.));
        if id == openless_core::siwc::PROVIDER_ID {
            return self.account_form(editor.draft.siwc.as_ref(), cx);
        }
        if id == "codex_oauth" {
            return body.child(paragraph(
                self.t("settings.providers.codexOAuthNotice"),
                13.,
                p.muted,
            ));
        }
        self.api_key_input(editor, "ark.api_key", cx)
    }

    fn api_key_input(&self, editor: &Editor, key: &'static str, cx: &Context<Self>) -> Div {
        let scope = editor.draft.scope();
        let optional = scope.api_key_optional(
            &editor.value(scope.endpoint_key(), cx),
            &editor.value("omni.realtime_options", cx),
        );
        self.provider_input(
            editor,
            key,
            if optional {
                "settings.providers.apiKeyOptionalLabel"
            } else {
                "settings.providers.apiKeyLabel"
            },
            "",
            cx,
        )
    }
}
