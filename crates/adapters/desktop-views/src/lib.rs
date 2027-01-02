//! Desktop presentation. Poll [Desktop::next] alongside native events, then render and
//! deliver the corresponding surfaces and effects. All business operations go through Client.
#![forbid(unsafe_code)]

mod commands;
mod drafts;
mod feedback;
mod guide;
mod history;
mod host;
mod market;
mod metrics;
mod overlay;
mod runtime;
mod settings;
mod shell;
mod showcase;
mod styles;
mod ui;
mod words;

pub use host::*;
/// Per-locale JSON supplements for the host's desktop resource catalog.
pub const ADDITIONAL_MESSAGES: &[(&str, &str)] = &[
    ("en", include_str!("../assets/locales/en.json")),
    ("zh-CN", include_str!("../assets/locales/zh-CN.json")),
    ("zh-TW", include_str!("../assets/locales/zh-TW.json")),
    ("ja", include_str!("../assets/locales/ja.json")),
    ("ko", include_str!("../assets/locales/ko.json")),
    ("es", include_str!("../assets/locales/es.json")),
    ("fr", include_str!("../assets/locales/fr.json")),
    ("de", include_str!("../assets/locales/de.json")),
];
use openless_desktop_ui_kit::{Client, Intent};
use openless_facade::{dictation::*, knowledge::*, lifecycle::*, providers::*};
use std::{collections::HashMap, rc::Rc};
use ui::*;

/// One instance owns the complete window family and its single event cursor.
/// The host supplies a fresh non-zero request seed per client session.
pub struct Desktop {
    env: Environment,
    main_hidden: bool,
    quitting: bool,
    runtime: runtime::Runtime,
    effects: Vec<Effect>,
    targets: Targets,
    focus: Option<Id>,
    showcase: showcase::Showcase,
    commands: Vec<openless_desktop_ui_kit::Shortcut>,
    form_action: Option<(Id, Id)>,
    nav: shell::Navigation,
    notices: feedback::Notices,
    modal: Option<Modal>,
    lifecycle: LifecycleState,
    startup_preferences: Option<SavedPreferences>,
    permissions: Vec<(Permission, PermissionStatus)>,
    microphones: Vec<Microphone>,
    microphones_checked: bool,
    library: Option<KnowledgeState>,
    providers: Option<ProviderState>,
    catalog: Vec<Descriptor>,
    guide: guide::Guide,
    history: history::History,
    metrics: metrics::Metrics,
    styles: styles::Styles,
    words: words::Words,
    market: market::Market,
    settings: settings::Settings,
    overlay: overlay::OverlayState,
}

