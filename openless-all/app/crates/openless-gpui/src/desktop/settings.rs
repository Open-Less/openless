use super::{Desktop, Page};
use crate::locale::LANGUAGES;
use gpui::{Context, Div, FontWeight, Stateful, Window, div, prelude::*, px};
use gpui_component::input::Input;
use openless_core::UserPreferences;

mod advanced;
mod editor;
mod general;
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
    pub dsp: bool,
    voice_operation: Option<u64>,
    capture_focus: gpui::FocusHandle,
    modifier: Option<&'static str>,
    editor: Option<editor::Editor>,
    role: &'static str,
    shortcut_filter: usize,
    assigned_filter: usize,
    shortcut_query: gpui::Entity<gpui_component::input::InputState>,
    _events: gpui::Subscription,
    picking_pack: bool,
    pub(super) viewport: gpui::Size<gpui::Pixels>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let shortcut_query = cx.new(|cx| gpui_component::input::InputState::new(window, cx));
        let events = cx.subscribe(
            &shortcut_query,
            |_, _, _: &gpui_component::input::InputEvent, cx| cx.notify(),
        );
        Self {
            capture_focus: cx.focus_handle(),
            modifier: None,
            editor: None,
            dsp: false,
            voice_operation: None,
            role: "ui",
            shortcut_filter: 0,
            assigned_filter: 0,
            shortcut_query,
            _events: events,
            picking_pack: false,
            viewport: window.viewport_size(),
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
        });
        let pages: &[(&str, &str, &str, &str, &str)] = match section {
            "general" => &[
                (
                    "recording",
                    "mic",
                    "settings.generalPages.recordingTitle",
                    "settings.generalPages.recordingDesc",
                    "settings.recording.microphoneLabel settings.recording.voiceActivationLabel settings.recording.silenceAutoStopLabel settings.recording.audioCueLabel settings.recording.modeLabel",
                ),
                (
                    "translation",
                    "translate",
                    "shiftTranslation.title",
                    "shiftTranslation.description",
                    "translation.title",
                ),
                (
                    "capsule",
                    "layout",
                    "settings.generalPages.capsuleTitle",
                    "settings.generalPages.capsuleDesc",
                    "settings.recording.capsuleTranscriptLabel settings.recording.capsuleDisplayModeLabel",
                ),
                (
                    "textInput",
                    "pencil",
                    "settings.generalPages.textInputTitle",
                    "settings.generalPages.textInputDesc",
                    "settings.recording.restoreClipboardLabel settings.recording.pasteShortcutLabel settings.recording.macosNewlineModeLabel settings.selectionWorkspace.polishHotkey",
                ),
                (
                    "phone",
                    "link",
                    "settings.generalPages.phoneTitle",
                    "settings.generalPages.phoneDesc",
                    "settings.remoteInput.enableDesc",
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
                ),
                #[cfg(not(target_os = "linux"))]
                (
                    "intentRouting",
                    "sparkle",
                    "askEntrySettings.routing",
                    "askEntrySettings.routingHint",
                    "settings.selectionWorkspace.polishHotkey",
                ),
                (
                    "cursorContext",
                    "search",
                    "settings.advancedPages.cursorContextTitle",
                    "modal.advancedPages.cursorContext",
                    "settings.expressionLearning.title settings.vocabularyLearning.title settings.dataStorage.cursorContextLabel settings.recording.polishSkipMaxCharsLabel",
                ),
                (
                    "dictationReferences",
                    "paperclip",
                    "settings.advancedPages.dictationReferencesTitle",
                    "settings.dictationReferences.enabledDesc",
                    "settings.dictationReferences.enabledLabel",
                ),
                (
                    "voiceEnhancement",
                    "mic",
                    "settings.advancedPages.voiceEnhancementTitle",
                    "modal.advancedPages.voiceEnhancement",
                    "settings.recording.dsp.title settings.recording.dsp.noise settings.recording.echoCancellationLabel settings.recording.dsp.equalizer",
                ),
                #[cfg(not(target_os = "macos"))]
                (
                    "liveInput",
                    "keyboard",
                    "settings.advancedPages.liveInputTitle",
                    "modal.advancedPages.liveInput",
                    "settings.advanced.windowsCompositionInputLabel",
                ),
                (
                    "polishStrategy",
                    "pencil",
                    "settings.advancedPages.polishStrategyTitle",
                    "modal.advancedPages.polishStrategy",
                    "settings.recording.polishStrategyScriptLabel",
                ),
                (
                    "webSearch",
                    "search",
                    "settings.advancedPages.webSearchTitle",
                    "modal.advancedPages.webSearch",
                    "",
                ),
                (
                    "startupDiagnostics",
                    "bolt",
                    "settings.advancedPages.startupDiagnosticsTitle",
                    "modal.advancedPages.startupDiagnostics",
                    "",
                ),
                (
                    "customSyncServer",
                    "cloud",
                    "cloudSyncE2ee.customServerTitle",
                    "modal.advancedPages.customSyncServer",
                    "",
                ),
                (
                    "debug",
                    "bolt",
                    "settings.debug.title",
                    "modal.advancedPages.debug",
                    "settings.recording.recordAudioForDebugLabel settings.recording.debugArchiveRawLabel",
                ),
            ],
            _ => &[],
        };
        for &(id, icon, title, description, keywords) in pages {
            entries.push(Destination {
                section,
                id: Some(id),
                icon,
                title,
                description,
                keywords,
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
            self.navigate(page, window, cx);
        } else {
            self.input
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.settings_ui.reset();
        if item.section == "shortcuts" {
            self.settings_ui.shortcut_filter = 0;
            self.settings_ui.assigned_filter = 0;
            let hint = self.t("uiRefinement.shortcutsSearch");
            self.settings_ui.shortcut_query.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.set_placeholder(hint, window, cx);
            });
        }
        self.section = item.section;
        self.detail = item.id;
        if page == Page::Settings
            && (!changed || self.detail.is_some() || self.section == "privacy")
        {
            self.reload(cx);
        }
        self.cancel_capture(cx);
        window.focus(&self.focus);
        cx.notify();
    }

    pub(super) fn settings_header(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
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
            .when(nested || self.page == Page::Models, |row| {
                row.child(self.icon_button(
                    "settings-up",
                    "chevLeft",
                    self.t("modal.back"),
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
                    .text_size(px(24. * s))
                    .line_height(px(31. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        if self.page == Page::Settings {
            header = header.child(self.label(self.t(if self.pending {
                "common.saving"
            } else {
                "modal.autoSaveHint"
            })));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4. * s))
            .child(header)
            .when(!detail.is_empty(), |column| {
                column.child(self.label(detail).text_size(px(13. * s)))
            })
    }

    pub(super) fn settings_sidebar(&self, cx: &Context<Self>) -> Stateful<Div> {
        let s = self.scale();
        let colors = self.colors;
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut side = div()
            .id("settings-nav")
            .flex()
            .flex_col()
            .gap(px(4. * s))
            .h_full()
            .w(px(248. * s))
            .flex_shrink_0()
            .px(px(12. * s))
            .pt(px(if cfg!(target_os = "macos") { 44. } else { 18. } * s))
            .pb(px(14. * s))
            .bg(colors.sidebar)
            .border_r_1()
            .border_color(colors.line)
            .overflow_y_scroll()
            .child(
                self.row()
                    .id("back-to-app")
                    .tab_stop(true)
                    .cursor_pointer()
                    .px(px(10. * s))
                    .min_h(px(34. * s))
                    .rounded(px(8. * s))
                    .mb(px(8. * s))
                    .text_size(px(14. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.secondary)
                    .hover(move |row| row.bg(colors.active).text_color(colors.ink))
                    .child(crate::assets::icon("chevLeft").size(px(16. * s)))
                    .child(self.t("uiRefinement.back"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.navigate(view.return_page, window, cx)
                    })),
            )
            .child(
                div().mb(px(12. * s)).child(
                    Input::new(&self.input)
                        .prefix(crate::assets::icon("search"))
                        .cleanable(true),
                ),
            );
        let items = self.settings_matches(&query);
        if items.is_empty() {
            side = side.child(self.label(self.t("modal.noResults")).p_2());
        }
        for item in items {
            let title = self.settings_labels(item).0;
            let active =
                item.section == self.section && (item.id.is_none() || item.id == self.detail);
            side = side.child(
                self.row()
                    .id(item.id.unwrap_or(item.section))
                    .cursor_pointer()
                    .tab_stop(true)
                    .px(px(10. * s))
                    .min_h(px(35. * s))
                    .flex_shrink_0()
                    .rounded(px(8. * s))
                    .text_color(colors.subtle)
                    .text_size(px(14. * s))
                    .when(active, |row| {
                        row.bg(colors.active)
                            .text_color(colors.ink)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(move |row| row.bg(colors.active).text_color(colors.ink))
                    .child(crate::assets::icon(item.icon).size(px(16. * s)))
                    .child(div().min_w_0().flex_1().child(title))
                    .when(item.id.is_some(), |row| {
                        row.child(crate::assets::icon("chevRight").size(px(13. * s)))
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_destination(item, window, cx)
                    })),
            );
        }
        side = side.child(div().flex_1());
        for (id, key, url) in [
            (
                "help",
                "modal.sections.helpCenter",
                "https://openless.top/en/docs/installation/",
            ),
            (
                "release-notes",
                "modal.sections.releaseNotes",
                "https://github.com/Open-Less/openless/releases",
            ),
        ] {
            side = side.child(
                self.button(id, self.t(key), cx, move |_, _, cx| cx.open_url(url))
                    .justify_between()
                    .text_color(colors.subtle)
                    .child(crate::assets::icon("external").size(px(13. * s))),
            );
        }
        side
    }

    fn section_list(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let colors = self.colors;
        let mut panel = self.card().p(px(5. * s)).gap_0().rounded(px(17. * s));
        for item in destinations()
            .into_iter()
            .filter(|item| item.section == self.section && item.id.is_some())
        {
            let (title, description) = self.settings_labels(item);
            panel = panel.child(
                self.row()
                    .id(item.id.unwrap())
                    .tab_stop(true)
                    .gap(px(13. * s))
                    .cursor_pointer()
                    .p(px(14. * s))
                    .rounded(px(13. * s))
                    .hover(move |style| style.bg(colors.active))
                    .child(
                        self.row()
                            .justify_center()
                            .size(px(34. * s))
                            .rounded(px(10. * s))
                            .bg(colors.surface)
                            .child(crate::assets::icon(item.icon).size(px(17. * s))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .when(!description.is_empty(), |row| {
                                row.child(self.label(description).mt(px(3. * s)))
                            }),
                    )
                    .child(crate::assets::icon("chevRight").text_color(colors.faint))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_destination(item, window, cx)
                    })),
            );
        }
        panel
    }

    fn setting_row(&self, key: &str) -> Div {
        let s = self.scale();
        let description = key
            .strip_suffix("Label")
            .map(|prefix| format!("{prefix}Desc"))
            .and_then(|name| {
                let text = self.t(&name);
                (text != name).then_some(text)
            });
        self.row()
            .min_h(px(48. * s))
            .py(px(8. * s))
            .gap(px(14. * s))
            .border_b_1()
            .border_color(self.colors.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.t(key))
                    .when_some(description, |row, desc| {
                        row.child(self.label(desc).mt(px(3. * s)))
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
        if success {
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
        let colors = self.colors;
        let s = self.scale();
        self.setting_row(key).child(
            self.row()
                .id(key)
                .tab_stop(true)
                .cursor_pointer()
                .flex_shrink_0()
                .w(px(36. * s))
                .h(px(21. * s))
                .rounded_full()
                .p(px(2.5 * s))
                .bg(if checked { colors.accent } else { colors.bar })
                .when(checked, |row| row.justify_end())
                .hover(|row| row.opacity(0.84))
                .child(div().size(px(16. * s)).rounded_full().bg(gpui::white()))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.update_control(key, cx, move |p| change(p, !checked));
                })),
        )
    }

    fn choices<T: Copy + PartialEq + Send + 'static>(
        &self,
        key: &'static str,
        selected: T,
        options: &[(T, &str)],
        cx: &Context<Self>,
        change: fn(&mut UserPreferences, T),
    ) -> Div {
        let mut choices = self.row().flex_wrap().gap(px(3. * self.scale()));
        for (i, &(value, title)) in options.iter().enumerate() {
            choices = choices.child(
                self.button((key, i), self.t(title), cx, move |view, _, cx| {
                    view.update_setting(cx, move |prefs| change(prefs, value));
                })
                .text_color(self.colors.subtle)
                .when(selected == value, |b| {
                    b.bg(self.colors.active).text_color(self.colors.ink)
                }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.setting_row(key))
            .child(choices)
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
        let mut buttons = self.row().gap_1();
        for (index, delta) in [-step, step].into_iter().enumerate() {
            let next = (value + delta).clamp(*range.start(), *range.end());
            buttons = buttons.child(
                self.button(
                    (key, index),
                    if delta < 0 { "−" } else { "+" },
                    cx,
                    move |view, _, cx| {
                        if next != value {
                            view.update_control(key, cx, move |prefs| change(prefs, next));
                        }
                    },
                )
                .bg(self.colors.active)
                .when(value == next, |b| b.opacity(0.35)),
            );
            if index == 0 {
                let range = range.clone();
                buttons = buttons.child(
                    self.button(
                        (key, 2usize),
                        value.to_string(),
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
                    .min_w(px(40. * self.scale())),
                );
            }
        }
        self.setting_row(key).child(buttons)
    }

    pub(super) fn settings_page(&self, cx: &Context<Self>) -> Div {
        if let Some(editor) = &self.settings_ui.editor {
            return self.settings_editor(editor, cx);
        }
        let prefs = self.backend.get_preferences();
        match self.section {
            "appearance" => self.appearance_settings(cx),
            "shortcuts" => self.shortcuts(&prefs, cx),
            "privacy" => self.privacy_settings(&prefs, cx),
            "advanced" if self.detail.is_some() => self.advanced(&prefs, cx),
            "about" => self.about_settings(&prefs, cx),
            "general" if self.detail.is_some() => self.general(&prefs, cx),
            _ => self.section_list(cx),
        }
    }
}
