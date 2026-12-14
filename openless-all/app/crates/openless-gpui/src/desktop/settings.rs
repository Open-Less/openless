use super::components::{ButtonSize, ButtonVariant};
use super::theme::{RADIUS_CARD, RADIUS_CONTROL};
use super::{Desktop, Page};
use crate::locale::LANGUAGES;
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};
use openless_core::UserPreferences;

mod about;
mod advanced;
mod appearance;
mod editor;
mod general;
mod privacy;
mod shortcuts;

const SECTIONS: [&str; 8] = [
    "general",
    "shortcuts",
    "services",
    "cloudServices",
    "appearance",
    "privacy",
    "advanced",
    "about",
];

impl Desktop {
    pub(super) fn font_family(&self, role: &str) -> Option<&'static str> {
        let names = match self.settings.typography.fonts.get(role)?.as_str() {
            "humanist" => ["Avenir Next", "Aptos", "Noto Sans"],
            "cjk" => ["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC"],
            "serif" => ["New York", "Georgia", "Noto Serif"],
            "song" => ["Songti SC", "SimSun", "Noto Serif CJK SC"],
            "mono" => ["SF Mono", "Cascadia Code", "DejaVu Sans Mono"],
            "menlo" => ["Menlo", "Consolas", "Liberation Mono"],
            _ => return None,
        };
        Some(
            names[if cfg!(target_os = "macos") {
                0
            } else if cfg!(windows) {
                1
            } else {
                2
            }],
        )
    }

    pub(super) fn reading_width(&self) -> f32 {
        match self.settings.typography.width.as_str() {
            "narrow" => 600.,
            "wide" => 960.,
            _ => 760.,
        }
    }
}

pub(super) struct Workspace {
    #[cfg(target_os = "linux")]
    portal_busy: bool,
    pub dsp: bool,
    voice_operation: Option<u64>,
    capture_focus: gpui::FocusHandle,
    modifier: Option<&'static str>,
    editor: Option<editor::Editor>,
    shortcut_filter: usize,
    assigned_filter: usize,
    shortcut_query: gpui::Entity<gpui_component::input::InputState>,
    _events: gpui::Subscription,
    picking_pack: bool,
    pub(super) pairing_pin: Option<String>,
    pub(super) viewport: gpui::Size<gpui::Pixels>,
    pub(in crate::desktop) failover_expanded_asr: bool,
    pub(in crate::desktop) failover_expanded_llm: bool,
    pub(super) hotword_capture_id: Option<String>,
    pub(super) hotword_rows: Vec<openless_core::asr::hotword_trace::Request>,
    pub(super) hotword_error: bool,
    pub(super) hotword_task: Option<gpui::Task<()>>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let shortcut_query = cx.new(|cx| gpui_component::input::InputState::new(window, cx));
        let events = cx.subscribe(
            &shortcut_query,
            |_, _, _: &gpui_component::input::InputEvent, cx| cx.notify(),
        );
        Self {
            #[cfg(target_os = "linux")]
            portal_busy: false,
            capture_focus: cx.focus_handle(),
            modifier: None,
            editor: None,
            dsp: false,
            voice_operation: None,
            shortcut_filter: 0,
            assigned_filter: 0,
            shortcut_query,
            _events: events,
            picking_pack: false,
            pairing_pin: None,
            viewport: window.viewport_size(),
            failover_expanded_asr: false,
            failover_expanded_llm: false,
            hotword_capture_id: None,
            hotword_rows: Vec::new(),
            hotword_error: false,
            hotword_task: None,
        }
    }

    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn reset(&mut self) {
        self.editor = None;
        self.modifier = None;
        self.dsp = false;
        self.picking_pack = false;
        self.pairing_pin = None;
        if let Some(id) = self.hotword_capture_id.take() {
            let _ = openless_core::asr::hotword_trace::control("stop", &id);
        }
        self.hotword_rows.clear();
        self.hotword_error = false;
        self.hotword_task = None;
    }
}

