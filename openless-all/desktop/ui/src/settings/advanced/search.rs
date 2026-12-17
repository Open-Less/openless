use super::*;
use gpui_component::input::{Input, InputState};
use openless_core::{
    SecretValue,
    credential_accounts::credential_key,
    web_search::{CONFIG_ACCOUNT, WebSearchConfig},
};
use serde_json::Value;

const PROVIDERS: &[&str] = &[
    "free",
    "hybrid",
    "free_serp",
    "bing",
    "tavily",
    "brave",
    "searxng",
    "off",
];

#[derive(Default)]
pub(super) struct Search {
    generation: u64,
    data: Option<Value>,
    original: Option<SecretValue>,
    input: Option<Entity<InputState>>,
    saving: bool,
    failed: bool,
}
impl Search {
    fn provider(&self) -> &str {
        let value = self
            .data
            .as_ref()
            .and_then(|v| v["provider"].as_str())
            .unwrap_or("free");
        if value == "auto" { "free" } else { value }
    }
    fn field(&self) -> Option<&'static str> {
        match self.provider() {
            "tavily" | "brave" | "hybrid" => Some("apiKey"),
            "searxng" => Some("endpoint"),
            _ => None,
        }
    }
    fn take_input(&mut self, cx: &App) {
        if let Some(key) = self.field()
            && let Some(input) = &self.input
            && let Some(config) = self.data.as_mut()
        {
            config[key] = input.read(cx).value().trim().into();
        }
    }
    fn switch(&mut self, id: &str, cx: &App) {
        if self.saving || id == self.provider() {
            return;
        }
        self.take_input(cx);
        let old = self.provider().to_owned();
        if let Some(config) = self.data.as_mut() {
            let before = json!({"apiKey":config["apiKey"],"endpoint":config["endpoint"]});
            if !config["providerConfigs"].is_object() {
                config["providerConfigs"] = json!({})
            }
            config["providerConfigs"][&old] = before;
            let target = config["providerConfigs"][id].clone();
            config["provider"] = id.into();
            for key in ["apiKey", "endpoint"] {
                config[key] = target[key].as_str().unwrap_or("").into();
            }
        }
        self.input = None;
    }
}
impl Workspace {
    pub(crate) fn clear_search_settings(&mut self) {
        let generation = self.settings.advanced.search.generation + 1;
        self.settings.advanced.search = Search {
            generation,
            ..Default::default()
        };
    }
    pub(super) fn fetch_search_settings(&mut self, cx: &mut Context<Self>) {
        self.clear_search_settings();
        let generation = self.settings.advanced.search.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let raw = core
                    .read_credential(credential_key(CONFIG_ACCOUNT, None)?)
                    .await?;
                let mut data = match raw.as_ref() {
                    Some(token) if !token.expose_secret().trim().is_empty() => {
                        serde_json::from_str::<Value>(token.expose_secret())?
                    }
                    _ => json!({}),
                };
                let _: WebSearchConfig = serde_json::from_value(data.clone())?;
                anyhow::ensure!(
                    data.is_object()
                        && (data["providerConfigs"].is_null()
                            || data["providerConfigs"].is_object()),
                    "Invalid search settings"
                );
                if data["provider"].is_null() {
                    data["provider"] = "free".into()
                }
                for key in ["apiKey", "endpoint"] {
                    if data[key].is_null() {
                        data[key] = "".into()
                    }
                }
                Ok((data, raw))
            },
            move |s, result, _| {
                let state = &mut s.settings.advanced.search;
                if state.generation != generation {
                    return;
                }
                match result {
                    Ok((data, raw)) => {
                        state.data = Some(data);
                        state.original = raw;
                    }
                    Err(_) => state.failed = true,
                }
            },
        )
    }
    fn save_search(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.advanced.search;
        if state.saving {
            return;
        }
        state.take_input(cx);
        let Some(data) = &state.data else { return };
        if state.field() == Some("apiKey")
            && data["apiKey"].as_str().is_none_or(|v| v.trim().is_empty())
        {
            return self.toast(self.t("settings.providers.apiKeyMissing"), true, cx);
        }
        if state.field() == Some("endpoint")
            && !url::Url::parse(data["endpoint"].as_str().unwrap_or("")).is_ok_and(|url| {
                matches!(url.scheme(), "https" | "http")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            })
        {
            return self.toast(self.t("settings.providers.endpointInvalid"), true, cx);
        }
        let next = SecretValue::new(data.to_string());
        let before = state
            .original
            .as_ref()
            .map(|v| SecretValue::new(v.expose_secret()));
        let generation = state.generation;
        state.saving = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let key = credential_key(CONFIG_ACCOUNT, None)?;
                let current = core.read_credential(key.clone()).await?;
                anyhow::ensure!(
                    current.as_ref().map(SecretValue::expose_secret)
                        == before.as_ref().map(SecretValue::expose_secret),
                    "Search configuration changed"
                );
                core.set_credential(key, SecretValue::new(next.expose_secret()))
                    .await?;
                Ok(next)
            },
            move |s, result, cx| {
                let state = &mut s.settings.advanced.search;
                if generation != state.generation {
                    return;
                }
                state.saving = false;
                match result {
                    Ok(value) => {
                        state.original = Some(value);
                        s.toast(s.t("common.saved"), false, cx)
                    }
                    Err(_) => s.toast(s.t("channelEditor.saveFailed"), true, cx),
                }
            },
        );
        cx.notify()
    }
    pub(super) fn search_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let state = &mut self.settings.advanced.search;
        if state.failed {
            return self.group_card("").child(self.empty_failed(
                "search-settings-failed",
                EmptySize::Card,
                ErrorScope::Settings,
                "",
                false,
                self.click(cx, |s, _, cx| s.fetch_search_settings(cx)),
            ));
        }
        let Some(data) = &state.data else {
            return self
                .group_card("")
                .child(crate::skeleton::settings_rows("search-settings-skel", p, 3));
        };
        if state.input.is_none()
            && let Some(field) = state.field()
        {
            let value = data[field].as_str().unwrap_or("").to_owned();
            state.input = Some(cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(value)
                    .masked(field == "apiKey")
            }));
        }
        let state = &self.settings.advanced.search;
        let current = state.provider();
        let options: Vec<_> = PROVIDERS
            .iter()
            .map(|id| {
                let title = match *id {
                    "free" => self.t("desktop.searchFree"),
                    "hybrid" => self.t("desktop.searchHybrid"),
                    "off" => self.t("desktop.searchOff"),
                    "free_serp" => "FreeSerp".into(),
                    "bing" => "Bing (RSS)".into(),
                    "searxng" => "SearXNG".into(),
                    "brave" => "Brave Search".into(),
                    _ => "Tavily".into(),
                };
                (title, *id == current)
            })
            .collect();
        let selected = options
            .iter()
            .find(|v| v.1)
            .unwrap_or(&options[0])
            .0
            .clone();
        let picker = self.picker("search-provider", selected, options, cx, |s, i, _, cx| {
            s.settings.advanced.search.switch(PROVIDERS[i], cx);
            cx.notify()
        });
        self.group_card("settings.advancedPages.webSearchTitle")
            .gap(dp(10.))
            .child(self.setting("desktop.searchProvider", "", picker))
            .when(current == "hybrid", |d| {
                d.child(paragraph(self.t("desktop.searchCaution"), 13., p.muted))
                    .child(
                        row().child(
                            p.button("details", self.t("desktop.details"))
                                .child(icon("external", 12., p.muted))
                                .on_press(self.click(cx, |_, _, cx| {
                                    cx.open_url("https://api-docs.deepseek.com/guides/search/")
                                })),
                        ),
                    )
            })
            .when_some(state.input.as_ref(), |d, input| {
                let secret = state.field() == Some("apiKey");
                let title = if !secret {
                    "SearXNG URL"
                } else if current == "hybrid" {
                    "DeepSeek API Key"
                } else {
                    "API Key"
                };
                d.child(label(title, 13., p.text))
                    .child(
                        Input::new(input)
                            .disabled(state.saving)
                            .rounded(radius::inner(radius::CARD, 16.))
                            .h(dp(37.))
                            .when(secret, |i| i.mask_toggle()),
                    )
                    .when(!secret, |d| {
                        d.child(paragraph(self.t("desktop.searchEndpoint"), 12., p.muted))
                    })
            })
            .child(
                row().justify_end().child(
                    p.primary(
                        "save-search",
                        self.t(if state.saving {
                            "common.saving"
                        } else {
                            "channelEditor.save"
                        }),
                    )
                    .on_press(self.click(cx, |s, _, cx| s.save_search(cx))),
                ),
            )
    }
}
