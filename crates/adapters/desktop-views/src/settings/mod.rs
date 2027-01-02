use crate::{Desktop, Effect, Link, Platform, guide::permission_label, shell::Page, ui::*};
use openless_facade::{
    dictation::Script,
    history::*,
    lifecycle::{LifecycleCommand, LifecycleState, PermissionStatus, Preferences, UpdateState},
    *,
};
use std::time::Duration;

mod audio;
mod capture;
mod diagnostics;
mod learning;
mod models;
mod remote;
mod rows;
mod search;
mod services;
mod shortcuts;
mod standby;
mod sync;

#[derive(Default, Copy, Clone, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    General,
    Shortcuts,
    Services,
    Cloud,
    Appearance,
    Privacy,
    Advanced,
    About,
    Recording,
    Translation,
    Capsule,
    TextInput,
    Phone,
    Models,
    Learning,
    Strategy,
    Enhancement,
    Search,
    Coding,
    References,
    Diagnostics,
}
use Section::*;
const SIDEBAR: [Section; 8] = [
    General, Shortcuts, Services, Cloud, Appearance, Privacy, Advanced, About,
];
const GENERAL: [Section; 5] = [Recording, Translation, Capsule, TextInput, Phone];
const ADVANCED: [Section; 8] = [
    Models,
    Learning,
    Strategy,
    References,
    Enhancement,
    Search,
    Coding,
    Diagnostics,
];
impl Section {
    fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            General => (
                "mic",
                "modal.sections.general",
                "modal.descriptions.general",
            ),
            Shortcuts => (
                "bolt",
                "modal.sections.shortcuts",
                "modal.descriptions.shortcuts",
            ),
            Services => (
                "sparkles",
                "modal.sections.services",
                "modal.descriptions.services",
            ),
            Cloud => (
                "cloud",
                "modal.sections.cloudServices",
                "modal.descriptions.cloudServices",
            ),
            Appearance => (
                "settings",
                "modal.sections.appearance",
                "modal.descriptions.appearance",
            ),
            Privacy => (
                "shield",
                "modal.sections.privacy",
                "modal.descriptions.privacy",
            ),
            Advanced => (
                "flask",
                "modal.sections.advanced",
                "modal.descriptions.advanced",
            ),
            About => ("info", "modal.sections.about", "modal.descriptions.about"),
            Recording => (
                "mic",
                "settings.generalPages.recordingTitle",
                "settings.generalPages.recordingDesc",
            ),
            Translation => (
                "translate",
                "shiftTranslation.title",
                "shiftTranslation.description",
            ),
            Capsule => (
                "layout",
                "settings.generalPages.capsuleTitle",
                "settings.generalPages.capsuleDesc",
            ),
            TextInput => (
                "pencil",
                "settings.generalPages.textInputTitle",
                "settings.generalPages.textInputDesc",
            ),
            Phone => (
                "link",
                "settings.generalPages.phoneTitle",
                "settings.generalPages.phoneDesc",
            ),
            Models => (
                "mic",
                "settings.advanced.localAsrTitle",
                "settings.advanced.localAsrWarningShort",
            ),
            Learning => (
                "search",
                "settings.advancedPages.cursorContextTitle",
                "modal.advancedPages.cursorContext",
            ),
            Strategy => (
                "sparkles",
                "settings.advancedPages.polishStrategyTitle",
                "modal.advancedPages.polishStrategy",
            ),
            Enhancement => (
                "mic",
                "settings.advancedPages.voiceEnhancementTitle",
                "modal.advancedPages.voiceEnhancement",
            ),
            Search => (
                "search",
                "settings.advancedPages.webSearchTitle",
                "modal.advancedPages.webSearch",
            ),
            Coding => ("bolt", "settings.codingAgent", "settings.codingAgentHint"),
            References => (
                "paperclip",
                "settings.advancedPages.dictationReferencesTitle",
                "settings.dictationReferences.enabledDesc",
            ),
            Diagnostics => ("bolt", "settings.debug.title", "modal.advancedPages.debug"),
        }
    }
    fn root(self) -> Self {
        if GENERAL.contains(&self) {
            General
        } else if ADVANCED.contains(&self) {
            Advanced
        } else {
            self
        }
    }
}
#[derive(Default)]
pub(super) struct Settings {
    section: Section,
    matches: Vec<Id>,
    highlighted: usize,
    result_reveal: Option<Id>,
    diagnostics: diagnostics::Probe,
    learning: learning::LearningPanel,
    web: Option<search::Draft>,
    edits: std::collections::HashMap<&'static str, String>,
    search: String,
    shortcuts: shortcuts::Keys,
    capture: capture::Capture,
    standby: dictation::StandbyState,
    services: services::Services,
    models: models::Library,
    cloud: sync::Cloud,
    remote: remote::Remote,
}
impl Desktop {
    pub(super) fn load_settings(&mut self) {
        match self.settings.section {
            Cloud => self.read_sync(),
            Learning => self.read_expression(),
            Models => self.read_models(None),
            Phone => self.read_remote(),
            Search => self.edit_search(),
            Coding => self.load_computer(),
            Privacy => self.refresh_history(),
            _ => {}
        }
    }
    fn settings_route(&mut self, section: Section) {
        if self.settings.section != section {
            self.leave_settings()
        }
        self.settings.section = section;
        self.settings.search.clear();
        if self.nav.page != Page::Settings {
            self.go(Page::Settings)
        } else {
            self.load_settings()
        }
    }
    pub(crate) fn open_privacy(&mut self) {
        self.settings_route(Privacy)
    }
    pub(crate) fn open_services(&mut self) {
        self.settings_route(Services)
    }
    pub(super) fn open_shortcuts(&mut self) {
        self.settings_route(Shortcuts)
    }
    pub(crate) fn hide_main(&mut self) {
        self.main_hidden = true;
        self.suspend_tutorial();
        self.close_material();
        self.suspend_settings();
    }
    pub(crate) fn suspend_settings(&mut self) {
        if self.modal.as_ref().is_some_and(|m| {
            matches!(
                m.title,
                "settings.channels.editTitle"
                    | "settings.channels.createTitle"
                    | "desktopGuide.restoreFromCloud"
            )
        }) {
            self.cancel_dialog();
        }
        self.stop_monitor();
        self.clear_cloud_inputs();
        self.clear_channel_editor();
        self.settings.web = None;
        self.settings.edits.clear();
        self.cancel_diagnostics();
    }
    pub(super) fn leave_settings(&mut self) {
        self.suspend_settings();
        self.settings.section = General;
        self.settings.search.clear();
    }
    pub(super) fn settings_sidebar(&self, u: &Ui) -> Control {
        let mut nav = vec![];
        for section in SIDEBAR {
            let (icon, title, _) = section.meta();
            let selected = self.settings.section.root() == section;
            let title = u.t(title);
            let text = u
                .text(
                    &title,
                    14.,
                    Weight::Medium,
                    if selected { u.p.ink } else { u.p.idle },
                )
                .grow();
            let glyph = u.passive("", Kind::Image(icon.to_owned())).size(16., 16.);
            let item = u
                .tap(
                    ("section", section),
                    title,
                    Kind::ActionGroup(Axis::Row, vec![glyph, text]),
                    move |d| d.settings_route(section),
                )
                .height(35.)
                .align(Align::Center)
                .round(8.)
                .gap(10.)
                .pad(0., 10.);
            nav.push(if selected {
                item.fill(u.p.active)
            } else {
                item
            });
        }
        let header = u
            .row(vec![
                u.icon(
                    "settings-exit",
                    "uiRefinement.back",
                    "chevLeft",
                    Self::back_from_settings,
                ),
                u.heading("shell.footer.settings").grow(),
                self.bell(u),
            ])
            .gap(12.);
        let search = u.field(
            "modal.searchPlaceholder",
            &self.settings.search,
            |d, text| {
                let switching = d.settings.search.is_empty() != text.is_empty();
                d.settings.search = text;
                d.settings.highlighted = 0;
                if switching {
                    if d.settings.search.is_empty() {
                        d.load_settings()
                    } else {
                        d.suspend_settings()
                    }
                }
            },
        );
        let links = u
            .col(vec![
                u.button("modal.sections.helpCenter", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Documentation))
                }),
                u.button("modal.sections.releaseNotes", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Releases))
                }),
            ])
            .gap(4.);
        u.col(vec![
            header,
            search,
            u.col(nav).gap(4.).scroll("settings-nav"),
            links,
        ])
        .width(226.)
        .style(|l| {
            l.padding = [
                if u.env.platform == Platform::MacOS {
                    44.
                } else {
                    16.
                },
                12.,
                12.,
                12.,
            ]
        })
        .fill(u.p.sidebar)
    }
    pub(crate) fn settings_commands(&mut self, scene: &mut Scene, matches: Vec<Id>) {
        use openless_desktop_ui_kit::Shortcut;
        self.settings.matches = matches;
        if !self.settings.search.is_empty() {
            scene.record_list = Some(identity("modal.searchPlaceholder"));
            scene.reveal = self.settings.result_reveal.take();
        } else if self.settings.section == Shortcuts {
            self.commands.push(Shortcut::Find)
        } else if self.settings.section == Services && self.providers.is_some() {
            self.commands.push(Shortcut::New)
        }
    }
    pub(crate) fn settings_key(
        &mut self,
        searching: bool,
        key: openless_desktop_ui_kit::Key,
    ) -> bool {
        use openless_desktop_ui_kit::Key;
        if self.nav.page != Page::Settings {
            return false;
        }
        if !searching {
            return true;
        }
        let settings = &mut self.settings;
        let len = settings.matches.len();
        match key {
            Key::Escape => {
                settings.search.clear();
                self.load_settings()
            }
            Key::Enter => {
                if let Some(&id) = settings.matches.get(settings.highlighted) {
                    self.input(crate::Surface::Main, Intent::Activate(id))
                }
            }
            Key::Down | Key::Up if len > 0 => {
                settings.highlighted =
                    (settings.highlighted + if key == Key::Down { 1 } else { len - 1 }) % len;
                settings.result_reveal = Some(settings.matches[settings.highlighted])
            }
            _ => {}
        }
        true
    }
    fn category(&self, u: &Ui, items: &[Section]) -> Vec<Control> {
        let mut list = vec![];
        let query = self.settings.search.to_lowercase();
        for &section in items {
            let (icon, title, desc) = section.meta();
            if !query.is_empty()
                && ![u.t(title), u.t(desc), title.to_string(), desc.to_string()]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            let icon = u
                .col(vec![u.glyph(icon, 17., u.p.text)])
                .size(34., 34.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(10.)
                .fill(u.p.background);
            let text = u
                .col(vec![
                    u.text(u.t(title), 14., Weight::Medium, u.p.ink),
                    u.hint(desc),
                ])
                .gap(3.)
                .grow();
            list.push(
                u.tap(
                    ("category", section),
                    u.t(title),
                    Kind::ActionGroup(
                        Axis::Row,
                        vec![icon, text, u.glyph("chevRight", 16., u.p.muted)],
                    ),
                    move |d| d.settings_route(section),
                )
                .pad(12., 10.)
                .align(Align::Center)
                .gap(12.)
                .round(16.)
                .style(|l| {
                    l.min_height = Some(68.);
                    l.hover = Some(u.p.surface)
                }),
            );
        }
        for (key, section) in [
            ("settings.recording.microphoneLabel", Recording),
            ("settings.recording.voiceActivationLabel", Recording),
            ("settings.recording.voiceActivationHotkeyLinked", Recording),
            ("settings.recording.stableTranscriptionLabel", Recording),
            ("settings.recording.lowLatencyDictationLabel", Recording),
            ("settings.recording.startupAtBoot", General),
            ("settings.recording.silenceAutoStopLabel", Recording),
            ("settings.providers.apiKeyLabel", Services),
            ("settings.recording.historyRetentionLabel", Privacy),
            ("vaultSync.title", Cloud),
        ] {
            if !query.is_empty()
                && [u.t(key), key.to_string()]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            {
                list.push(u.tap(
                    ("result", key),
                    u.t(key),
                    Kind::Row(u.t(section.meta().1)),
                    move |d| d.settings_route(section),
                ));
            }
        }
        if !query.is_empty() {
            u.matches.borrow_mut().extend(list.iter().map(|r| r.id));
            if let Some(item) = list.get_mut(self.settings.highlighted) {
                item.layout.background = Some(u.p.subtle)
            }
        }
        if list.is_empty() {
            list.push(u.no_results(
                "emptyStates.noResults.settingsTitle",
                "emptyStates.noResults.settingsDesc",
                &self.settings.search,
            ));
            list.push(u.button("emptyStates.clearSearch", Button::Ghost, |d| {
                d.settings.search.clear()
            }));
        }
        vec![u.card(list).pad(12., 12.).gap(4.)]
    }
    pub(super) fn settings_page(&self, u: &Ui) -> Control {
        let Some(preferences) = self.preferences().map(|p| &p.settings) else {
            return u.loading();
        };
        let section = self.settings.section;
        let mut content = vec![];
        if !self.settings.search.is_empty() {
            content.push(u.title("modal.searchResults"));
            content.extend(self.category(u, &[SIDEBAR.as_slice(), &GENERAL, &ADVANCED].concat()));
        } else {
            let (_, title, desc) = section.meta();
            let mut heading = vec![];
            if section.root() != section {
                heading.push(u.icon("settings-back", "modal.back", "chevLeft", move |d| {
                    d.settings_route(section.root())
                }))
            }
            heading.push(u.title(title).grow());
            heading.push(u.hint("modal.autoSaveHint").width(190.));
            content.push(u.col(vec![u.row(heading), u.hint(desc)]).gap(5.));
            let items = match section {
                General => {
                    let mut general = self.category(u, &GENERAL);
                    general.push(self.settings_rows(
                        u,
                        vec![
                        u.heading("settings.recording.startupGroupTitle"),
                        u.toggle(
                            "settings.recording.autoUpdateCheckLabel",
                            preferences.desktop.automatic_updates,
                            |d, v| d.edit_preferences(move |p| p.desktop.automatic_updates = v),
                        ).tooltip(u.t("settings.recording.autoUpdateCheckDesc")),
                        u.toggle(
                            "settings.recording.startupAtBoot",
                            preferences.launch_at_login,
                            |d, on| d.edit_preferences(move |p| p.launch_at_login = on),
                        ).tooltip(u.t("settings.recording.startupAtBootDesc")),
                        u.toggle(
                            "settings.recording.startMinimizedLabel",
                            preferences.desktop.start_minimized,
                            |d, on| d.edit_preferences(move |p| p.desktop.start_minimized = on),
                        ),
                    ],
                    ));
                    general
                }
                Shortcuts => self.shortcuts(u),
                Services => self.service_list(u),
                Cloud => self.cloud(u),
                Appearance => self.appearance(u, preferences),
                Privacy => self.privacy(u),
                Advanced => self.category(u, &ADVANCED),
                Recording => self.recording(u, preferences),
                Translation => vec![self.shift_picker(u, preferences)],
                Capsule => self.capsule_settings(u, preferences),
                TextInput => vec![
                    self.insertion(u, preferences),
                    self.settings_rows(
                        u,
                        vec![
                            u.toggle(
                                "settings.advanced.streamingInsertLabel",
                                preferences.capture.streaming_insert,
                                |d, on| {
                                    d.edit_preferences(move |p| p.capture.streaming_insert = on)
                                },
                            ),
                            u.picker(
                                "settings.recording.script",
                                vec![
                                    (Script::Preserve, u.t("settings.recording.scriptPreserve")),
                                    (Script::Simplified, u.t("settings.recording.simplified")),
                                    (Script::Traditional, u.t("settings.recording.traditional")),
                                ],
                                &preferences.capture.script,
                                |d, v| d.edit_preferences(move |p| p.capture.script = v),
                            ),
                        ],
                    ),
                ],
                Phone => self.remote(u),
                Models => self.local_models(u),
                References => vec![self.settings_rows(
                    u,
                    vec![u.toggle(
                        "settings.dictationReferences.enabledLabel",
                        preferences.capture.dictation_references_enabled,
                        |d, on| {
                            d.edit_preferences(move |p| p.capture.dictation_references_enabled = on)
                        },
                    )],
                )],
                Enhancement => self.dsp(u, preferences),
                Learning => self.learning(u, preferences),
                Strategy => self.strategy(u, preferences),
                Search => self.web_search(u),
                Coding => self.computer_settings(u),
                Diagnostics => vec![
                    self.diagnostics(u, false),
                    self.design_tools(u),
                    u.card(vec![
                        u.heading("modal.about.exportErrorLog"),
                        u.hint("modal.about.exportErrorLogDesc"),
                        u.button("modal.about.exportErrorLogBtn", Button::Secondary, |d| {
                            d.effects.push(Effect::ExportDiagnostics)
                        }),
                    ]),
                ],
                About => self.about(u),
            };
            content.extend(items);
        }
        u.col(content)
            .gap(16.)
            .style(|l| l.max_width = Some(1056.))
            .scroll(("settings", section))
    }
    pub(super) fn language_picker(&self, u: &Ui) -> Control {
        let selected = self.preferences().map(|p| &p.settings.language);
        let mut options = self
            .env
            .resources
            .interface_languages()
            .unwrap_or_else(|| self.env.languages.clone());
        if !options.iter().any(|(tag, _)| tag.0 == "system") {
            options.insert(
                0,
                (
                    LanguageTag("system".into()),
                    u.t("settings.language.followSystem"),
                ),
            );
        }
        if let Some(current) = selected
            && !options.iter().any(|(id, _)| id == current)
        {
            options.push((current.clone(), current.0.clone()));
        }
        let index = options.iter().position(|(tag, _)| Some(tag) == selected);
        u.choice(
            "settings.language.label",
            "settings.language.label",
            options,
            index,
            |d, v| d.edit_preferences(move |p| p.language = v),
        )
    }
    fn appearance(&self, u: &Ui, p: &Preferences) -> Vec<Control> {
        use lifecycle::{Appearance as Scheme, FontFamily, ReadingWidth, ScrollbarVisibility};
        let typography = p.desktop.typography;
        let setting = |key: &str, control: Control| {
            if u.env.width < 910. || p.desktop.stacked_row_layout {
                u.col(vec![u.label(key), control])
                    .gap(8.)
                    .align(Align::Start)
            } else {
                u.row(vec![u.label(key).grow(), control])
                    .style(|l| l.min_height = Some(44.))
            }
        };
        let themes = [
            (Scheme::System, "settings.theme.system"),
            (Scheme::Light, "settings.theme.light"),
            (Scheme::Dark, "settings.theme.dark"),
        ];
        let bars = [
            (ScrollbarVisibility::System, "uiRefinement.scrollbarsSystem"),
            (
                ScrollbarVisibility::WhenScrolling,
                "uiRefinement.scrollbarsScrolling",
            ),
            (ScrollbarVisibility::Always, "uiRefinement.scrollbarsAlways"),
            (ScrollbarVisibility::Hidden, "uiRefinement.scrollbarsHidden"),
        ];
        let widths = [
            (ReadingWidth::Narrow, "uiRefinement.narrow"),
            (ReadingWidth::Comfortable, "uiRefinement.comfortable"),
            (ReadingWidth::Wide, "uiRefinement.wide"),
        ];
        let fonts = [
            (FontFamily::System, "uiRefinement.native"),
            (FontFamily::Humanist, "uiRefinement.fontHumanist"),
            (FontFamily::Cjk, "uiRefinement.fontCjk"),
            (FontFamily::Serif, "uiRefinement.fontSerif"),
            (FontFamily::Song, "uiRefinement.fontSong"),
            (FontFamily::Mono, "uiRefinement.fontMono"),
            (FontFamily::Menlo, "uiRefinement.fontMenlo"),
        ];
        let font = u
            .picker(
                "uiRefinement.family",
                fonts
                    .into_iter()
                    .map(|(font, key)| (font, u.t(key)))
                    .collect(),
                &typography.fonts.ui,
                |d, v| {
                    d.edit_preferences(move |p| {
                        let fonts = &mut p.desktop.typography.fonts;
                        fonts.ui = v;
                        fonts.body = v;
                        fonts.numbers = v;
                        fonts.title = v;
                    })
                },
            )
            .width(242.)
            .style(|l| l.hide_label = true);
        vec![
            u.card(vec![
                u.heading("settings.theme.title"),
                setting(
                    "settings.theme.label",
                    u.segments(
                        themes
                            .into_iter()
                            .map(|(value, key)| {
                                u.segment(key, p.appearance == value, move |d| {
                                    d.edit_preferences(move |p| p.appearance = value)
                                })
                            })
                            .collect(),
                    ),
                ),
                u.divider(),
                setting(
                    "uiRefinement.scrollbars",
                    u.segments(
                        bars.into_iter()
                            .map(|(value, key)| {
                                u.segment(key, typography.scrollbar_visibility == value, move |d| {
                                    d.edit_preferences(move |p| {
                                        p.desktop.typography.scrollbar_visibility = value
                                    })
                                })
                            })
                            .collect(),
                    ),
                ),
                u.divider(),
                u.toggle(
                    "settings.theme.activityHeatmapLabel",
                    p.desktop.overview_heatmap,
                    |d, v| d.edit_preferences(move |p| p.desktop.overview_heatmap = v),
                ),
            ]),
            u.card(vec![
                u.heading("uiRefinement.typography"),
                setting("uiRefinement.family", font),
                u.hint("uiRefinement.fontHint"),
                u.divider(),
                setting(
                    "uiRefinement.width",
                    u.segments(
                        widths
                            .into_iter()
                            .map(|(value, key)| {
                                u.segment(key, typography.width == value, move |d| {
                                    d.edit_preferences(move |p| p.desktop.typography.width = value)
                                })
                            })
                            .collect(),
                    ),
                ),
            ]),
            u.card(vec![
                u.heading("settings.language.title"),
                setting(
                    "settings.language.label",
                    self.language_picker(u)
                        .width(242.)
                        .style(|l| l.hide_label = true),
                ),
            ]),
        ]
    }
    fn privacy(&self, u: &Ui) -> Vec<Control> {
        let mut permissions = vec![
            u.heading("settings.permissions.title"),
            u.button("desktopGuide.reopen", Button::Secondary, |d| {
                d.lifecycle(LifecycleCommand::ReopenGuide)
            }),
        ];
        for &(permission, status) in &self.permissions {
            let label = permission_label(u, permission);
            let status_key = match status {
                PermissionStatus::Granted => "settings.permissions.granted",
                PermissionStatus::PromptRequired => "settings.permissions.grant",
                PermissionStatus::Denied | PermissionStatus::Restricted => {
                    "settings.permissions.denied"
                }
                PermissionStatus::NotRequired => "settings.permissions.notApplicable",
            };
            permissions.push(
                u.tap(
                    ("access", label),
                    u.t(label),
                    Kind::Row(u.t(status_key)),
                    move |d| d.lifecycle(LifecycleCommand::RequestPermission(permission)),
                )
                .tooltip(if permission == lifecycle::Permission::DocumentAccess {
                    u.t(crate::guide::access_hint(u))
                } else {
                    u.t(label)
                })
                .active_if(!matches!(
                    status,
                    PermissionStatus::Granted | PermissionStatus::NotRequired
                )),
            )
        }
        let mut body = vec![
            self.settings_rows(u, permissions),
            self.diagnostics(u, true),
        ];
        if let Some(state) = &self.history.retention {
            let mut options = vec![(
                RecordingRetention::Disabled,
                u.t("settings.channels.disabled"),
            )];
            for count in [1, 7, 30, 90] {
                options.push((
                    RecordingRetention::KeepFor(Duration::from_secs(count * 86400)),
                    u.count("settings.dataStorage.days", count),
                ))
            }
            options.push((
                RecordingRetention::KeepIndefinitely,
                u.t("settings.dataStorage.unlimited"),
            ));
            let expected_revision = state.retention_revision;
            body.push(self.settings_rows(
                u,
                vec![
                    u.heading("settings.dataStorage.title"),
                    u.picker(
                        "settings.audioRetention",
                        options,
                        &state.retention,
                        move |d, retention| {
                            d.command(Command::History(HistoryCommand::SetRetention {
                                expected_revision,
                                retention,
                            }))
                        },
                    ),
                    u.hint("settings.recording.historyRetentionDesc"),
                ],
            ))
        }
        body
    }
    fn about(&self, u: &Ui) -> Vec<Control> {
        use lifecycle::UpdateChannel;
        let Some(p) = self.preferences() else {
            return vec![u.loading()];
        };
        let compact = u.env.width < 855.;
        let size = if compact { 36. } else { 56. };
        let beta = p
            .settings
            .desktop
            .effective_update_channel(&self.env.version)
            == UpdateChannel::Beta;
        let mut header = vec![
            u.passive(u.t("app.name"), Kind::Image("app/logo.png".into()))
                .size(size, size)
                .round(12.),
            u.col(vec![
                u.text(u.t("app.name"), 17., Weight::Semibold, u.p.ink),
                u.text(
                    format!("{} · v{}", u.t("modal.about.tagline"), self.env.version),
                    12.,
                    Weight::Regular,
                    u.p.muted,
                )
                .typography(|s| s.tabular = true),
            ])
            .gap(2.)
            .grow(),
        ];
        let mut update_busy = false;
        if u.env.platform != Platform::Linux
            && let LifecycleState::Running { update, .. } = &self.lifecycle
        {
            update_busy = matches!(update, UpdateState::Checking | UpdateState::Installing);
            header.push(match update {
                UpdateState::Available { version } => {
                    let version = version.clone();
                    u.tap(
                        "install-update",
                        u.t("settings.about.installUpdate"),
                        Kind::Row(version.clone()),
                        move |d| {
                            d.lifecycle(LifecycleCommand::InstallUpdate {
                                version: version.clone(),
                            })
                        },
                    )
                }
                UpdateState::Checking | UpdateState::Installing => u.loading(),
                UpdateState::Idle => {
                    u.button("settings.about.checkUpdate", Button::Primary, move |d| {
                        d.lifecycle(if beta {
                            LifecycleCommand::CheckChannel(UpdateChannel::Stable)
                        } else {
                            LifecycleCommand::CheckUpdates
                        })
                    })
                }
                UpdateState::Failed(e) => u.tap(
                    "check-again",
                    u.t("emptyStates.tryAgain"),
                    Kind::Row(u.t(crate::feedback::message(OperationError::Update(*e)))),
                    |d| d.lifecycle(LifecycleCommand::CheckUpdates),
                ),
            });
        }
        let mut body = vec![u.card(vec![u.row(header).gap(if compact { 8. } else { 16. })])];
        body.push(u.card(vec![u.row(vec![
                u.button("aboutResources.website", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Website))
                }),
                u.button("aboutResources.docs", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Documentation))
                }),
                u.button("modal.about.source", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Source))
                }),
                u.button("modal.about.feedbackBtn", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Feedback))
                }),
                u.button("shell.footer.helpPopover.credits", Button::Ghost, |d| {
                    d.effects.push(Effect::OpenLink(Link::Credits))
                }),
            ]).wrap()]));
        let mut channel = vec![
            u.heading("settings.about.betaChannelLabel"),
            u.hint("settings.about.betaChannelDesc"),
            u.toggle("settings.about.betaChannelToggleLabel", beta, |d, on| {
                d.edit_preferences(move |p| {
                    p.desktop.update_channel = Some(if on {
                        UpdateChannel::Beta
                    } else {
                        UpdateChannel::Stable
                    })
                })
            }),
        ];
        let check = if u.env.platform == Platform::Linux {
            u.button("settings.about.openReleases", Button::Secondary, |d| {
                d.effects.push(Effect::OpenLink(Link::Releases))
            })
        } else {
            u.button(
                "settings.about.checkBetaUpdateBtn",
                Button::Secondary,
                |d| d.lifecycle(LifecycleCommand::CheckChannel(UpdateChannel::Beta)),
            )
            .active_if(!update_busy)
        };
        channel.push(u.footer(vec![check]));
        body.push(u.card(channel));
        body
    }
}