#[derive(Clone, Copy)]
struct Destination {
    section: &'static str,
    id: Option<&'static str>,
    icon: &'static str,
    title: &'static str,
    description: &'static str,
    keywords: &'static str,
    beta: bool,
}

fn destinations() -> Vec<Destination> {
    let mut entries = Vec::new();
    for (section, icon) in SECTIONS.into_iter().zip([
        "mic", "bolt", "sparkle", "cloud", "settings", "shield", "flask", "info",
    ]) {
        entries.push(Destination {
            section,
            id: None,
            icon,
            title: "",
            description: "",
            keywords: "",
            beta: false,
        });
        let pages: &[(&str, &str, &str, &str, &str, bool)] = match section {
            "general" => &[
                (
                    "recording",
                    "mic",
                    "settings.generalPages.recordingTitle",
                    "settings.generalPages.recordingDesc",
                    "settings.recording.microphoneLabel settings.recording.voiceActivationLabel settings.recording.silenceAutoStopLabel settings.recording.audioCueLabel settings.recording.modeLabel",
                    false,
                ),
                (
                    "translation",
                    "translate",
                    "shiftTranslation.title",
                    "shiftTranslation.description",
                    "translation.title",
                    false,
                ),
                (
                    "capsule",
                    "layout",
                    "settings.generalPages.capsuleTitle",
                    "settings.generalPages.capsuleDesc",
                    "settings.recording.capsuleTranscriptLabel settings.recording.capsuleDisplayModeLabel",
                    false,
                ),
                (
                    "textInput",
                    "pencil",
                    "settings.generalPages.textInputTitle",
                    "settings.generalPages.textInputDesc",
                    "settings.recording.restoreClipboardLabel settings.recording.pasteShortcutLabel settings.recording.macosNewlineModeLabel settings.selectionWorkspace.polishHotkey",
                    false,
                ),
                (
                    "phone",
                    "link",
                    "settings.generalPages.phoneTitle",
                    "settings.generalPages.phoneDesc",
                    "settings.remoteInput.enableDesc",
                    false,
                ),
            ],
            "advanced" => &[
                #[cfg(target_os = "macos")]
                (
                    "localModels",
                    "mic",
                    "experimentalAsr.title",
                    "modal.advancedPages.localModels",
                    "modal.serviceViews.models",
                    true,
                ),
                #[cfg(not(target_os = "linux"))]
                (
                    "intentRouting",
                    "sparkle",
                    "askEntrySettings.routing",
                    "askEntrySettings.routingHint",
                    "settings.selectionWorkspace.polishHotkey",
                    true,
                ),
                (
                    "cursorContext",
                    "search",
                    "settings.advancedPages.cursorContextTitle",
                    "modal.advancedPages.cursorContext",
                    "settings.expressionLearning.title settings.vocabularyLearning.title settings.dataStorage.cursorContextLabel settings.recording.polishSkipMaxCharsLabel",
                    true,
                ),
                (
                    "dictationReferences",
                    "paperclip",
                    "settings.advancedPages.dictationReferencesTitle",
                    "",
                    "settings.dictationReferences.enabledLabel",
                    true,
                ),
                (
                    "voiceEnhancement",
                    "mic",
                    "settings.advancedPages.voiceEnhancementTitle",
                    "modal.advancedPages.voiceEnhancement",
                    "settings.recording.dsp.title settings.recording.dsp.noise settings.recording.echoCancellationLabel settings.recording.dsp.equalizer",
                    true,
                ),
                #[cfg(windows)]
                (
                    "liveInput",
                    "keyboard",
                    "settings.advancedPages.liveInputTitle",
                    "modal.advancedPages.liveInput",
                    "settings.advanced.windowsCompositionInputLabel",
                    true,
                ),
                (
                    "polishStrategy",
                    "pencil",
                    "settings.advancedPages.polishStrategyTitle",
                    "modal.advancedPages.polishStrategy",
                    "settings.recording.polishStrategyScriptLabel",
                    true,
                ),
                (
                    "webSearch",
                    "search",
                    "settings.advancedPages.webSearchTitle",
                    "modal.advancedPages.webSearch",
                    "",
                    false,
                ),
                (
                    "startupDiagnostics",
                    "bolt",
                    "settings.advancedPages.startupDiagnosticsTitle",
                    "modal.advancedPages.startupDiagnostics",
                    "",
                    false,
                ),
                (
                    "customSyncServer",
                    "cloud",
                    "cloudSyncE2ee.customServerTitle",
                    "modal.advancedPages.customSyncServer",
                    "",
                    false,
                ),
                (
                    "debug",
                    "bolt",
                    "settings.debug.title",
                    "modal.advancedPages.debug",
                    "settings.recording.recordAudioForDebugLabel settings.recording.debugArchiveRawLabel",
                    false,
                ),
            ],
            _ => &[],
        };
        for &(id, icon, title, description, keywords, beta) in pages {
            entries.push(Destination {
                section,
                id: Some(id),
                icon,
                title,
                description,
                keywords,
                beta,
            });
        }
    }
    entries
}

