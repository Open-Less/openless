use super::*;

impl Workspace {
    pub(super) fn documentation_links(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let chinese = self.lang.code.starts_with("zh");
        let kind = editor.scope.provider_kind();
        let id = editor.scope.provider_id();
        let hint = if matches!(
            id,
            "custom" | "custom_messages" | "custom_responses" | "openai-compatible"
        ) {
            let endpoint = editor.value(editor.scope.endpoint_key(), cx);
            let format = editor.value("ark.request_format", cx);
            Some(compatible_docs(id, &endpoint, &format))
        } else {
            None
        };
        let (docs_id, provider) = match hint {
            Some((docs, name)) => (docs, SharedString::from(name)),
            None => (id, self.provider_label(kind, id)),
        };
        let link = |key: &'static str, text: SharedString, url: &'static str| {
            self.p
                .control(key)
                .named(text.clone())
                .h(dp(28.))
                .px(dp(4.))
                .gap(dp(4.))
                .max_w_full()
                .text_size(dp(12.))
                .text_color(self.p.secondary)
                .child(
                    self.p
                        .truncated(text, 12., FontWeight::MEDIUM, self.p.secondary),
                )
                .child(icon("external", 11., self.p.muted))
                .on_press(self.click(cx, move |_, _, cx| cx.open_url(url)))
        };
        let guide = if chinese {
            provider_rules::OPENLESS_SETUP_GUIDE_URL_ZH
        } else {
            provider_rules::OPENLESS_SETUP_GUIDE_URL_EN
        };
        row()
            .gap(dp(8.))
            .flex_wrap()
            .child(link(
                "channel-guide",
                self.t("settings.channels.setupGuide"),
                guide,
            ))
            .when_some(
                provider_rules::provider_docs_url(kind, docs_id, chinese),
                |d, url| {
                    d.child(link(
                        "channel-provider-docs",
                        self.lang.fmt(
                            "settings.channels.providerDocs",
                            &[("provider", provider.to_string())],
                        ),
                        url,
                    ))
                },
            )
    }
}

// A compatible server can use another vendor's protocol. Match exact known
// hosts only, and always navigate to a fixed documentation URL from core.
fn compatible_docs(id: &str, endpoint: &str, format: &str) -> (&'static str, &'static str) {
    if let Ok(url) = url::Url::parse(endpoint.trim())
        && let Some(host) = url.host_str()
    {
        match host {
            "localhost" | "127.0.0.1" | "[::1]" if url.port() == Some(11434) => {
                return ("ollama", "Ollama");
            }
            "localhost" | "127.0.0.1" | "[::1]" if url.port() == Some(1234) => {
                return ("lmstudio", "LM Studio");
            }
            "api.anthropic.com" => return ("anthropic", "Anthropic"),
            "api.moonshot.cn" | "api.moonshot.ai" | "api.kimi.com" => return ("moonshot", "Kimi"),
            "api.x.ai" => return ("xai", "xAI"),
            "api.groq.com" => return ("groq", "Groq"),
            "api.deepseek.com" => return ("deepseek", "DeepSeek"),
            "api.siliconflow.cn" | "api.siliconflow.com" => return ("siliconflow", "SiliconFlow"),
            "api.minimaxi.com" | "api.minimax.io" => return ("minimax", "MiniMax"),
            "open.bigmodel.cn" => return ("zhipu", "Zhipu"),
            "openrouter.ai" => return ("openrouter", "OpenRouter"),
            "generativelanguage.googleapis.com" => return ("gemini", "Google Gemini"),
            "dashscope.aliyuncs.com" | "dashscope-intl.aliyuncs.com" => {
                return ("dashscope", "DashScope");
            }
            _ if host.ends_with(".openai.azure.com")
                || host.ends_with(".services.ai.azure.com") =>
            {
                return ("azure", "Azure OpenAI");
            }
            _ => {}
        }
    }
    match (id, format) {
        (_, "messages") | ("custom_messages", "") => ("custom_messages", "Anthropic"),
        (_, "responses") | ("custom_responses", "") => ("custom_responses", "OpenAI"),
        ("openai-compatible", _) => ("openai-compatible", "OpenAI"),
        _ => ("custom", "OpenAI"),
    }
}

#[cfg(test)]
mod tests {
    use super::compatible_docs;

    #[test]
    fn compatible_links_follow_known_servers_or_selected_protocol_only() {
        for (endpoint, expected) in [
            ("http://127.0.0.1:11434/v1", "ollama"),
            ("https://api.moonshot.cn/v1", "moonshot"),
            ("https://api.x.ai/v1", "xai"),
            ("https://test.openai.azure.com/openai", "azure"),
            ("https://api.groq.com/openai/v1", "groq"),
            ("https://api.x.ai.example.invalid/v1", "custom"),
            ("https://proxy.invalid/?url=api.moonshot.cn", "custom"),
        ] {
            assert_eq!(compatible_docs("custom", endpoint, "").0, expected);
        }
        assert_eq!(
            compatible_docs("custom", "", "messages").0,
            "custom_messages"
        );
        assert_eq!(
            compatible_docs("custom_messages", "", "responses").0,
            "custom_responses"
        );
        assert_eq!(
            compatible_docs("custom_responses", "", "chat_completions").0,
            "custom"
        );
    }
}
