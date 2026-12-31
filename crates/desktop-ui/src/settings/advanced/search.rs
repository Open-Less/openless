use super::*;
use gpui_component::input::{Input, InputState};
use openless_core::web_search::{
    SearchProvider,
    settings::{SearchDraft, SearchError, SearchField, SearchRead},
};
use std::time::{Duration, Instant};

fn search_error_key(error: SearchError) -> &'static str {
    match error {
        SearchError::MissingApiKey => "settings.providers.apiKeyMissing",
        SearchError::InvalidEndpoint => "settings.providers.endpointInvalid",
        SearchError::SaveFailed => "channelEditor.saveFailed",
        SearchError::Conflict => "desktop.searchConflict",
        SearchError::ConflictUnreadable => "desktop.searchConflictUnreadable",
    }
}

#[derive(Default)]
pub(super) struct Search {
    generation: u64,
    draft: Option<SearchDraft>,
    input: Option<Entity<InputState>>,
    loading: bool,
    last_fetch_at: Option<Instant>,
    saving: bool,
    failed: bool,
    form_error: Option<SearchError>,
}
impl Search {
    fn bump_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }
    fn input_text(&self, cx: &App) -> Option<SharedString> {
        self.input.as_ref().map(|input| input.read(cx).value())
    }

    fn dirty(&self, cx: &App) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.dirty(self.input_text(cx).as_ref().map(AsRef::as_ref)))
    }

    fn apply_sync_result(
        &mut self,
        generation: u64,
        dirty: bool,
        result: anyhow::Result<SearchRead>,
    ) {
        if self.generation != generation || self.saving {
            return;
        }
        self.loading = false;
        let (Some(draft), Ok(latest)) = (&mut self.draft, result) else {
            return;
        };
        match draft.reconcile(latest, dirty) {
            Ok(true) => {
                self.input = None;
                self.form_error = None;
            }
            Ok(false) if self.form_error.is_some_and(SearchError::is_conflict) => {
                self.form_error = None
            }
            Ok(false) => {}
            Err(error) => self.form_error = Some(error),
        }
    }

    fn discard_cached_remote(&mut self) -> bool {
        if self.saving || !self.draft.as_mut().is_some_and(SearchDraft::discard) {
            return false;
        }
        self.bump_generation();
        self.loading = false;
        self.input = None;
        self.form_error = None;
        true
    }

    fn switch(&mut self, provider: SearchProvider, cx: &App) {
        let input = self.input_text(cx);
        let Some(draft) = &mut self.draft else { return };
        if self.saving || provider == draft.provider() {
            return;
        }
        draft.switch(provider, input.as_ref().map(AsRef::as_ref));
        self.input = None;
        if self.form_error.is_some_and(|err| !err.is_conflict()) {
            self.form_error = None;
        }
    }
}
impl Workspace {
    pub(super) fn needs_search_initial_load(&self) -> bool {
        let state = &self.settings.advanced.search;
        state.draft.is_none() && !state.loading && !state.failed
    }
    pub(crate) fn clear_search_settings(&mut self) {
        let generation = self.settings.advanced.search.generation.wrapping_add(1);
        self.settings.advanced.search = Search {
            generation,
            ..Default::default()
        };
    }
    pub(super) fn sync_search_settings(&mut self, cx: &mut Context<Self>) {
        let state = &self.settings.advanced.search;
        if state.saving || state.loading {
            return;
        }
        if state.draft.is_none() {
            if !state.failed
                || state
                    .last_fetch_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
            {
                self.fetch_search_settings(cx);
            }
            return;
        }
        if state
            .last_fetch_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        let dirty_before = state.dirty(cx);
        let generation = state.generation;
        let state = &mut self.settings.advanced.search;
        state.loading = true;
        state.last_fetch_at = Some(Instant::now());
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.read_search_settings().await?) },
            move |s, result, cx| {
                let dirty = dirty_before || s.settings.advanced.search.dirty(cx);
                s.settings
                    .advanced
                    .search
                    .apply_sync_result(generation, dirty, result);
            },
        )
    }
    pub(super) fn fetch_search_settings(&mut self, cx: &mut Context<Self>) {
        self.clear_search_settings();
        let state = &mut self.settings.advanced.search;
        state.loading = true;
        state.last_fetch_at = Some(Instant::now());
        let generation = state.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.read_search_settings().await?) },
            move |s, result, _| {
                let state = &mut s.settings.advanced.search;
                if state.generation != generation {
                    return;
                }
                state.loading = false;
                state.draft = result.ok().and_then(SearchRead::edit);
                state.failed = state.draft.is_none();
            },
        )
    }
    fn discard_search_changes(&mut self, cx: &mut Context<Self>) {
        if self.settings.advanced.search.discard_cached_remote() {
            cx.notify();
        }
    }
    fn save_search(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.advanced.search;
        if state.saving {
            return;
        }
        let input = state.input_text(cx);
        let Some(draft) = &mut state.draft else {
            return;
        };
        let write = match draft.prepare(input.as_ref().map(AsRef::as_ref)) {
            Ok(write) => write,
            Err(error) => {
                state.form_error = Some(error);
                cx.notify();
                return;
            }
        };
        state.form_error = None;
        let generation = state.bump_generation();
        state.loading = false;
        state.saving = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.save_search_settings(write).await?) },
            move |s, result, cx| {
                let state = &mut s.settings.advanced.search;
                if generation != state.generation {
                    return;
                }
                state.saving = false;
                let Some(draft) = &mut state.draft else {
                    return;
                };
                match result
                    .map_err(|_| SearchError::SaveFailed)
                    .and_then(|outcome| draft.finish(outcome))
                {
                    Ok(()) => s.toast(s.t("common.saved"), false, cx),
                    Err(error) => state.form_error = Some(error),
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
        let Some(draft) = &state.draft else {
            return self
                .group_card("settings.advancedPages.webSearchTitle")
                .child(crate::skeleton::settings_rows_sized(
                    "search-settings-skel",
                    p,
                    2,
                    42.,
                    12.,
                    4.,
                ));
        };
        if state.input.is_none()
            && let Some(field) = draft.field()
        {
            let value = draft.value().to_owned();
            state.input = Some(cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(value)
                    .masked(field == SearchField::ApiKey)
            }));
        }
        let current = draft.provider();
        let secret = draft.field() == Some(SearchField::ApiKey);
        let has_cached_latest = draft.can_discard();
        let state = &self.settings.advanced.search;
        let options: Vec<_> = SearchProvider::OPTIONS
            .iter()
            .map(|id| {
                let title = match *id {
                    SearchProvider::Free | SearchProvider::Auto => self.t("desktop.searchFree"),
                    SearchProvider::Hybrid => self.t("desktop.searchHybrid"),
                    SearchProvider::Off => self.t("desktop.searchOff"),
                    SearchProvider::FreeSerp => "FreeSerp".into(),
                    SearchProvider::Bing => "Bing (RSS)".into(),
                    SearchProvider::Searxng => "SearXNG".into(),
                    SearchProvider::Brave => "Brave Search".into(),
                    SearchProvider::Tavily => "Tavily".into(),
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
            s.settings
                .advanced
                .search
                .switch(SearchProvider::OPTIONS[i], cx);
            cx.notify()
        });
        let save_label = self.t("channelEditor.save");
        let save_name = self.t(if state.saving {
            "common.saving"
        } else {
            "channelEditor.save"
        });
        let hybrid_block = (current == SearchProvider::Hybrid).then(|| {
            col()
                .pt(dp(10.))
                .gap(dp(10.))
                .child(paragraph(self.t("desktop.searchCaution"), 13., p.muted))
                .child(
                    row().child(
                        p.button("details", self.t("desktop.details"))
                            .child(icon("external", 12., p.muted))
                            .on_press(self.click(cx, |s, _, _cx| {
                                let _ = s.desktop.core.request_host_action(
                                    openless_core::HostAction::OpenExternalUrl(
                                        "https://api-docs.deepseek.com/guides/search/".into(),
                                    ),
                                );
                            })),
                    ),
                )
        });
        let input_block = state.input.as_ref().map(|input| {
            let title = if !secret {
                "SearXNG URL"
            } else if current == SearchProvider::Hybrid {
                "DeepSeek API Key"
            } else {
                "API Key"
            };
            col()
                .pt(dp(10.))
                .gap(dp(10.))
                .child(label(title, 13., p.text))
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
        });
        self.group_card("settings.advancedPages.webSearchTitle")
            .child(self.setting("desktop.searchProvider", "", picker))
            .child(crate::motion::Disclosure {
                id: "search-hybrid-caution".into(),
                body: hybrid_block,
            })
            .child(crate::motion::Disclosure {
                id: "search-provider-input".into(),
                body: input_block,
            })
            .child(crate::motion::Disclosure {
                id: "search-form-error".into(),
                body: (state.form_error.is_some() || has_cached_latest).then(|| {
                    let message = state.form_error.map(|err| self.t(search_error_key(err)));
                    row()
                        .w_full()
                        .pt(dp(8.))
                        .gap(dp(10.))
                        .when_some(message, |d, err| {
                            d.child(paragraph(err, 12.5, p.red).flex_1())
                        })
                        .when(has_cached_latest, |d| {
                            d.child(
                                p.button("discard-search-changes", self.t("desktop.discard"))
                                    .when_else(
                                        state.saving,
                                        |d| d.opacity(0.6).cursor_default(),
                                        |d| {
                                            d.on_press(self.click(cx, |s, _, cx| {
                                                s.discard_search_changes(cx);
                                            }))
                                        },
                                    ),
                            )
                        })
                }),
            })
            .child(
                row().pt(dp(10.)).justify_end().child(
                    p.morph(
                        "save-search-morph",
                        p.solid("save-search", p.ink).named(save_name).when_else(
                            state.saving,
                            |d| d.opacity(0.6).cursor_default(),
                            |d| d.on_press(self.click(cx, |s, _, cx| s.save_search(cx))),
                        ),
                        save_label,
                        p.bg,
                    )
                    .pad_x(16.)
                    .busy(state.saving),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Search, SearchError, SearchRead};

    #[test]
    fn a_stale_fetch_or_failed_read_cannot_clear_a_live_conflict() {
        let mut state = Search {
            draft: SearchRead::default().edit(),
            generation: 2,
            loading: true,
            form_error: Some(SearchError::Conflict),
            ..Default::default()
        };
        state.apply_sync_result(1, false, Ok(SearchRead::default()));
        assert!(state.loading);
        assert_eq!(state.form_error, Some(SearchError::Conflict));
        state.apply_sync_result(2, true, Err(anyhow::anyhow!("locked")));
        assert!(!state.loading);
        assert_eq!(state.form_error, Some(SearchError::Conflict));
        state.apply_sync_result(2, false, Ok(SearchRead::default()));
        assert_eq!(state.form_error, None);
    }
}