impl Desktop {
    fn settings_labels(&self, item: Destination) -> (String, String) {
        if item.id.is_none() {
            (
                self.t(&format!("modal.sections.{}", item.section)),
                self.t(&format!("modal.descriptions.{}", item.section)),
            )
        } else {
            let desc = self.t(item.description);
            (
                self.t(item.title),
                if desc == item.description {
                    String::new()
                } else {
                    desc
                },
            )
        }
    }

    fn settings_matches(&self, query: &str) -> Vec<Destination> {
        let mut items = destinations();
        if query.is_empty() {
            items.retain(|item| item.id.is_none());
            return items;
        }
        items.retain(|item| {
            let (title, desc) = self.settings_labels(*item);
            let mut text = format!("{title} {desc} {}", item.id.unwrap_or(item.section));
            if item.section == "about" {
                text.push_str(&self.t("desktopGuide.reopen"));
            }
            if item.section == "shortcuts" {
                for key in [
                    "settings.shortcuts.startStop",
                    "settings.shortcuts.quickNote",
                    "settings.shortcuts.stylePackTitle",
                    "settings.shortcuts.switchStyle",
                    "settings.shortcuts.skipAutoStyle",
                    "settings.shortcuts.openApp",
                ] {
                    text.push_str(&self.t(key));
                }
            }
            if item.id.is_none() {
                text.push_str(&self.t(&format!("modal.searchKeywords.{}", item.section)));
            }
            for key in item.keywords.split_whitespace() {
                text.push_str(&self.t(key));
            }
            let lower = text.to_lowercase();
            query.split_whitespace().all(|word| lower.contains(word))
        });
        items.sort_by_key(|item| {
            (
                !self.settings_labels(*item).0.to_lowercase().contains(query),
                item.id.is_none(),
            )
        });
        items
    }

