use super::*;
use gpui_component::input::{InputEvent, InputState};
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
    _subs: Vec<gpui::Subscription>,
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
                .search_config
                .as_ref()
                .map(|cfg| {
                    if cfg.provider == SearchProvider::Searxng && !cfg.endpoint.is_empty() {
                        cfg.endpoint.clone()
                    } else {
                        cfg.provider_configs
                            .get(SearchProvider::Searxng.as_key())
                            .map(|c| c.endpoint.clone())
                            .unwrap_or_default()
                    }
                })
                .unwrap_or_default(),
            _ => String::new(),
        };
        let initial_secret = match &field {
            Field::Server => self.data.custom_sync_token.clone().unwrap_or_default(),
            Field::Search(provider)
                if matches!(
                    provider,
                    SearchProvider::Brave | SearchProvider::Tavily | SearchProvider::Hybrid
                ) =>
            {
                self.data
                    .search_config
                    .as_ref()
                    .map(|cfg| {
                        if cfg.provider == *provider && !cfg.api_key.is_empty() {
                            cfg.api_key.clone()
                        } else {
                            cfg.provider_configs
                                .get(provider.as_key())
                                .map(|c| c.api_key.clone())
                                .unwrap_or_default()
                        }
                    })
                    .unwrap_or_default()
            }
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
        .then(|| {
            let input = cx.new(|cx| InputState::new(window, cx).masked(true));
            if !initial_secret.is_empty() {
                input.update(cx, |state, cx| state.set_value(initial_secret, window, cx));
            }
            input
        });
        let value = cx.new(|cx| InputState::new(window, cx).multi_line(multiline));
        value.update(cx, |input, cx| input.set_value(text, window, cx));
        let mut _subs = vec![cx.subscribe(&value, move |view, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } if !multiline => view.save_settings_editor(cx),
                _ => {}
            }
        })];
        if let Some(sec) = &secret {
            _subs.push(cx.subscribe(sec, |view, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    InputEvent::PressEnter { .. } => view.save_settings_editor(cx),
                    _ => {}
                }
            }));
        }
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
            _subs,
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
                    .child(self.text_field(&editor.value).mono().cleanable(true))
            }
            Field::Search(SearchProvider::Searxng) => {
                panel = panel
                    .child(self.label("SearXNG · https://…/search"))
                    .child(self.text_field(&editor.value).mono().cleanable(true))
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
            let current_secret = secret.read(cx).value().trim().to_owned();
            let mut label_row = self.row().justify_between().child(self.label(label));
            if !current_secret.is_empty() {
                label_row = label_row.child(self.ol_button_icon(
                    "copy-editor-secret",
                    "copy",
                    self.t("common.copy"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.copy(current_secret.clone(), cx),
                ));
            }
            panel = panel
                .child(label_row)
                .child(self.text_field(secret).mask_toggle().mono().cleanable(true));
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
                    self.show_toast(format!("{} – {}", range.start(), range.end()), true, cx);
                    return;
                };
                self.update_control(key, cx, move |p| apply(p, number));
            }
            Field::Port => {
                let Some(port) = value.parse::<u16>().ok().filter(|n| *n >= 1024) else {
                    self.show_toast("1024 – 65535".into(), true, cx);
                    return;
                };
                self.configure_remote(
                    self.backend.get_preferences().remote_input_enabled,
                    port,
                    cx,
                );
            }
            Field::Server => {
                self.pending_toast = Some(self.t("common.saved"));
                self.perform(cx, async move {
                    crate::app_service::configure_custom_sync_server(
                        &backend,
                        (!value.is_empty()).then_some(value),
                        secret,
                    )
                    .await
                });
            }
            Field::Search(provider) => {
                if matches!(
                    provider,
                    SearchProvider::Brave | SearchProvider::Tavily | SearchProvider::Hybrid
                ) && secret.is_empty()
                {
                    self.show_toast(self.t("settings.providers.apiKeyMissing"), true, cx);
                    return;
                }
                if provider == SearchProvider::Searxng
                    && !(value.starts_with("https://") || value.starts_with("http://"))
                {
                    self.show_toast(self.t("settings.providers.endpointInvalid"), true, cx);
                    return;
                }
                self.pending_toast = Some(self.t("common.saved"));
                self.perform(cx, async move {
                    crate::app_service::save_web_search(&backend, provider, secret, value).await?;
                    Ok(())
                });
            }
            Field::ForgetExpression => {
                self.pending_toast = Some(self.t("common.saved"));
                self.perform(cx, async move {
                    backend.clear_expression_profile()?;
                    Ok(())
                });
            }
            Field::Script if value.len() > openless_core::polish_strategy::MAX_SCRIPT_BYTES => {
                self.show_toast(
                    self.t("settings.recording.polishStrategyScriptDesc"),
                    true,
                    cx,
                );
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
