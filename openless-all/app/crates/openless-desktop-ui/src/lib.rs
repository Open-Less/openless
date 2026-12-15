mod agent_loader;
mod cloud;
mod downloads;
mod guide;
mod history;
mod icons;
mod motion;
mod navigation;
mod overview;
mod panels;
#[cfg(feature = "desktop-qa")]
mod qa;
mod services;
mod settings;
mod shortcut;
mod state;
mod styles;
mod ui;
mod updates;
mod usage;
mod vocabulary;

use egui::{Context, Frame, Id, Key, Modal, Modifiers, Ui, ViewportCommand};
use navigation::{Navigation, Page};
use openless_desktop_bridge::{read_message, write_request, Message, Request, VERSION};
use serde_json::Value;
use state::{Actions, Mutation, Store, View};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

const INTERFACE: &str = "cloud_sync_e2ee_get_ui_preferences_snapshot";
const SAVE_INTERFACE: &str = "cloud_sync_e2ee_set_ui_preferences_checked";

pub fn run(install_fonts: fn(&Context), reduce_motion: bool) -> eframe::Result<()> {
    run_window(install_fonts, reduce_motion, Default::default(), |_| Ok(()))
}

pub fn run_window(
    install_fonts: fn(&Context),
    reduce_motion: bool,
    options: eframe::NativeOptions,
    configure: fn(
        &eframe::CreationContext<'_>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
) -> eframe::Result<()> {
    let started = std::time::Instant::now();
    let welcome = read_message(&mut std::io::stdin())
        .map_err(|error| eframe::Error::AppCreation(error.into()))?;
    if let Message::OpenPanel {
        version: VERSION,
        panel,
        locale,
        theme,
        payload,
    } = welcome
    {
        return panels::run(
            panel,
            locale,
            theme,
            payload,
            install_fonts,
            reduce_motion,
            options,
            configure,
        );
    }
    let Message::Welcome {
        version: VERSION,
        locale,
        today,
        settings,
    } = welcome
    else {
        return Err(eframe::Error::AppCreation(
            "Incompatible desktop host".into(),
        ));
    };
    let handshake_ms = started.elapsed().as_millis();
    let size = options
        .viewport
        .inner_size
        .unwrap_or(egui::vec2(1400.0, 900.0));
    let minimum = egui::vec2(540.0, 420.0);
    #[cfg(target_os = "macos")]
    let minimum = minimum.min(size);
    let viewport = options
        .viewport
        .with_title("OpenLess")
        .with_app_id("com.openless.app")
        .with_inner_size(size)
        .with_clamp_size_to_monitor_size(true)
        .with_min_inner_size(minimum);
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_shown(false)
        .with_titlebar_buttons_shown(true);
    let viewport =
        match eframe::icon_data::from_png_bytes(include_bytes!("../../../public/AppIcon.png")) {
            Ok(icon) => viewport.with_icon(icon),
            Err(_) => viewport,
        };
    let options = eframe::NativeOptions {
        viewport,
        ..options
    };
    eframe::run_native(
        "OpenLess",
        options,
        Box::new(move |creation| {
            let context = &creation.egui_ctx;
            let mut store = Store::with_settings(settings);
            apply_theme(context, &store);
            install_fonts(context);
            ui::install_style(context, reduce_motion);
            context.set_zoom_factor(1.1);
            let (requests, replies) = connect(context.clone())?;
            store.set_today(today);
            let language = language_tag(&locale).to_owned();
            let mut workspace = Workspace::default();
            workspace
                .settings
                .startup
                .insert("hostHandshakeMs", handshake_ms);
            workspace
                .settings
                .startup
                .insert("graphicsAndFontsReadyMs", started.elapsed().as_millis());
            Ok(Box::new(Desktop {
                started,
                store,
                requests,
                replies,
                strings: translations(&language)?,
                system_language: language.clone(),
                language,
                interface_revision: 0,
                workspace,
                confirm: None,
                reduce_motion,
                ready: false,
                #[cfg(feature = "desktop-qa")]
                journey: qa::Journey::start(),
            }))
        }),
    )
}

fn language_tag(locale: &str) -> &'static str {
    let locale = locale
        .split('.')
        .next()
        .unwrap_or("en")
        .replace('_', "-")
        .to_lowercase();
    match locale.split('-').next().unwrap_or("en") {
        "zh" if ["hant", "tw", "hk", "mo"]
            .iter()
            .any(|region| locale.contains(region)) =>
        {
            "zh-TW"
        }
        "zh" => "zh-CN",
        "de" => "de",
        "es" => "es",
        "fr" => "fr",
        "ko" => "ko",
        "ja" => "ja",
        _ => "en",
    }
}

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