    pub(super) fn open_search_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().trim().to_lowercase();
        if let Some(item) = self
            .settings_matches(&query)
            .first()
            .filter(|_| !query.is_empty())
        {
            self.open_destination(*item, window, cx);
        }
    }

    fn open_destination(&mut self, item: Destination, window: &mut Window, cx: &mut Context<Self>) {
        let page = match item.section {
            "services" => Page::Services,
            "cloudServices" => Page::Sync,
            _ => Page::Settings,
        };
        let changed = self.page != page;
        if changed {
            self.switch_page(page, window, cx);
        } else if !self.input.read(cx).value().is_empty() {
            self.input
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.settings_ui.reset();
        if item.section == "shortcuts" {
            self.settings_ui.shortcut_filter = 0;
            self.settings_ui.assigned_filter = 0;
            let hint = self.t("uiRefinement.shortcutsSearch");
            self.settings_ui.shortcut_query.update(cx, |state, cx| {
                if !state.value().is_empty() {
                    state.set_value("", window, cx);
                }
                state.set_placeholder(hint, window, cx);
            });
        }
        self.section = item.section;
        self.detail = item.id;
        if item.id == Some("phone") && self.backend.get_preferences().remote_input_enabled {
            self.load_pairing_pin(cx);
        }
        self.switch_gen.clear();
        self.page_scroll.set_offset(gpui::point(px(0.), px(0.)));
        if changed || page == Page::Settings {
            self.reload(cx);
        }
        self.cancel_capture(cx);
        window.focus(&self.focus);
        cx.notify();
    }

    pub(super) fn settings_header(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let nested = self.page == Page::Settings && self.detail.is_some();
        let (title, detail) = if self.page == Page::Models {
            (self.t("modal.serviceViews.models"), String::new())
        } else if self.settings_ui.dsp {
            (
                self.t("settings.recording.dsp.title"),
                self.t("settings.recording.dsp.description"),
            )
        } else {
            destinations()
                .into_iter()
                .find(|item| {
                    item.section == self.section
                        && item.id == if nested { self.detail } else { None }
                })
                .map(|item| self.settings_labels(item))
                .unwrap_or_else(|| (self.t(self.page.title()), String::new()))
        };
        let mut header = self
            .row()
            .gap(px(12. * s))
            .when(nested || self.page == Page::Models, |row| {
                row.child(self.ol_icon_button(
                    "settings-up",
                    "chevLeft",
                    self.t("modal.back"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| {
                        if view.close_settings_editor() {
                            cx.notify();
                            return;
                        }
                        if view.page == Page::Models {
                            view.navigate(Page::Services, window, cx);
                        } else if view.settings_ui.dsp {
                            view.settings_ui.dsp = false;
                        } else {
                            view.detail = None;
                            view.cancel_capture(cx);
                        }
                        cx.notify();
                    },
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(23. * s))
                    .line_height(px(29. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .when_some(self.font_family("title"), |el, f| el.font_family(f))
                    .child(title),
            );
        if matches!(
            self.page,
            Page::Settings | Page::Services | Page::Models | Page::Sync
        ) {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(self.t(if self.pending {
                        "common.saving"
                    } else {
                        "modal.autoSaveHint"
                    })),
            );
        }
        div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(6. * s))
            .child(header)
            .when(!detail.is_empty(), |column| {
                column.child(
                    div()
                        .text_size(px(14. * s))
                        .line_height(px(21. * s))
                        .text_color(c.ink_3)
                        .child(detail),
                )
            })
    }

    pub(super) fn settings_sidebar(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let colors = self.colors;
        let query = self.input.read(cx).value().trim().to_lowercase();
        let back = div()
            .id("back-to-app")
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(8. * s))
            .flex_shrink_0()
            .cursor_pointer()
            .px(px(10. * s))
            .py(px(5. * s))
            .min_h(px(34. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .text_size(px(14.5 * s))
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.inactive)
            .hover(move |row| {
                row.bg(colors.choice_hover_bg)
                    .text_color(colors.choice_hover_ink)
            })
            .child(crate::assets::icon("chevLeft").size(px(16. * s)))
            .child(self.t("uiRefinement.back"))
            .on_click(cx.listener(|view, _, window, cx| {
                view.navigate(view.return_page, window, cx)
            }));

        let items = self.settings_matches(&query);
        let mut nav = div()
            .id("settings-nav")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.settings_nav_scroll)
            .flex()
            .flex_col()
            .gap(px(2. * s));
        if items.is_empty() {
            nav = nav.child(
                self.label(self.t("modal.noResults"))
                    .px(px(10. * s))
                    .py(px(12. * s)),
            );
        }
        for item in items {
            let title = self.settings_labels(item).0;
            let active =
                item.section == self.section && (item.id.is_none() || item.id == self.detail);
            nav = nav.child(
                div()
                    .id(item.id.unwrap_or(item.section))
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(8. * s))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .px(px(9. * s))
                    .py(px(7.5 * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .text_size(px(if cfg!(target_os = "linux") { 14. } else { 14.5 } * s))
                    .line_height(px(20. * s))
                    .when(active, |row| {
                        row.bg(colors.choice_active_bg)
                            .text_color(colors.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |row| {
                        row.text_color(colors.inactive)
                            .font_weight(FontWeight::MEDIUM)
                            .hover(move |r| {
                                r.bg(colors.choice_hover_bg)
                                    .text_color(colors.choice_hover_ink)
                            })
                    })
                    .child(
                        crate::assets::icon(item.icon)
                            .size(px(16. * s))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .when(item.id.is_some(), |row| {
                        row.child(
                            crate::assets::icon("chevRight")
                                .size(px(13. * s))
                                .text_color(colors.ink_4),
                        )
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_destination(item, window, cx)
                    })),
            );
        }

        let mut footer = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2. * s))
            .pt(px(8. * s))
            .mt(px(2. * s))
            .border_t_1()
            .border_color(colors.line);
        let docs_url = if self.catalog.language().starts_with("zh") {
            "https://openless.top/zh/docs/installation/"
        } else {
            "https://openless.top/en/docs/installation/"
        };
        for (id, icon, key, url) in [
            ("help", "help", "modal.sections.helpCenter", docs_url),
            (
                "release-notes",
                "doc",
                "modal.sections.releaseNotes",
                "https://github.com/Open-Less/openless/releases",
            ),
        ] {
            footer = footer.child(
                div()
                    .id(id)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(10. * s))
                    .px(px(10. * s))
                    .py(px(6. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .cursor_pointer()
                    .text_size(px(14. * s))
                    .line_height(px(19. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.inactive)
                    .hover(move |row| {
                        row.bg(colors.choice_hover_bg)
                            .text_color(colors.choice_hover_ink)
                    })
                    .child(crate::assets::icon(icon).size(px(14. * s)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(self.t(key)),
                    )
                    .child(
                        crate::assets::icon("external")
                            .size(px(11. * s))
                            .text_color(colors.ink_4)
                            .flex_shrink_0(),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url))),
            );
        }

        div()
            .flex()
            .flex_col()
            .h_full()
            .w(px(248. * s))
            .flex_shrink_0()
            .px(px(12. * s))
            .pt(px(if cfg!(target_os = "macos") { 42. } else { 18. } * s))
            .pb(px(12. * s))
            .gap(px(8. * s))
            .bg(colors.sidebar)
            .border_r_1()
            .border_color(colors.line)
            .child(back)
            .child(
                div()
                    .flex_shrink_0()
                    .child(self.search_field(&self.input).text_size(13.5)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(nav),
            )
            .child(footer)
    }

    pub(super) fn settings_section(&self) -> Div {
        let s = self.scale();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .pb(px(16. * s))
    }

    fn section_list(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let colors = self.colors;
        let mut panel = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .p(px(8. * s))
            .gap(px(2. * s))
            .bg(colors.surface_raised)
            .rounded(px(RADIUS_CARD * s));
        for item in destinations()
            .into_iter()
            .filter(|item| item.section == self.section && item.id.is_some())
        {
            let (title, description) = self.settings_labels(item);
            panel = panel.child(
                div()
                    .id(item.id.unwrap())
                    .tab_index(0)
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12. * s))
                    .cursor_pointer()
                    .p(px(14. * s))
                    .rounded(px(20. * s))
                    .hover(move |style| style.bg(colors.surface_2))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .size(px(36. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .bg(colors.surface_2)
                            .text_color(colors.ink_2)
                            .child(crate::assets::icon(item.icon).size(px(18. * s))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3. * s))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8. * s))
                                    .child(
                                        div()
                                            .text_size(px(15.5 * s))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.ink)
                                            .child(title),
                                    )
                                    .when(item.beta, |r| {
                                        r.child(
                                            div()
                                                .px(px(6. * s))
                                                .py(px(1.5 * s))
                                                .rounded(px(6. * s))
                                                .bg(colors.blue_soft)
                                                .text_size(px(10.5 * s))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.blue)
                                                .child("Beta"),
                                        )
                                    }),
                            )
                            .when(!description.is_empty(), |row| {
                                row.child(
                                    div()
                                        .text_size(px(13.5 * s))
                                        .line_height(px(19.5 * s))
                                        .text_color(colors.ink_3)
                                        .child(description),
                                )
                            }),
                    )
                    .child(
                        crate::assets::icon("chevRight")
                            .size(px(16. * s))
                            .text_color(colors.ink_4)
                            .flex_shrink_0(),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_destination(item, window, cx)
                    })),
            );
        }
        panel
    }

    fn setting_row(&self, key: &str) -> Div {
        let s = self.scale();
        let c = self.colors;
        let description = key
            .strip_suffix("Label")
            .map(|prefix| format!("{prefix}Desc"))
            .and_then(|name| {
                let text = self.t(&name);
                (text != name).then_some(text)
            });
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16. * s))
            .py(px(14. * s))
            .border_t_1()
            .border_color(c.line_soft)
            .child(
                div()
                    .w(px(236. * s))
                    .flex_shrink_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.5 * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(self.t(key)),
                    )
                    .when_some(description, |row, desc| {
                        row.child(
                            div()
                                .mt(px(4. * s))
                                .text_size(px(13. * s))
                                .text_color(c.ink_4)
                                .child(desc),
                        )
                    }),
            )
    }

    fn update_control(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut UserPreferences) + Send + 'static,
    ) {
        if self.pending {
            return;
        }
        self.update_setting(cx, edit);
        if key.starts_with("settings.recording.voiceActivation")
            || (key == "settings.recording.microphoneLabel"
                && self.backend.get_preferences().voice_activation_enabled)
        {
            self.settings_ui.voice_operation = Some(self.operation);
        }
    }

    pub(super) fn finish_voice_setting(&mut self, token: u64, success: bool) {
        if self.settings_ui.voice_operation != Some(token) {
            return;
        }
        self.settings_ui.voice_operation = None;
        // Windows reconciles all committed changes, including tray edits, on
        // a single native worker. Do not restart its listener a second time.
        if success && !cfg!(windows) {
            let backend = self.backend.clone();
            let sender = self.sender.clone();
            tokio::spawn(async move {
                if let Err(error) = backend.configure_voice_activation().await {
                    let _ = sender
                        .send(crate::Message::Failure(error.to_string()))
                        .await;
                }
            });
        }
    }

    fn switch(
        &self,
        key: &'static str,
        checked: bool,
        cx: &Context<Self>,
        change: fn(&mut UserPreferences, bool),
    ) -> Div {
        self.setting_row(key).child(self.ol_switch(
            key,
            checked,
            false,
            self.pending,
            cx,
            move |view, next, _, cx| {
                view.update_control(key, cx, move |p| change(p, next));
            },
        ))
    }

    fn choices<T: Copy + PartialEq + Send + 'static>(
        &self,
        key: &'static str,
        selected: T,
        options: &[(T, &str)],
        cx: &Context<Self>,
        change: fn(&mut UserPreferences, T),
    ) -> Div {
        let mut track = self.segmented_track();
        for (i, &(value, title)) in options.iter().enumerate() {
            track = track.child(self.segmented_option(
                (key, i),
                self.t(title),
                None,
                selected == value,
                true,
                cx,
                move |view, _, cx| {
                    view.update_setting(cx, move |prefs| change(prefs, value));
                },
            ));
        }
        self.setting_row(key).child(track)
    }

    fn number_control(
        &self,
        key: &'static str,
        value: i32,
        range: std::ops::RangeInclusive<i32>,
        step: i32,
        cx: &Context<Self>,
        change: impl Fn(&mut UserPreferences, i32) + Copy + Send + Sync + 'static,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let mut buttons = div()
            .flex()
            .items_center()
            .gap(px(2. * s))
            .p(px(2. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .bg(c.surface_2);
        for (index, delta) in [-step, step].into_iter().enumerate() {
            let next = (value + delta).clamp(*range.start(), *range.end());
            buttons = buttons.child(
                self.ol_button(
                    (key, index),
                    if delta < 0 { "−" } else { "+" },
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        if next != value {
                            view.update_control(key, cx, move |prefs| change(prefs, next));
                        }
                    },
                )
                .px(px(8. * s))
                .when(value == next, |b| b.opacity(0.35)),
            );
            if index == 0 {
                let range = range.clone();
                buttons = buttons.child(
                    self.ol_button(
                        (key, 2usize),
                        value.to_string(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, window, cx| {
                            view.begin_settings_editor(
                                editor::Field::Number {
                                    key,
                                    value,
                                    range: range.clone(),
                                    apply: std::sync::Arc::new(change),
                                },
                                window,
                                cx,
                            );
                        },
                    )
                    .min_w(px(48. * s))
                    .when_some(self.font_family("numbers"), |el, f| el.font_family(f)),
                );
            }
        }
        self.setting_row(key).child(buttons)
    }

    #[cfg(target_os = "linux")]
    fn wayland_shortcuts(&self, prefs: &UserPreferences, cx: &Context<Self>) -> Div {
        let shortcuts = self.shortcuts(prefs, cx);
        let Some(portal) = &self.shortcut_portal else {
            return shortcuts;
        };
        let status = portal.status();
        let enabled = status["enabled"] == true;
        let busy = self.settings_ui.portal_busy || status["authorizing"] == true;
        let label = if busy {
            "settings.permissions.hotkeyStarting"
        } else if enabled {
            "settings.shortcuts.disable"
        } else {
            "settings.shortcuts.enable"
        };
        let button = self.ol_button(
            "wayland-shortcuts",
            self.t(label),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            move |view, _, cx| {
                if busy || view.settings_ui.portal_busy || view.shortcut_capture.is_some() {
                    return;
                }
                let Some(portal) = view.shortcut_portal.clone() else {
                    return;
                };
                let backend = view.backend.clone();
                let sender = view.sender.clone();
                view.settings_ui.portal_busy = true;
                view.notice = None;
                cx.notify();
                let task = tokio::task::spawn_blocking(move || {
                    crate::linux::set_shortcut_portal(&portal, &backend, &sender, !enabled)
                });
                cx.spawn(async move |view, cx| {
                    let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
                    let _ = view.update(cx, |view, cx| {
                        view.settings_ui.portal_busy = false;
                        if let Err(error) = result {
                            view.notice = Some(error.to_string());
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
        );
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                self.setting_row("settings.permissions.hotkeyLabel")
                    .child("Wayland")
                    .child(button),
            )
            .child(shortcuts)
    }

    pub(super) fn settings_page(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let inner = if let Some(editor) = &self.settings_ui.editor {
            self.settings_editor(editor, cx)
        } else {
            let prefs = self.backend.get_preferences();
            match self.section {
                "appearance" => self.appearance_settings(cx),
                #[cfg(target_os = "linux")]
                "shortcuts" => self.wayland_shortcuts(&prefs, cx),
                #[cfg(not(target_os = "linux"))]
                "shortcuts" => self.shortcuts(&prefs, cx),
                "privacy" => self.privacy_settings(&prefs, cx),
                "advanced" if self.detail.is_some() => self.advanced(&prefs, cx),
                "about" => self.about_settings(&prefs, cx),
                "general" if self.detail.is_some() => self.general(&prefs, cx),
                _ => self.section_list(cx),
            }
        };
        div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(16. * s))
            .pt(px(4. * s))
            .child(inner)
    }
}
