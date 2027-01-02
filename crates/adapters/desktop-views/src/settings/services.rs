use super::*;
mod account;
mod advanced;
use openless_facade::{
    credentials::{CredentialRef, ProtectedInput},
    providers::*,
};

#[derive(Default)]
pub(super) struct Services {
    selected_role: Option<ProviderRole>,
    draft: Option<Editor>,
    verifying: Option<ChannelId>,
    passed: Option<ChannelId>,
}
struct Editor {
    base: ProviderConfiguration,
    channel: Channel,
    models: Vec<ProviderModel>,
    auth: Auth,
    expanded: bool,
    login: account::Login,
    credentials: Credentials,
    generation: u64,
    pending: Option<OperationId>,
    pending_save: bool,
    grant: Option<CredentialRef>,
}
#[derive(Default)]
struct Credentials {
    primary: String,
    second: String,
    app: String,
}
impl Credentials {
    fn incomplete(&self, auth: Auth, cloud: &CloudChannel, enabled: bool) -> bool {
        if matches!(auth, Auth::Local | Auth::OAuth) {
            return false;
        }
        if self.primary.is_empty() && self.second.is_empty() && self.app.is_empty() {
            return enabled && auth != Auth::Optional && cloud.credential.is_none();
        }
        self.primary.trim().is_empty()
            || ((auth == Auth::TencentCloud
                || (auth == Auth::Volcengine && cloud.advanced.volc_dual_auth))
                && self.second.trim().is_empty())
            || (matches!(auth, Auth::TencentCloud | Auth::Xfyun) && self.app.trim().is_empty())
    }
    fn secret(
        &self,
        auth: Auth,
        dual: bool,
        resource_id: Option<String>,
    ) -> Option<ProviderSecret> {
        if self.primary.is_empty() && self.second.is_empty() {
            return None;
        }
        let protect = |v: &str| ProtectedInput(v.as_bytes().into());
        let primary = protect(&self.primary);
        Some(match auth {
            Auth::Volcengine if dual => ProviderSecret::Volcengine {
                app_key: primary,
                access_key: protect(&self.second),
                resource_id,
            },
            Auth::TencentCloud => ProviderSecret::TencentCloud {
                app_id: self.app.clone(),
                secret_id: primary,
                secret_key: protect(&self.second),
            },
            Auth::Xfyun => ProviderSecret::Xfyun {
                app_id: self.app.clone(),
                api_key: primary,
            },
            Auth::Local | Auth::OAuth => return None,
            _ => ProviderSecret::ApiKey(primary),
        })
    }
}
fn preset_name(service: &str, role: ProviderRole) -> Option<&'static str> {
    use ProviderRole::*;
    Some(match (role, service) {
        (_, "chatgpt_siwc") => "chatgptSiwc",
        (_, "codex_oauth") => "codexOAuth",
        (Asr, "volcengine") => "asrVolcengine",
        (Asr, "bailian") => "asrBailian",
        (Asr, "bailian-qwen3-realtime") => "asrBailianQwen3",
        (Asr, "bailian-funasr-flash") => "asrBailianFunAsrFlash",
        (Asr, "siliconflow") => "asrSiliconflow",
        (Asr, "stepfun") => "asrStepfun",
        (Asr, "zhipu") => "asrZhipu",
        (Asr, "minimax") => "asrMinimax",
        (Asr, "groq") => "asrGroq",
        (Asr, "whisper" | "openai") => "asrWhisper",
        (Asr, "openrouter") => "asrOpenrouter",
        (Asr, "zenmux") => "asrZenmux",
        (Asr, "openai-compatible") => "asrOpenAiCompatible",
        (Asr, "mimo") => "asrXiaomiMimo",
        (Asr, "iflytek" | "xfyun") => "asrIflytek",
        (Asr, "tencent-cloud") => "asrTencentCloud",
        (Asr, "gemini") => "asrGemini",
        (Asr, "elevenlabs") => "asrElevenLabs",
        (Omni, "openai") => "omniOpenai",
        (Omni, "openai-realtime") => "omniOpenaiRealtime",
        (Omni, "dashscope") => "omniDashscope",
        (Omni, "dashscope-realtime") => "omniDashscopeRealtime",
        (Omni, "dashscope-realtime-legacy") => "omniDashscopeRealtimeLegacy",
        (Omni, "gemini") => "omniGemini",
        (_, "lmstudio") => "lmstudio",
        (_, "gemini") => "gemini",
        (_, "ark") => "ark",
        (_, "openai") => "openai",
        (_, "deepseek") => "deepseek",
        (_, "siliconflow") => "siliconflow",
        (_, "atlascloud") => "atlascloud",
        (_, "cometapi") => "cometapi",
        (_, "mimo") => "mimo",
        (_, "openrouter-free") => "openrouterFree",
        (_, "requesty") => "requesty",
        (_, "api-route") => "apiRoute",
        (_, "orcarouter") => "orcarouter",
        (_, "alibaba-coding") => "alibabaCoding",
        (_, "coding-plan-x") => "codingPlanX",
        (_, "minimax") => "minimax",
        (_, "stepfun") => "stepfun",
        (_, "opencode") => "opencode",
        (_, "tencent-token-hub") => "tencentTokenHub",
        (_, "custom") => "custom",
        (_, "custom-chat-completions") => "customChatCompletions",
        (_, "custom-responses") => "customResponses",
        (_, "custom-messages") => "customMessages",
        _ => return None,
    })
}
impl Desktop {
    pub(crate) fn provider_title(&self, service: &str, role: ProviderRole) -> String {
        preset_name(service, role).map_or_else(
            || service.to_owned(),
            |key| self.t(&format!("settings.providers.presets.{key}")),
        )
    }
}
fn role_key(role: ProviderRole) -> &'static str {
    match role {
        ProviderRole::Asr => "settings.channels.asrTitle",
        ProviderRole::LanguageModel => "settings.channels.llmTitle",
        ProviderRole::Omni => "settings.providers.omniTitle",
        ProviderRole::DeepSeekUnified => "modal.serviceViews.deepseek",
        ProviderRole::Tts => "ledger.tts",
    }
}
fn cloud(preset: Descriptor) -> CloudChannel {
    CloudChannel {
        advanced: Default::default(),
        service: ServiceId(preset.service.into()),
        endpoint: preset.endpoint.map(str::to_owned),
        model: preset.model.map(|v| ProviderModelId(v.into())),
        credential: None,
    }
}
impl Desktop {
    pub(crate) fn change_configuration(&mut self, edit: impl FnOnce(&mut ProviderConfiguration)) {
        if let Some(state) = &self.providers {
            let mut config = state.configuration.clone();
            edit(&mut config);
            self.command(Command::Providers(ProviderCommand::SaveConfiguration(
                config,
            )));
        }
    }
    pub(crate) fn set_pipeline(&mut self, v: Pipeline) {
        self.change_configuration(|p| p.pipeline = v)
    }
    fn move_channel(&mut self, expected_revision: Revision, channel: ChannelId, target: ChannelId) {
        self.command(Command::Providers(ProviderCommand::MoveChannel {
            expected_revision,
            channel,
            target,
        }));
    }
    fn drop_channel(
        &mut self,
        expected_revision: Revision,
        role: ProviderRole,
        channel: ChannelId,
        target_id: Id,
    ) {
        let target = self
            .providers
            .iter()
            .flat_map(|p| &p.configuration.channels)
            .find(|c| c.role == role && identity(("channel", c.id)) == target_id)
            .map(|v| v.id);
        if let Some(to) = target {
            self.move_channel(expected_revision, channel, to)
        }
    }
    fn probe(&mut self, id: ChannelId) {
        self.settings.services.verifying = Some(id);
        self.start_tracked(
            Command::Providers(ProviderCommand::Probe(id)),
            |d| d.settings.services.verifying = None,
            |_, _| {},
            move |d, _, result| {
                d.settings.services.verifying = None;
                match result {
                    Ok(_) => {
                        d.settings.services.passed = Some(id);
                        d.notice("settings.providers.validateSuccess")
                    }
                    Err(error) => {
                        d.settings.services.passed = None;
                        d.operation_error(error)
                    }
                }
            },
        );
    }
    pub(crate) fn open_service_role(&mut self, role: ProviderRole) {
        self.open_services();
        let role = if self
            .providers
            .as_ref()
            .is_some_and(|p| p.configuration.pipeline == Pipeline::DeepSeekUnified)
        {
            ProviderRole::DeepSeekUnified
        } else {
            role
        };
        self.settings.services.selected_role = Some(role);
        self.focus = Some(identity(("add", role_key(role))));
    }
    fn roles(pipeline: Pipeline) -> &'static [ProviderRole] {
        match pipeline {
            Pipeline::Traditional => &[ProviderRole::Asr, ProviderRole::LanguageModel],
            Pipeline::Multimodal => &[ProviderRole::Omni],
            Pipeline::DeepSeekUnified => &[ProviderRole::DeepSeekUnified, ProviderRole::Tts],
        }
    }
    pub(crate) fn new_service(&mut self) {
        if let Some(config) = self.providers.as_ref().map(|p| &p.configuration) {
            let roles = Self::roles(config.pipeline);
            if let Some(role) = self
                .settings
                .services
                .selected_role
                .filter(|r| roles.contains(r))
                .or_else(|| roles.first().copied())
            {
                self.channel_dialog(None, role)
            }
        }
    }
    pub(super) fn service_list(&self, u: &Ui) -> Vec<Control> {
        let Some(config) = self.providers.as_ref().map(|p| &p.configuration) else {
            return vec![u.loading()];
        };
        let mut body = vec![u.card(vec![
            u.picker(
                "settings.providers.pipelineModeLabel",
                vec![
                    (
                        Pipeline::Traditional,
                        u.t("settings.providers.pipelineModeTraditional"),
                    ),
                    (
                        Pipeline::Multimodal,
                        u.t("settings.providers.pipelineModeMultimodal"),
                    ),
                    (
                        Pipeline::DeepSeekUnified,
                        u.t("settings.providers.pipelineModeDeepseek"),
                    ),
                ],
                &config.pipeline,
                Self::set_pipeline,
            ),
            u.hint("settings.providers.pipelineModeHint"),
        ])];
        for &role in Self::roles(config.pipeline) {
            let label = role_key(role);
            let mut channels = config
                .channels
                .iter()
                .filter(|c| c.role == role)
                .collect::<Vec<_>>();
            channels.sort_by_key(|c| c.priority);
            let mut rows = vec![
                u.row(vec![
                    u.heading(label).grow(),
                    u.icon(("add", label), "settings.channels.add", "plus", move |d| {
                        d.channel_dialog(None, role)
                    }),
                ]),
                u.hint("settings.channels.orderHint"),
            ];
            if channels.is_empty() {
                rows.push(u.hint("emptyStates.firstUse.channelsTitle"))
            }
            for (i, c) in channels.iter().enumerate() {
                let id = c.id;
                let enabled = c.enabled;
                let model = match &c.target {
                    ChannelTarget::Cloud(cloud) => cloud
                        .model
                        .as_ref()
                        .map(|v| v.0.clone())
                        .unwrap_or_else(|| u.t("settings.channels.modelNotSet")),
                    ChannelTarget::LocalAsr { model } => model.0.clone(),
                };
                let revision = config.revision;
                let heading = u.text(&c.name, 14., Weight::Medium, u.p.ink);
                let model = u.text(model, 12., Weight::Regular, u.p.muted);
                let channel = u
                    .live(
                        ("channel", id),
                        &c.name,
                        Kind::ActionGroup(Axis::Column, vec![heading, model]),
                        move |d, event| match event {
                            Intent::Move(_, target) => d.drop_channel(revision, role, id, target),
                            Intent::Activate(_) => d.channel_dialog(Some(id), role),
                            _ => {}
                        },
                    )
                    .gap(3.)
                    .pad(6., 8.)
                    .round(8.)
                    .grow()
                    .style(|l| l.reorder = Some(identity(("priority", label))));
                let mut row = vec![
                    channel,
                    u.tap(
                        ("enabled", id),
                        u.t(if enabled {
                            "settings.channels.enabled"
                        } else {
                            "settings.channels.disabled"
                        }),
                        Kind::Toggle(enabled),
                        move |d| {
                            d.change_configuration(|cfg| {
                                if let Some(item) = cfg.channels.iter_mut().find(|c| c.id == id) {
                                    item.enabled = !enabled
                                }
                            })
                        },
                    )
                    .width(120.),
                ];
                if self.settings.services.passed == Some(id) {
                    row.push(u.passive(u.t("settings.channels.passed"), Kind::Tag(Tone::Success)))
                }
                for (other, key, icon) in [
                    (
                        i.checked_sub(1).and_then(|n| channels.get(n)),
                        "uiRefinement.moveUp",
                        "up",
                    ),
                    (channels.get(i + 1), "uiRefinement.moveDown", "down"),
                ] {
                    if let Some(other) = other {
                        let other = other.id;
                        row.push(u.icon((key, id), key, icon, move |d| {
                            d.move_channel(revision, id, other)
                        }));
                    }
                }
                let verifying = self.settings.services.verifying;
                row.push(
                    u.tap(
                        ("verify", id),
                        u.t(if verifying == Some(id) {
                            "settings.channels.verifying"
                        } else {
                            "settings.channels.verify"
                        }),
                        Kind::Button(Button::Secondary),
                        move |d| d.probe(id),
                    )
                    .active_if(verifying.is_none()),
                );
                row.push(
                    u.icon(("edit", id), "settings.channels.edit", "pencil", move |d| {
                        d.channel_dialog(Some(id), role)
                    }),
                );
                row.push(u.icon(("remove", id), "common.delete", "trash", move |d| {
                    d.confirm("common.delete", "settings.channels.removeHint", move |d| {
                        d.change_configuration(|c| c.channels.retain(|v| v.id != id))
                    })
                }));
                rows.push(u.row(row).wrap())
            }
            body.push(u.card(rows))
        }
        body.push(u.button("localAsr.title", Button::Secondary, |d| {
            d.settings_route(Models)
        }));
        body
    }
    pub(super) fn clear_channel_editor(&mut self) {
        self.discard_login();
        if let Some(editor) = self.settings.services.draft.take()
            && let Some(operation) = editor.pending
        {
            self.command(Command::Cancel(operation))
        }
    }
    pub(crate) fn channel_dialog(&mut self, id: Option<ChannelId>, role: ProviderRole) {
        self.settings.services.selected_role = Some(role);
        let Some(base) = self.providers.as_ref().map(|p| p.configuration.clone()) else {
            return;
        };
        let existing = base.channels.iter().find(|c| Some(c.id) == id).cloned();
        let channel = if let Some(channel) = existing {
            channel
        } else {
            let Some(descriptor) = self
                .catalog
                .iter()
                .find(|p| p.role == role && p.supports_cloud())
                .copied()
            else {
                self.error("settings.channels.verificationUnavailable");
                return;
            };
            let mut id = ChannelId(self.new_id());
            while base.channels.iter().any(|c| c.id == id) {
                id = ChannelId(self.new_id())
            }
            Channel {
                id,
                name: self.provider_title(descriptor.service, role),
                role,
                target: ChannelTarget::Cloud(cloud(descriptor)),
                enabled: true,
                priority: u16::MAX,
            }
        };
        let auth = match &channel.target {
            ChannelTarget::Cloud(v) => self
                .catalog
                .iter()
                .find(|p| p.role == role && p.service == v.service.0)
                .map_or(Auth::ApiKey, |p| p.auth),
            ChannelTarget::LocalAsr { .. } => Auth::Local,
        };
        self.settings.services.draft = Some(Editor {
            base,
            channel,
            models: vec![],
            auth,
            expanded: false,
            login: Default::default(),
            credentials: Default::default(),
            generation: self.new_id(),
            pending: None,
            pending_save: false,
            grant: None,
        });
        self.dialog_with_cancel(
            if id.is_some() {
                "settings.channels.editTitle"
            } else {
                "settings.channels.createTitle"
            },
            Self::channel_form,
            Self::clear_channel_editor,
        );
        if auth == Auth::OAuth
            && let Some(id) = id
        {
            self.account(ProviderCommand::Account(id))
        }
    }
    fn editor(&mut self, edit: impl FnOnce(&mut Editor)) {
        if let Some(editor) = &mut self.settings.services.draft {
            edit(editor)
        }
    }
    fn discard_login(&mut self) {
        self.cancel_login();
        if let Some(grant) = self
            .settings
            .services
            .draft
            .as_mut()
            .and_then(|e| e.grant.take())
        {
            self.command(Command::Providers(ProviderCommand::DiscardSignIn(grant)))
        }
    }
    fn change_editor(&mut self, edit: impl FnOnce(&mut Editor)) {
        self.cancel_login();
        let generation = self.new_id();
        if let Some(e) = self.settings.services.draft.as_mut() {
            e.generation = generation;
            e.pending_save = false;
            let op = e.pending.take();
            edit(e);
            if let Some(id) = op {
                self.command(Command::Cancel(id))
            }
        }
    }
    fn cloud_editor(&mut self, edit: impl FnOnce(&mut CloudChannel)) {
        self.change_editor(|e| {
            if let ChannelTarget::Cloud(c) = &mut e.channel.target {
                edit(c)
            }
        })
    }
    fn channel_form(&self, u: &Ui) -> Vec<Control> {
        let Some(e) = &self.settings.services.draft else {
            return vec![];
        };
        let mut fields = vec![
            u.field("settings.channels.nameLabel", &e.channel.name, |d, v| {
                d.change_editor(|e| e.channel.name = v)
            }),
        ];
        if let ChannelTarget::Cloud(c) = &e.channel.target {
            let options = self
                .catalog
                .iter()
                .filter(|p| p.role == e.channel.role && p.supports_cloud())
                .map(|p| (*p, self.provider_title(p.service, p.role)))
                .collect::<Vec<_>>();
            let index = options.iter().position(|(p, _)| p.service == c.service.0);
            fields.push(u.choice(
                "preset",
                "settings.channels.providerLabel",
                options,
                index,
                |d, p| {
                    d.discard_login();
                    d.change_editor(|e| {
                        e.login = Default::default();
                        e.channel.target = ChannelTarget::Cloud(cloud(p));
                        e.auth = p.auth;
                        e.expanded = false;
                        e.models.clear();
                        e.credentials = Default::default();
                    })
                },
            ));
            if e.auth == Auth::OAuth {
                fields.extend(self.account_fields(u, e, c));
            } else {
                fields.push(u.field(
                    "settings.providers.baseUrlLabel",
                    c.endpoint.as_deref().unwrap_or_default(),
                    |d, v| {
                        d.change_editor(|e| {
                            if let ChannelTarget::Cloud(c) = &mut e.channel.target {
                                c.endpoint = (!v.is_empty()).then_some(v);
                                c.credential = None
                            }
                            e.credentials = Default::default();
                            e.models.clear();
                        })
                    },
                ));
            }
            if e.auth == Auth::Volcengine {
                fields.push(u.picker(
                    "settings.providers.volcengineServiceLabel",
                    vec![
                        (false, u.t("settings.providers.volcengineServiceStandard")),
                        (true, u.t("settings.providers.agentPlan")),
                    ],
                    &c.advanced.volc_agent_plan,
                    |d, v| {
                        d.change_editor(|e| {
                            e.credentials = Default::default();
                            e.models.clear();
                            if let ChannelTarget::Cloud(c) = &mut e.channel.target {
                                c.advanced.volc_dual_auth = false;
                                c.advanced.volc_agent_plan = v;
                                c.credential = None
                            }
                        })
                    },
                ));
                if c.advanced.volc_agent_plan {
                    fields.push(u.hint("settings.providers.volcengineAgentPlanNote"))
                }
            }
            if e.auth == Auth::Volcengine && !c.advanced.volc_agent_plan {
                fields.push(u.picker(
                    "settings.providers.volcengineAuthModeLabel",
                    vec![
                        (false, u.t("settings.providers.volcengineAuthModeApiKey")),
                        (true, u.t("settings.providers.volcengineAuthModeAppIdToken")),
                    ],
                    &c.advanced.volc_dual_auth,
                    |d, v| {
                        d.change_editor(|e| {
                            e.credentials = Default::default();
                            e.models.clear();
                            if let ChannelTarget::Cloud(c) = &mut e.channel.target {
                                c.advanced.volc_dual_auth = v;
                                c.credential = None
                            }
                        })
                    },
                ))
            }
            if matches!(e.auth, Auth::TencentCloud | Auth::Xfyun) {
                fields.push(u.field(
                    "settings.providers.appIdLabel",
                    &e.credentials.app,
                    |d, v| d.change_editor(|e| e.credentials.app = v),
                ));
            }
            if !matches!(e.auth, Auth::Local | Auth::OAuth) {
                let key = match e.auth {
                    _ if c.controls(e.channel.role).realtime
                        && c.advanced.realtime.auth_mode == RealtimeAuthMode::Headers =>
                    {
                        "settings.providers.secureHeaders"
                    }
                    Auth::Volcengine if c.advanced.volc_dual_auth => {
                        "settings.providers.volcengineAppKeyLabel"
                    }
                    Auth::TencentCloud => "settings.providers.tencentCloudSecretIdLabel",
                    _ => "settings.providers.apiKeyLabel",
                };
                fields.push(u.editor(
                    "primary",
                    key,
                    &e.credentials.primary,
                    Field::Secret,
                    |d, v| d.change_editor(|e| e.credentials.primary = v),
                ));
                if c.advanced.volc_dual_auth || e.auth == Auth::TencentCloud {
                    let key = if e.auth == Auth::Volcengine {
                        "settings.providers.volcengineAccessKeyLabel"
                    } else {
                        "settings.providers.tencentCloudSecretKeyLabel"
                    };
                    fields.push(u.editor(
                        "secondary",
                        key,
                        &e.credentials.second,
                        Field::Secret,
                        |d, v| d.change_editor(|e| e.credentials.second = v),
                    ));
                }
                if e.auth == Auth::Volcengine && !c.advanced.volc_agent_plan {
                    fields.push(u.field(
                        "settings.providers.resourceIdLabel",
                        c.advanced.volc_resource_id.as_deref().unwrap_or_default(),
                        |d, v| {
                            d.cloud_editor(|c| {
                                c.advanced.volc_resource_id = (!v.is_empty()).then_some(v)
                            })
                        },
                    ))
                }
                fields.push(u.hint("settings.providers.credentialStorageNotice"));
                if e.credentials.incomplete(e.auth, c, e.channel.enabled) {
                    fields.push(u.hint("settings.providers.reenterCredential"))
                }
            }
            fields.extend(self.channel_advanced(u, e, c));
            if e.auth != Auth::OAuth {
                fields.push(
                    u.row(vec![
                        u.button("settings.channels.testConnection", Button::Secondary, |d| {
                            d.run_draft(DraftAction::Probe)
                        }),
                        u.button("settings.providers.fetchModels", Button::Secondary, |d| {
                            d.run_draft(DraftAction::ListModels)
                        }),
                    ])
                    .wrap(),
                );
            }
            if !e.models.is_empty() {
                let options = e
                    .models
                    .iter()
                    .map(|m| (Some(m.id.clone()), m.name.clone()))
                    .collect();
                fields.push(
                    u.picker(
                        "settings.providers.modelLabel",
                        options,
                        &c.model,
                        |d, v| d.cloud_editor(|c| c.model = v),
                    )
                    .active_if(!e.authorizing()),
                );
            }
            if e.auth != Auth::OAuth {
                fields.push(u.field(
                    "settings.providers.customModelLabel",
                    c.model.as_ref().map_or("", |m| &m.0),
                    |d, v| {
                        d.cloud_editor(|c| c.model = (!v.is_empty()).then_some(ProviderModelId(v)))
                    },
                ));
            }
            let service = c.service.0.clone();
            fields.push(u.tap(
                "provider-docs",
                u.fmt(
                    "settings.channels.providerDocs",
                    &[("provider", self.provider_title(&service, e.channel.role))],
                ),
                Kind::Button(Button::Ghost),
                move |d| {
                    d.effects
                        .push(Effect::OpenLink(Link::Service(service.clone())))
                },
            ));
        } else {
            fields.push(u.button(
                "settings.channels.localModelManaged",
                Button::Secondary,
                |d| {
                    d.cancel_dialog();
                    d.settings_route(Models)
                },
            ))
        }
        if e.pending_save && e.auth == Auth::OAuth {
            fields = fields.into_iter().map(|c| c.active_if(false)).collect();
        }
        fields.push(u.footer(vec![
                u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                u.button("settings.channels.done", Button::Primary, |d| {
                    d.run_draft(DraftAction::Save)
                })
                .active_if(e.can_save()),
            ]));
        fields
    }
    fn draft_current(&self, generation: u64) -> bool {
        self.settings
            .services
            .draft
            .as_ref()
            .is_some_and(|e| e.generation == generation)
    }
    fn run_draft(&mut self, action: DraftAction) {
        if matches!(action, DraftAction::Save)
            && let Some(e) = self.settings.services.draft.as_ref()
            && let ChannelTarget::Cloud(c) = &e.channel.target
            && e.credentials.incomplete(e.auth, c, e.channel.enabled)
        {
            self.error("settings.providers.reenterCredential");
            return;
        }
        self.change_editor(|_| {});
        let Some(e) = &mut self.settings.services.draft else {
            return;
        };
        let generation = e.generation;
        let saving = matches!(action, DraftAction::Save);
        e.pending_save = saving;
        let command = Command::ChannelDraft {
            action,
            expected_revision: e.base.revision,
            channel: e.channel.clone(),
            secret: match &e.channel.target {
                ChannelTarget::Cloud(c) => e.credentials.secret(
                    e.auth,
                    c.advanced.volc_dual_auth,
                    c.advanced.volc_resource_id.clone(),
                ),
                _ => None,
            },
        };
        self.start_tracked(
            command,
            move |d| {
                if d.draft_current(generation) {
                    d.editor(|e| {
                        e.pending_save = false;
                        e.credentials = Default::default()
                    })
                }
            },
            move |d, id| {
                if d.draft_current(generation) {
                    d.editor(|e| e.pending = Some(id))
                } else {
                    d.command(Command::Cancel(id))
                }
            },
            move |d, _, result| {
                if !d.draft_current(generation) {
                    return;
                }
                d.editor(|e| {
                    e.pending = None;
                    e.pending_save = false;
                });
                match result {
                    Ok(_) if saving => {
                        d.editor(|e| e.grant = None);
                        d.cancel_dialog();
                        d.notice("common.saved")
                    }
                    Ok(OperationOutput::ProviderModels(models)) => d.editor(|e| e.models = models),
                    Ok(_) => d.notice("settings.providers.validateSuccess"),
                    Err(error) => {
                        if saving {
                            d.retire_failed_grant();
                        }
                        d.editor(|e| e.credentials = Default::default());
                        d.operation_error(error)
                    }
                }
            },
        )
    }
}