fn connect(context: Context) -> std::io::Result<(SyncSender<Request>, Receiver<Message>)> {
    let (requests, outgoing) = mpsc::sync_channel(32);
    let (incoming, replies) = mpsc::sync_channel(16);
    let writer_context = context.clone();
    std::thread::Builder::new()
        .name("desktop-requests".into())
        .spawn(move || {
            let mut output = std::io::stdout().lock();
            for request in outgoing {
                if write_request(&mut output, &request).is_err() {
                    writer_context.send_viewport_cmd(ViewportCommand::Close);
                    break;
                }
            }
        })?;
    std::thread::Builder::new()
        .name("desktop-replies".into())
        .spawn(move || {
            let mut input = std::io::stdin().lock();
            while let Ok(message) = read_message(&mut input) {
                if incoming.send(message).is_err() {
                    return;
                }
                context.request_repaint();
            }
            drop(incoming);
            context.request_repaint();
        })?;
    Ok((requests, replies))
}

struct Desktop {
    started: std::time::Instant,
    store: Store,
    requests: SyncSender<Request>,
    replies: Receiver<Message>,
    strings: Value,
    system_language: String,
    language: String,
    interface_revision: u64,
    workspace: Workspace,
    confirm: Option<state::Confirmation>,
    reduce_motion: bool,
    ready: bool,
    #[cfg(feature = "desktop-qa")]
    journey: Option<qa::Journey>,
}

#[derive(Default)]
struct Workspace {
    guide: guide::Guide,
    navigation: Navigation,
    overview: overview::Overview,
    history: history::History,
    notes: history::History,
    vocabulary: vocabulary::Vocabulary,
    corrections: vocabulary::Vocabulary,
    styles: styles::Styles,
    login: styles::Login,
    updates: updates::Updates,
    downloads: downloads::Downloads,
    sync_prompt: cloud::SetupPrompt,
    settings: settings::Settings,
    usage: usage::Usage,
    settings_open: bool,
    provider_prompt_handled: bool,
    transition: motion::PageTransition,
    settings_visible: bool,
}

fn apply_theme(context: &Context, store: &Store) {
    let theme = match store.data("get_settings_snapshot")["preferences"]["themeMode"].as_str() {
        Some("dark") => egui::ThemePreference::Dark,
        Some("light") => egui::ThemePreference::Light,
        _ => egui::ThemePreference::System,
    };
    if context.options(|options| options.theme_preference) != theme {
        context.set_theme(theme);
    }
}

impl eframe::App for Desktop {
    #[cfg(feature = "desktop-qa")]
    fn raw_input_hook(&mut self, context: &Context, input: &mut egui::RawInput) {
        if let Some(journey) = &mut self.journey {
            journey.input(context, input);
        }
    }

