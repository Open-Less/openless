use super::*;
use gpui_component::input::InputState;
use openless_core::web_search::SearchProvider;

#[derive(Clone)]
pub(super) enum Field {
    Port,
    Number {
        key: &'static str,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        apply: std::sync::Arc<dyn Fn(&mut UserPreferences, i32) + Send + Sync>,
    },
    Wake,
    Finish,
    Prompt,
    Keywords,
    Script,
    Server,
    Search(SearchProvider),
    ForgetExpression,
}

pub(super) struct Editor {
    field: Field,
    value: gpui::Entity<InputState>,
    secret: Option<gpui::Entity<InputState>>,
    operation: Option<u64>,
}

impl Field {
    fn title(&self) -> &'static str {
        match self {
            Self::Port => "settings.remoteInput.portLabel",
            Self::Number { key, .. } => *key,
            Self::Wake => "settings.recording.voiceActivationWakePhrase",
            Self::Finish => "settings.recording.voiceActivationFinishPhrase",
            Self::Prompt => "settings.selectionWorkspace.editSystemPrompt",
            Self::Keywords => "settings.selectionWorkspace.editKeywords",
            Self::Script => "settings.recording.polishStrategyEditorTitle",
            Self::Server => "cloudSyncE2ee.customServerOrigin",
            Self::Search(_) => "settings.advancedPages.webSearchTitle",
            Self::ForgetExpression => "settings.expressionLearning.clear",
        }
    }
}

impl Desktop {
    pub(super) fn edit_setting(&self, field: Field, cx: &Context<Self>) -> Div {
        let title = field.title();
        let danger = matches!(field, Field::ForgetExpression);
        self.setting_row(title).child(self.ol_icon_button(
            title,
            if danger { "trash" } else { "pencil" },
            self.t(title),
            if danger {
                ButtonVariant::DangerGhost
            } else {
                ButtonVariant::Secondary
            },
            ButtonSize::Sm,
            cx,
            move |view, window, cx| view.begin_settings_editor(field.clone(), window, cx),
        ))
    }

