mod cloud;
mod guide;
mod history;
mod navigation;
mod overview;
#[cfg(feature = "desktop-qa")]
mod qa;
mod services;
mod settings;
mod shortcut;
mod state;
mod styles;
mod usage;
mod vocabulary;

use egui::{Color32, Context, Frame, Id, Key, Modal, Modifiers, Ui, ViewportCommand};
use navigation::{Navigation, Page};
use openless_desktop_bridge::{read_message, write_request, Message, Request, VERSION};
use serde_json::Value;
use state::{Actions, Mutation, Store, View};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

const INTERFACE: &str = "cloud_sync_e2ee_get_ui_preferences_snapshot";
const SAVE_INTERFACE: &str = "cloud_sync_e2ee_set_ui_preferences_checked";

pub fn run(install_fonts: fn(&Context), reduce_motion: bool) -> eframe::Result<()> {
    let welcome = read_message(&mut std::io::stdin())
        .map_err(|error| eframe::Error::AppCreation(error.into()))?;
    let Message::Welcome {
        version: VERSION,
        locale,
        today,
    } = welcome
    else {
        return Err(eframe::Error::AppCreation(
            "Incompatible desktop host".into(),
        ));
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title("OpenLess")
        .with_app_id("com.openless.app")
        .with_inner_size([1400.0, 900.0])
        .with_min_inner_size([540.0, 420.0]);
    let viewport =
        match eframe::icon_data::from_png_bytes(include_bytes!("../../../public/AppIcon.png")) {
            Ok(icon) => viewport.with_icon(icon),
            Err(_) => viewport,
        };
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "OpenLess",
        options,
        Box::new(move |creation| {
            let context = &creation.egui_ctx;
            install_fonts(context);
            navigation::install_style(context, reduce_motion);
            context.set_zoom_factor(1.1);
            let (requests, replies) = connect(context.clone())?;
            let mut store = Store::default();
            store.set_today(today);
            let language = language_tag(&locale).to_owned();
            Ok(Box::new(Desktop {
                store,
                requests,
                replies,
                strings: translations(&language)?,
                system_language: language.clone(),
                language,
                interface_revision: 0,
                workspace: Workspace::default(),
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

fn translations(language: &str) -> serde_json::Result<Value> {
    let mut languages: Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/translations.json")))?;
    let mut fallback = languages["en"].take();
    if let (Some(defaults), Some(localized)) = (
        fallback.as_object_mut(),
        languages[language].as_object_mut(),
    ) {
        defaults.append(localized);
    }
    Ok(fallback)
}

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
    settings: settings::Settings,
    usage: usage::Usage,
    settings_open: bool,
    entered_at: Option<f64>,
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
        let theme =
            match self.store.data("get_settings_snapshot")["preferences"]["themeMode"].as_str() {
                Some("dark") => egui::ThemePreference::Dark,
                Some("light") => egui::ThemePreference::Light,
                _ => egui::ThemePreference::System,
            };
        if context.options(|options| options.theme_preference) != theme {
            context.set_theme(theme);
        }
        if self.confirm.is_none()
            && self.store.error.is_none()
            && !self.workspace.settings.capturing()
        {
            if context.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.workspace.settings_open = true;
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
        self.workspace.show(ui, &mut view, self.reduce_motion);
        self.workspace.login.show(ui.ctx(), &mut view);
        if let Some(page) = actions.navigate.take() {
            match page {
                Page::Settings => self.workspace.settings_open = true,
                Page::Ask => self.store.write(&self.requests, Mutation::open_ask()),
                _ => {
                    self.workspace.navigation.page = page;
                    self.workspace.entered_at = Some(ui.input(|input| input.time));
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(confirmation) = actions.confirm.take() {
            self.confirm = Some(confirmation);
            ui.ctx().request_repaint();
        }
        self.store.submit(&self.requests, actions);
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
        self.dialogs(ui.ctx());
        #[cfg(feature = "desktop-qa")]
        if let Some(journey) = &mut self.journey {
            journey.observe(ui.ctx(), &self.strings, self.store.error.as_deref());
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
        if let Some(error) = self.store.error.as_ref() {
            let message = Modal::new(Id::unique("desktop-error")).show(context, |ui| {
                ui.set_max_width(380.0_f32.min(context.content_rect().width() - 48.0));
                ui.heading(label("common.operationFailed"));
                ui.label(
                    self.strings[error.as_str()]
                        .as_str()
                        .unwrap_or(error.as_str()),
                );
                ui.horizontal(|ui| {
                    (
                        ui.button(label("common.close")).clicked(),
                        self.store.can_retry() && ui.button(label("common.retry")).clicked(),
                    )
                })
                .inner
            });
            if message.inner.1 {
                self.store.retry();
                context.request_repaint();
            } else if message.inner.0 || message.should_close() {
                self.store.error = None;
            }
            return;
        }
        if let Some(confirmation) = self.confirm.as_mut() {
            let result = Modal::new(Id::unique("desktop-confirm")).show(context, |ui| {
                ui.set_max_width(420.0_f32.min(context.content_rect().width() - 48.0));
                ui.heading(confirmation.title.as_str());
                if let Some((details, acknowledgment)) = &confirmation.disclosure {
                    ui.label(details.as_str());
                    ui.checkbox(&mut confirmation.acknowledged, acknowledgment.as_str());
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    let cancel = ui.button(label("common.cancel")).clicked();
                    let confirm = ui
                        .add_enabled(
                            confirmation.disclosure.is_none() || confirmation.acknowledged,
                            egui::Button::new(
                                egui::RichText::new(label("common.confirmAction"))
                                    .color(ui.visuals().error_fg_color),
                            ),
                        )
                        .clicked();
                    (cancel, confirm)
                })
                .inner
            });
            if result.inner.1 {
                if let Some(confirmation) = self.confirm.take() {
                    self.store.write(&self.requests, confirmation.mutation);
                }
            } else if result.inner.0 || result.should_close() {
                self.confirm = None;
            }
        }
    }
}

impl Workspace {
    fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, reduce_motion: bool) {
        let guiding = self.guide.active(view);
        if !guiding {
            self.navigation.show(ui, view, self.settings_open);
        }
        let margin = if ui.available_width() < 620.0 { 14 } else { 24 };
        let frame = Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(margin);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if guiding {
                self.guide.show(ui, view, &mut self.settings);
                return;
            }
            if let Some(start) = self.entered_at {
                let elapsed = ui.input(|input| input.time) - start;
                if !reduce_motion && elapsed < 0.24 {
                    let remaining = (1.0 - elapsed / 0.24).clamp(0.0, 1.0) as f32;
                    ui.set_opacity(1.0 - remaining.powi(4));
                    ui.add_space(6.0 * remaining.powi(4));
                    ui.ctx().request_repaint();
                } else {
                    self.entered_at = None;
                }
            }
            let page = self.navigation.page;
            if matches!(page, Page::History | Page::QuickNote | Page::Overview) {
                view.read("history");
            }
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
                Page::Settings | Page::Ask => {}
            });
        });
        if self.settings_open {
            let frame = Frame::popup(ui.style()).inner_margin(20).corner_radius(24);
            let dialog = Modal::new(Id::unique("desktop-settings"))
                .frame(frame)
                .backdrop_color(Color32::from_black_alpha(78))
                .show(ui.ctx(), |ui| {
                    let available = ui.ctx().content_rect().size();
                    let size = (available - egui::vec2(76.0, 76.0)).min(egui::vec2(960.0, 720.0));
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    let close = ui
                        .horizontal(|ui| {
                            ui.heading(view.t("shell.footer.settings"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.button(view.t("common.close")).clicked()
                            })
                            .inner
                        })
                        .inner;
                    ui.add_space(8.0);
                    self.settings.show(ui, view);
                    close
                });
            if dialog.inner || dialog.should_close() {
                self.settings.close();
                self.settings_open = false;
            }
        }
    }
}