    fn logic(&mut self, context: &Context, _: &mut eframe::Frame) {
        loop {
            match self.replies.try_recv() {
                Ok(Message::Today(day)) => self.store.set_today(day),
                Ok(Message::DownloadProgress(progress)) => {
                    self.workspace.downloads.general(progress)
                }
                Ok(Message::LocalModelProgress(progress)) => {
                    self.workspace.downloads.local(progress)
                }
                Ok(Message::Focus) => {
                    context.send_viewport_cmd(ViewportCommand::Minimized(false));
                    context.send_viewport_cmd(ViewportCommand::Focus);
                }
                Ok(message) => self.store.receive(message),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    context.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
        }
        apply_theme(context, &self.store);
        if self.confirm.is_none()
            && self.store.error.is_none()
            && !self.workspace.settings.capturing()
            && !self.workspace.updates.visible()
            && self.workspace.guide.finished()
        {
            if context.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.workspace.open_settings(None);
            }
            if context.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::R)) {
                self.store.invalidate("*");
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let cancel_capture = self.store.shortcut.failed()
            || self.confirm.is_some()
            || self.store.error.is_some()
            || ui.input(|input| !input.focused || input.viewport().close_requested());
        self.workspace.settings.begin_capture_frame(cancel_capture);
        let mut actions = Actions::default();
        let mut language_changed = false;
        if self.interface_revision != self.store.revision(INTERFACE) {
            self.interface_revision = self.store.revision(INTERFACE);
            let preferences = &self.store.data(INTERFACE)["preferences"];
            let zoom = match preferences["fontScale"].as_str() {
                Some("small") => 0.9,
                Some("medium") => 1.0,
                _ => 1.1,
            };
            if (ui.ctx().zoom_factor() - zoom).abs() > 0.001 {
                ui.ctx().set_zoom_factor(zoom);
            }
            let locale = match preferences["locale"].as_str() {
                None | Some("system") => self.system_language.as_str(),
                Some(tag) => language_tag(tag),
            };
            if locale != self.language {
                if let Ok(strings) = translations(locale) {
                    self.language = locale.into();
                    self.strings = strings;
                    language_changed = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        let mut view = View {
            store: &self.store,
            strings: &self.strings,
            locale: &self.language,
            actions: &mut actions,
        };
        view.read("get_settings_snapshot");
        view.read(INTERFACE);
        if language_changed {
            view.run(
                "set_remote_locale",
                serde_json::json!({"locale":self.language}),
                &[],
            );
        }
        self.workspace
            .settings
            .apply_typography(ui.ctx(), &mut view);
        self.workspace.show(ui, &mut view, self.reduce_motion);
        self.workspace.settings.finish_edits(&mut view);
        if !self.ready {
            self.workspace
                .settings
                .startup
                .insert("firstLayoutMs", self.started.elapsed().as_millis());
        }
        if view.settled("get_settings_snapshot") && view.settled("get_desktop_onboarding_state") {
            self.workspace
                .settings
                .startup
                .entry("initialDataMs")
                .or_insert_with(|| self.started.elapsed().as_millis());
        }
        self.workspace.login.show(ui.ctx(), &mut view);
        self.workspace.downloads.show(ui, &mut view);
        if self.workspace.guide.finished() {
            let blocked = self.confirm.is_some() || self.workspace.settings.capturing();
            self.workspace.updates.show(ui, &mut view, blocked);
            let modal = blocked
                || self.workspace.settings_visible
                || self.workspace.settings_open
                || self.workspace.updates.visible()
                || !self.workspace.provider_prompt_handled
                || (!cloud::SetupPrompt::owns_modal(ui)
                    && !ui.memory(|memory| memory.allows_interaction(ui.layer_id())));
            if self.workspace.sync_prompt.show(ui, &mut view, modal) {
                self.workspace.settings.open_cloud();
                self.workspace.settings_open = true;
                ui.ctx().request_repaint();
            }
        }
        if let Some(page) = actions.navigate.take() {
            match page {
                Page::Settings => self.workspace.open_settings(actions.service),
                _ => {
                    if self.workspace.navigation.page != page {
                        self.workspace.navigation.page = page;
                        if page == Page::Ask {
                            self.store.write(&self.requests, Mutation::open_ask());
                        }
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(confirmation) = actions.confirm.take() {
            self.confirm = Some(confirmation);
            ui.ctx().request_repaint();
        }
        self.store.submit(&self.requests, actions);
        if self.store.needs_settings_retry() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(40));
        }
        let holding_keys = ui.input(|input| !input.keys_down.is_empty() || input.modifiers.any());
        let capturing = (self.workspace.settings.finish_capture_frame()
            || (self.store.shortcut.ready() && holding_keys))
            && !cancel_capture;
        if let Some(error) = self.store.shortcut.update(capturing, &self.requests) {
            self.store.error = Some(error);
        }
        if self.store.shortcut.needs_repaint() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        motion::paint_toasts(ui);
        self.dialogs(ui.ctx());
        #[cfg(feature = "desktop-qa")]
        if let Some(journey) = &mut self.journey {
            journey.observe(
                ui.ctx(),
                &self.strings,
                self.store.error.as_deref(),
                &self.workspace.settings.startup,
            );
        }
        if !self.ready {
            self.ready = self
                .requests
                .try_send(Request {
                    id: 0,
                    command: "frame_ready".into(),
                    args: Value::from(VERSION),
                })
                .is_ok();
        }
    }
}

impl Desktop {
    fn dialogs(&mut self, context: &Context) {
        let label = |key: &str| self.strings[key].as_str().unwrap_or_default();
        let modal_frame = |ui: &Ui| {
            let dark = ui.visuals().dark_mode;
            let fill = if dark {
                egui::Color32::from_rgb(30, 31, 35)
            } else {
                egui::Color32::WHITE
            };
            let stroke = egui::Stroke::new(
                1.0,
                if dark {
                    egui::Color32::from_rgb(52, 53, 58)
                } else {
                    egui::Color32::from_rgb(228, 228, 231)
                },
            );
            Frame::new()
                .fill(fill)
                .stroke(stroke)
                .corner_radius(22)
                .inner_margin(24)
        };
        if let Some(error) = self.store.error.as_ref() {
            let id = Id::unique("desktop-error");
            let mut close = false;
            let mut retry = false;
            let message = Modal::new(id)
                .backdrop_color(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 148))
                .frame(Frame::NONE)
                .show(context, |ui| {
                    motion::paint_modal_enter(ui, id, |ui| {
                        modal_frame(ui).show(ui, |ui| {
                            let width = 380.0_f32.min(context.content_rect().width() - 64.0).max(240.0);
                            ui.set_width(width);
                            ui.horizontal(|ui| {
                                icons::icon(ui, "alert", 18.0, ui.visuals().error_fg_color);
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(label("common.operationFailed"))
                                        .font(ui::semibold(17.0)),
                                );
                            });
                            ui.add_space(10.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        self.strings[error.as_str()]
                                            .as_str()
                                            .unwrap_or(error.as_str()),
                                    )
                                    .size(13.5)
                                    .weak(),
                                )
                                .wrap(),
                            );
                            ui.add_space(18.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                if self.store.can_retry()
                                    && ui::primary_pill_button(ui, label("common.retry"), true)
                                        .clicked()
                                {
                                    retry = true;
                                }
                                if ui::secondary_button(ui, None, label("common.close"), true)
                                    .clicked()
                                {
                                    close = true;
                                }
                            });
                        });
                    });
                });
            if retry {
                self.store.retry();
                context.request_repaint();
            } else if close || message.should_close() {
                self.store.error = None;
            }
            return;
        }
        if let Some(confirmation) = self.confirm.as_mut() {
            let id = Id::unique("desktop-confirm");
            let mut cancel = false;
            let mut confirm = false;
            let result = Modal::new(id)
                .backdrop_color(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 148))
                .frame(Frame::NONE)
                .show(context, |ui| {
                    motion::paint_modal_enter(ui, id, |ui| {
                        modal_frame(ui).show(ui, |ui| {
                            let width = 420.0_f32.min(context.content_rect().width() - 64.0).max(260.0);
                            ui.set_width(width);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(confirmation.title.as_str())
                                        .font(ui::semibold(17.0)),
                                )
                                .wrap(),
                            );
                            if let Some((details, acknowledgment)) = &confirmation.disclosure {
                                ui.add_space(10.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(details.as_str())
                                            .size(13.0)
                                            .line_height(Some(19.5))
                                            .weak(),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(10.0);
                                ui.checkbox(&mut confirmation.acknowledged, acknowledgment.as_str());
                            }
                            ui.add_space(20.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                let enabled =
                                    confirmation.disclosure.is_none() || confirmation.acknowledged;
                                if ui::danger_outline_button(
                                    ui,
                                    None,
                                    label("common.confirmAction"),
                                    enabled,
                                )
                                .clicked()
                                {
                                    confirm = true;
                                }
                                if ui::secondary_button(ui, None, label("common.cancel"), true)
                                    .clicked()
                                {
                                    cancel = true;
                                }
                            });
                        });
                    });
                });
            if confirm {
                if let Some(confirmation) = self.confirm.take() {
                    self.store.write(&self.requests, confirmation.mutation);
                }
            } else if cancel || result.should_close() {
                self.confirm = None;
            }
        }
    }
}