    pub(super) fn begin_settings_editor(
        &mut self,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        self.cancel_capture(cx);
        self.notice = None;
        let p = self.backend.get_preferences();
        let text = match &field {
            Field::Port => p.remote_input_port.to_string(),
            Field::Number { value, .. } => value.to_string(),
            Field::Wake => p.voice_activation_wake_phrase,
            Field::Finish => p.voice_activation_finish_phrase,
            Field::Prompt => p.selection_voice_edit_system_prompt,
            Field::Keywords => p.selection_voice_edit_keywords.join("\n"),
            Field::Script => p.polish_strategy_script,
            Field::Server => p.sync_custom_server_origin.unwrap_or_default(),
            Field::Search(SearchProvider::Searxng) => self
                .data
                .search_provider
                .as_ref()
                .filter(|(kind, _, _)| *kind == SearchProvider::Searxng)
                .map(|(_, url, _)| url.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let multiline = matches!(field, Field::Script | Field::Prompt | Field::Keywords);
        let secret = matches!(
            field,
            Field::Server
                | Field::Search(
                    SearchProvider::Brave | SearchProvider::Tavily | SearchProvider::Hybrid
                )
        )
        .then(|| cx.new(|cx| InputState::new(window, cx).masked(true)));
        let value = cx.new(|cx| InputState::new(window, cx).multi_line(multiline));
        value.update(cx, |input, cx| input.set_value(text, window, cx));
        if !matches!(field, Field::ForgetExpression) {
            let focus = if matches!(field, Field::Search(_)) {
                secret.as_ref().unwrap_or(&value)
            } else {
                &value
            };
            focus.update(cx, |input, cx| input.focus(window, cx));
        }
        self.settings_ui.editor = Some(Editor {
            field,
            value,
            secret,
            operation: None,
        });
        cx.notify();
    }

    pub(in crate::desktop) fn close_settings_editor(&mut self) -> bool {
        self.settings_ui.editor.take().is_some()
    }

    pub(in crate::desktop) fn settings_edit_finished(&mut self, token: u64, ok: bool) {
        if self
            .settings_ui
            .editor
            .as_ref()
            .is_some_and(|editor| editor.operation == Some(token))
            && ok
        {
            self.close_settings_editor();
        }
    }

    pub(super) fn settings_editor(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let mut panel = self
            .card()
            .p(px(20. * s))
            .gap(px(14. * s))
            .child(self.section_title(self.t(editor.field.title())));
        match &editor.field {
            Field::Script | Field::Prompt | Field::Keywords => {
                let hint = match editor.field {
                    Field::Prompt => "settings.selectionWorkspace.editSystemPromptDesc",
                    Field::Script => "settings.recording.polishStrategyScriptDesc",
                    _ => "settings.selectionWorkspace.editKeywordsDesc",
                };
                panel = panel
                    .child(self.label(self.t(hint)))
                    .child(self.text_field(&editor.value).multiline(220.0))
                    .child(self.ol_button(
                        "reset-editor",
                        self.t("settings.recording.comboResetBtn"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            let Some(editor) = &view.settings_ui.editor else {
                                return;
                            };
                            let defaults = UserPreferences::default_for_profile(
                                view.backend.platform_profile(),
                            );
                            let value = match editor.field {
                                Field::Prompt => defaults.selection_voice_edit_system_prompt,
                                Field::Script => defaults.polish_strategy_script,
                                _ => defaults.selection_voice_edit_keywords.join("\n"),
                            };
                            editor
                                .value
                                .update(cx, |input, cx| input.set_value(value, window, cx));
                        },
                    ));
            }
            Field::Server => {
                panel = panel
                    .child(self.label(self.t("cloudSyncE2ee.customServerHint")))
                    .child(self.text_field(&editor.value).cleanable(true))
            }
            Field::Search(SearchProvider::Searxng) => {
                panel = panel
                    .child(self.label("SearXNG · https://…/search"))
                    .child(self.text_field(&editor.value))
            }
            Field::Search(provider) => {
                panel = panel.child(self.label(super::advanced::provider_name(provider)))
            }
            Field::ForgetExpression => {
                panel = panel.child(self.label(self.t("settings.expressionLearning.description")))
            }
            _ => panel = panel.child(self.text_field(&editor.value)),
        }
        if let Some(secret) = &editor.secret {
            let label = if matches!(editor.field, Field::Server) {
                self.t("cloudSyncE2ee.customServerToken")
            } else {
                "API Key".to_owned()
            };
            panel = panel
                .child(self.label(label))
                .child(self.text_field(secret).mask_toggle());
        }
        let is_clear = matches!(editor.field, Field::ForgetExpression);
        panel.child(
            self.row()
                .justify_end()
                .pt(px(6. * s))
                .child(self.ol_button(
                    "cancel-edit",
                    self.t("common.cancel"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| {
                        view.close_settings_editor();
                        window.focus(&view.focus);
                        cx.notify();
                    },
                ))
                .child(self.ol_button(
                    "save-edit",
                    self.t(if is_clear {
                        "common.clear"
                    } else {
                        "style.pack.save"
                    }),
                    if is_clear {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Primary
                    },
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| view.save_settings_editor(cx),
                )),
        )
    }

    pub(in crate::desktop) fn save_settings_editor(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(editor) = &self.settings_ui.editor else {
            return;
        };
        let field = editor.field.clone();
        let key = field.title();
        let value = editor.value.read(cx).value().trim().to_owned();
        let secret = editor
            .secret
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let backend = self.backend.clone();
        match field {
            Field::Number { range, apply, .. } => {
                let Some(number) = value.parse::<i32>().ok().filter(|n| range.contains(n)) else {
                    self.notice = Some(format!("{} – {}", range.start(), range.end()));
                    cx.notify();
                    return;
                };
                self.update_control(key, cx, move |p| apply(p, number));
            }
            Field::Port => {
                let Some(port) = value.parse::<u16>().ok().filter(|n| *n >= 1024) else {
                    self.notice = Some("1024 – 65535".into());
                    cx.notify();
                    return;
                };
                self.configure_remote(
                    self.backend.get_preferences().remote_input_enabled,
                    port,
                    cx,
                );
            }
            Field::Server => self.perform(cx, async move {
                backend
                    .cloud_sync_e2ee_configure_server((!value.is_empty()).then_some(value), secret)
                    .await?;
                Ok(())
            }),
            Field::Search(provider) => self.perform(cx, async move {
                let mut config = crate::service::search_config(&backend).await?;
                if config.provider != provider {
                    config.api_key.clear();
                    config.endpoint.clear();
                }
                if matches!(
                    provider,
                    SearchProvider::Brave | SearchProvider::Tavily | SearchProvider::Hybrid
                ) {
                    if !secret.is_empty() {
                        config.api_key = secret;
                    }
                    anyhow::ensure!(!config.api_key.trim().is_empty(), "API Key");
                }
                if provider == SearchProvider::Searxng {
                    anyhow::ensure!(
                        value.starts_with("https://") || value.starts_with("http://"),
                        "SearXNG URL"
                    );
                    config.endpoint = value;
                }
                config.provider = provider;
                backend
                    .set_credential(
                        crate::service::search_key()?,
                        openless_core::SecretValue::new(serde_json::to_string(&config)?),
                    )
                    .await?;
                Ok(())
            }),
            Field::ForgetExpression => self.perform(cx, async move {
                backend.clear_expression_profile()?;
                Ok(())
            }),
            Field::Script if value.len() > openless_core::polish_strategy::MAX_SCRIPT_BYTES => {
                self.notice = Some(self.t("settings.recording.polishStrategyScriptDesc"));
                cx.notify();
                return;
            }
            field => self.update_control(key, cx, move |p| match field {
                Field::Wake => p.voice_activation_wake_phrase = value,
                Field::Finish => p.voice_activation_finish_phrase = value,
                Field::Prompt => p.selection_voice_edit_system_prompt = value,
                Field::Keywords => {
                    p.selection_voice_edit_keywords = value
                        .lines()
                        .map(str::trim)
                        .filter(|word| !word.is_empty())
                        .map(str::to_owned)
                        .collect()
                }
                Field::Script => p.polish_strategy_script = value,
                _ => unreachable!(),
            }),
        }
        if let Some(editor) = &mut self.settings_ui.editor {
            editor.operation = Some(self.operation);
        }
    }
}
