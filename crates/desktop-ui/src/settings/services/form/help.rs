use super::*;

impl Workspace {
    pub(super) fn documentation_links(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let chinese = self.lang.code.starts_with("zh");
        let kind = editor.draft.scope().provider_kind();
        let id = editor.draft.scope().provider_id();
        let hint = editor.draft.scope().compatible_docs(
            &editor.value(editor.draft.scope().endpoint_key(), cx),
            &editor.value("ark.request_format", cx),
        );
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
                .on_press(self.click(cx, move |s, _, _cx| {
                    let _ = s.desktop.core.request_host_action(
                        openless_core::HostAction::OpenExternalUrl(url.to_string()),
                    );
                }))
        };
        let guide = if chinese {
            provider_rules::OPENLESS_SETUP_GUIDE_URL_ZH
        } else {
            provider_rules::OPENLESS_SETUP_GUIDE_URL_EN
        };
        let api_key_url = descriptor(kind, docs_id)
            .and_then(|d| d.console_links.as_ref())
            .and_then(|c| c.api_key_url.clone())
            .filter(|u| !u.trim().is_empty());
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
            .when_some(api_key_url, |d, url| {
                let text = if chinese {
                    SharedString::from("获取 API Key")
                } else {
                    SharedString::from("Get API Key")
                };
                d.child(
                    self.p
                        .control("channel-api-key-url")
                        .named(text.clone())
                        .h(dp(28.))
                        .px(dp(6.))
                        .gap(dp(4.))
                        .max_w_full()
                        .text_size(dp(12.))
                        .text_color(self.p.blue)
                        .child(self.p.truncated(text, 12., FontWeight::MEDIUM, self.p.blue))
                        .child(icon("external", 11., self.p.blue))
                        .on_press(self.click(cx, move |s, _, _cx| {
                        let _ = s.desktop.core.request_host_action(
                            openless_core::HostAction::OpenExternalUrl(url.to_string()),
                        );
                    })),
                )
            })
    }
}