impl Workspace {
    fn provider_prompt(&mut self, ui: &Ui, view: &View<'_>) {
        let credentials = view.data("get_credentials");
        if self.provider_prompt_handled || !credentials.is_object() || self.settings_open {
            return;
        }
        if view.success("set_desktop_onboarding_finished") > 0 || guide::configured(credentials) {
            self.provider_prompt_handled = true;
            return;
        }
        self.provider_prompt_handled = ui::dialog(
            ui,
            "provider-setup",
            view.t("shell.providerPrompt.title"),
            352.0,
            |ui| {
                ui.label(
                    egui::RichText::new(view.t("shell.providerPrompt.body"))
                        .size(12.5)
                        .line_height(Some(19.0))
                        .weak(),
                );
                ui.add_space(8.0);
                if ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(view.t("cloudSync.restore")),
                    )
                    .clicked()
                {
                    self.settings.open_cloud();
                    self.settings_open = true;
                    return true;
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(view.t("shell.providerPrompt.later")).clicked() {
                        return true;
                    }
                    if ui
                        .button(view.t("shell.providerPrompt.openSettings"))
                        .clicked()
                    {
                        self.open_settings(Some(if credentials["pipelineMode"] == "multimodal" {
                            2
                        } else {
                            0
                        }));
                        return true;
                    }
                    false
                })
                .inner
            },
        );
        if self.provider_prompt_handled {
            ui.ctx().request_repaint();
        }
    }

    fn open_settings(&mut self, service: Option<usize>) {
        if !self.settings_open {
            self.settings.open(service);
            self.settings_open = true;
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, reduce_motion: bool) {
        ui::title_bar(ui);
        let guiding = self.guide.active(view);
        let opening = self.settings_open && !guiding;
        let amount = if reduce_motion {
            if opening {
                1.0
            } else {
                0.0
            }
        } else {
            ui.ctx().animate_bool_with_time_and_easing(
                Id::unique("settings-workspace"),
                opening,
                if opening { 0.24 } else { 0.14 },
                if opening {
                    motion::ease_out_strong
                } else {
                    motion::ease_in
                },
            )
        };
        if opening || (amount > 0.0 && !guiding) {
            self.settings_visible = true;
            ui.multiply_opacity(amount);
            let close = self.settings.show_workspace(ui, view);
            let reopen = self.settings.take_reopen_guide();
            if close || reopen {
                self.settings_open = false;
                if reopen {
                    self.guide.reopen();
                }
                ui.ctx().request_repaint();
            }
            return;
        }
        if self.settings_visible {
            self.settings.close();
            self.settings_visible = false;
            self.navigation.restore_focus = !guiding;
        }
        if !guiding {
            self.navigation.show(ui, view);
            if let Some(page) = view.actions.navigate {
                if !matches!(page, Page::Settings | Page::Ask) {
                    view.actions.navigate = None;
                    if self.navigation.page != page {
                        self.navigation.page = page;
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        let margin = if ui.available_width() < 620.0 { 14 } else { 24 };
        let mut padding = egui::Margin::same(margin);
        if guiding {
            let narrow = ui.available_width() <= 700.0;
            padding = egui::Margin::symmetric(if narrow { 20 } else { 32 }, 24);
            if !cfg!(windows) {
                padding.top = if narrow { 44 } else { 48 };
            }
        } else if cfg!(target_os = "macos") && ui.ctx().content_rect().width() >= 760.0 {
            padding.top = 38;
        }
        let frame = Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(padding);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if guiding {
                self.guide.show(ui, view, &mut self.settings);
                return;
            }
            let (page, pose) = self
                .transition
                .frame(ui, self.navigation.page, reduce_motion);
            if matches!(page, Page::History | Page::QuickNote | Page::Overview) {
                view.read("history");
            }
            pose.paint(ui, |ui| {
                ui.push_id(page, |ui| match page {
                    Page::Overview => self.overview.show(ui, view),
                    Page::History => self.history.show(ui, view, false),
                    Page::QuickNote => self.notes.show(ui, view, true),
                    Page::Vocab => self.vocabulary.show(ui, view, false),
                    Page::Corrections => self.corrections.show(ui, view, true),
                    Page::Style | Page::AppStyles | Page::Marketplace => {
                        self.styles.show(ui, view, page)
                    }
                    Page::Translation => self.settings.translation(ui, view),
                    Page::Usage => self.usage.show(ui, view),
                    Page::Ask => {
                        let title = view.t("selectionAsk.title");
                        ui.heading(title);
                        ui.add_space(12.0);
                        ui::panel(ui).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if ui
                                .add_enabled(
                                    !view.busy("ask_window_open"),
                                    egui::Button::new(title),
                                )
                                .clicked()
                            {
                                view.run("ask_window_open", Value::Null, &[]);
                            }
                            if let Some(error) = view.data("ask_window_open").as_str() {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                        });
                    }
                    Page::Settings => {}
                });
            });
        });
        if !guiding {
            self.provider_prompt(ui, view);
        }
    }
}