type Content = Rc<dyn Fn(&Desktop, &Ui<'_>) -> Vec<Control>>;
struct Modal {
    id: Id,
    style: DialogStyle,
    title: &'static str,
    args: Vec<(&'static str, String)>,
    content: Content,
    cancel: Rc<dyn Fn(&mut Desktop)>,
}
impl Desktop {
    pub fn new(client: Client, env: Environment, request_seed: u64) -> Self {
        let mut desktop = Self {
            env,
            main_hidden: false,
            quitting: false,
            runtime: runtime::Runtime::new(client, request_seed),
            effects: vec![],
            targets: HashMap::new(),
            focus: None,
            showcase: Default::default(),
            commands: vec![],
            form_action: None,
            nav: Default::default(),
            notices: Default::default(),
            modal: None,
            lifecycle: LifecycleState::Starting,
            startup_preferences: None,
            permissions: vec![],
            microphones: vec![],
            microphones_checked: false,
            library: None,
            providers: None,
            catalog: vec![],
            guide: Default::default(),
            history: Default::default(),
            metrics: Default::default(),
            styles: Default::default(),
            words: Default::default(),
            market: Default::default(),
            settings: Default::default(),
            overlay: Default::default(),
        };
        desktop.connect();
        desktop
    }
    fn preferences(&self) -> Option<&SavedPreferences> {
        if let Some(editing) = &self.runtime.editing {
            return Some(editing);
        }
        match &self.lifecycle {
            LifecycleState::Running { preferences, .. } => Some(preferences),
            LifecycleState::AwaitingPermissions(_) => self.startup_preferences.as_ref(),
            _ => None,
        }
    }
    pub fn render(&mut self) -> Presentation {
        let theme = match self.preferences().map(|p| p.settings.appearance) {
            Some(Appearance::Dark) => Theme::Dark,
            Some(Appearance::Light) => Theme::Light,
            _ => self.env.system_theme,
        };
        let create = |surface| Ui::new(&self.env, theme, surface);
        let (main_ui, capsule_ui, preview_ui, assistant_ui, tray_ui) = (
            create(Surface::Main),
            create(Surface::Capsule),
            create(Surface::Preview),
            create(Surface::Assistant),
            create(Surface::Tray),
        );
        let mut main = self.main_window(&main_ui);
        main.focus = self.focus.take();
        if matches!(self.nav.page, shell::Page::History | shell::Page::Notes) {
            main.record_list = self.search_field().map(identity);
            main.reveal = self.history.reveal.take();
        }
        if let Some(modal) = &self.modal {
            let id = modal.id;
            main_ui.trap(id);
            main_ui.dismiss(id, Self::cancel_dialog);
            let mut contents = (modal.content)(self, &main_ui);
            if !matches!(modal.style, DialogStyle::Sheet { .. }) {
                contents.extend(self.toast_control(&main_ui));
            }
            main.dialog_style = modal.style;
            let dock = matches!(
                modal.style,
                DialogStyle::Sheet { .. }
                    | DialogStyle::Drawer { .. }
                    | DialogStyle::Pane
                    | DialogStyle::Video
                    | DialogStyle::Preview { .. }
            );
            main.dialog = Some(Dialog {
                id,
                title: main_ui.fmt(modal.title, &modal.args),
                body: if dock {
                    contents
                } else {
                    vec![main_ui.col(contents).scroll(("dialog", modal.title))]
                },
            });
        } else if let Some(video) = self.expanded_tutorial(&main_ui) {
            main.dialog_style = DialogStyle::Video;
            main.dialog = Some(video);
        }
        let matches = main_ui.matches.take();
        let suggestions_ui = create(Surface::Suggestions);
        let capsule = self.capsule(&capsule_ui);
        let preview = self.preview(&preview_ui);
        let assistant = self.assistant(&assistant_ui);
        let suggestions = if capsule.is_none() && preview.is_none() && assistant.is_none() {
            self.suggestion_card(&suggestions_ui)
        } else {
            None
        };
        let mut presentation = Presentation {
            main,
            capsule,
            display_target: self
                .preferences()
                .map(|p| p.settings.desktop.display_target)
                .unwrap_or_default(),
            preview,
            assistant,
            tray: self.tray(&tray_ui),
            suggestions,
            suggestion_position: self
                .preferences()
                .map(|p| {
                    p.settings
                        .capture
                        .vocabulary_learning_settings
                        .suggestion_position
                })
                .unwrap_or_default(),
        };
        self.targets.clear();
        for ui in [
            main_ui,
            capsule_ui,
            preview_ui,
            assistant_ui,
            tray_ui,
            suggestions_ui,
        ] {
            self.targets.extend(ui.targets.into_inner());
        }
        self.install_commands(&mut presentation.main, matches);
        presentation.main.motion = self.showcase.motion.clone();
        for overlay in [
            &mut presentation.capsule,
            &mut presentation.preview,
            &mut presentation.assistant,
            &mut presentation.suggestions,
        ]
        .into_iter()
        .flatten()
        {
            overlay.scene.motion = self.showcase.motion.clone()
        }
        presentation
    }
    pub fn input(&mut self, surface: Surface, event: Intent) {
        if surface == Surface::Main && self.style_submitting() {
            return;
        }
        let id = match &event {
            Intent::ListKey { searching, key } => {
                if self.modal.is_none() && surface == Surface::Main {
                    if !self.settings_key(*searching, *key) {
                        self.record_key(*searching, *key);
                    }
                }
                return;
            }
            Intent::Shortcut(shortcut) => {
                if surface == Surface::Main && self.commands.contains(shortcut) {
                    self.invoke(*shortcut)
                }
                return;
            }
            Intent::Search => {
                if self.modal.is_none() && surface == Surface::Main {
                    self.show_record_list();
                    self.focus = self.search_field().map(identity);
                }
                return;
            }
            Intent::Visibility(id, _)
            | Intent::Media(id, _)
            | Intent::Hover(id, _)
            | Intent::Activate(id)
            | Intent::Dismiss(id)
            | Intent::Edit(id, _)
            | Intent::Select(id, _)
            | Intent::Slide(id, _)
            | Intent::Seek(id, _)
            | Intent::Move(id, _) => *id,
        };
        if let Some(handler) = self.targets.get(&(surface, id)).cloned() {
            // A host can reopen the window without reactivating the whole application.
            if surface == Surface::Main && matches!(event, Intent::Activate(_)) {
                self.main_hidden = false;
            }
            handler(self, event)
        }
    }
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }
    pub fn host(&mut self, event: HostEvent) {
        match event {
            HostEvent::Viewport { width, height } => {
                self.env.width = width;
                self.env.height = height;
            }
            HostEvent::Appearance {
                theme,
                reduce_motion,
            } => {
                self.env.system_theme = theme;
                self.env.reduce_motion = reduce_motion;
            }
            HostEvent::Resources(resources) => self.env.resources = resources,
            HostEvent::Tick { now, uptime } => {
                self.env.now = now;
                self.env.uptime = uptime;
                self.retry_connection();
                self.expire_feedback();
                self.preview_if_due();
                self.poll_sign_in();
                self.expire_checked_key();
                self.poll_sync_login();
                self.expire_overlay();
                self.refresh_pairing();
                self.poll_hotwords();
            }
            HostEvent::Applications(apps) => self.env.applications = apps,
            HostEvent::Calendar(days) => {
                self.env.days = days;
                self.read_metrics();
            }
            HostEvent::CopiedOriginals { request, success } => {
                self.originals_copied(request, success)
            }
            HostEvent::CopyResult(success) => {
                if success {
                    self.notice("common.copied")
                } else {
                    self.error("insertFallbackCard.copyFailed")
                }
            }
            HostEvent::MainHidden => self.hide_main(),
            HostEvent::Reactivated => {
                self.lifecycle(LifecycleCommand::RecheckPermissions);
                if std::mem::take(&mut self.main_hidden) && self.nav.page == shell::Page::Settings {
                    self.load_settings();
                }
            }
            HostEvent::Failed => self.error("common.operationFailed"),
            HostEvent::Chord(keys) => self.bind_chord(keys),
            HostEvent::Picked {
                purpose,
                location,
                label,
            } => match purpose {
                Picker::ModelDirectory => self.move_models(location, label),
                Picker::Workspace => self.overlay.workspace = Some((location, label)),
                Picker::Attachment(ticket) => self.picked_attachment(ticket, location, label),
                Picker::NoteDirectory => {
                    self.effects.push(Effect::SetNoteDirectory(Some(location)))
                }
                Picker::StyleArchive | Picker::Vocabulary | Picker::StyleIcon { .. } => {}
            },
            HostEvent::NoteDirectory(val) => self.history.export_directory = val,
            HostEvent::Archive(bytes) => self.import_style(bytes),
            HostEvent::StyleIcon {
                style,
                revision,
                png,
            } => self.library_change(
                revision,
                vec![KnowledgeChange::SetStyleIcon {
                    style,
                    png: Some(png),
                }],
            ),
            HostEvent::Vocabulary(text) => self.import_words(text),
            HostEvent::QuitRequested => self.request_quit(),
            HostEvent::Close(surface) => self.close_surface(surface),
        }
    }

    fn dialog(
        &mut self,
        title: &'static str,
        content: impl Fn(&Desktop, &Ui<'_>) -> Vec<Control> + 'static,
    ) {
        self.dialog_with_cancel(title, content, |_| {});
    }
    fn dialog_with_cancel(
        &mut self,
        title: &'static str,
        content: impl Fn(&Desktop, &Ui<'_>) -> Vec<Control> + 'static,
        cancel: impl Fn(&mut Desktop) + 'static,
    ) {
        self.modal = Some(Modal {
            id: identity(("dialog", self.new_id())),
            style: DialogStyle::Centered,
            title,
            args: vec![],
            content: Rc::new(content),
            cancel: Rc::new(cancel),
        });
    }
    fn present_as(&mut self, style: DialogStyle) {
        if let Some(modal) = &mut self.modal {
            modal.style = style;
        }
    }
    fn cancel_dialog(&mut self) {
        if let Some(modal) = self.modal.take() {
            (modal.cancel)(self)
        }
    }
    fn confirm(
        &mut self,
        title: &'static str,
        body: &'static str,
        action: impl Fn(&mut Desktop) + 'static,
    ) {
        self.confirm_with(title, body, vec![], action)
    }
    fn confirm_with(
        &mut self,
        title: &'static str,
        body: &'static str,
        args: Vec<(&'static str, String)>,
        action: impl Fn(&mut Desktop) + 'static,
    ) {
        self.confirm_action(title, body, args, "common.confirmAction", action)
    }
    fn confirm_action(
        &mut self,
        title: &'static str,
        body: &'static str,
        args: Vec<(&'static str, String)>,
        button: &'static str,
        action: impl Fn(&mut Desktop) + 'static,
    ) {
        let action = Rc::new(action);
        let values = args.clone();
        self.dialog(title, move |_, u| {
            let action = action.clone();
            vec![
                u.text(u.fmt(body, &values), 14., Weight::Regular, u.p.text),
                u.footer(vec![
                    u.button("common.cancel", Button::Secondary, Self::cancel_dialog),
                    u.button(button, Button::Destructive, move |d| {
                        d.modal = None;
                        action(d)
                    }),
                ]),
            ]
        });
        if let Some(modal) = &mut self.modal {
            modal.style = DialogStyle::Confirm;
            modal.args = args;
        }
    }
    fn t(&self, key: &str) -> String {
        self.env.resources.message(key, &[])
    }
}
