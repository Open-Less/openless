mod ask;
mod cards;
mod voice;

use crate::{icons, ui as design};
use egui::{vec2, Context, Frame, Key, Margin, RichText, Sense, Ui, ViewportCommand};
use openless_desktop_bridge::{Message, Panel, Request, VERSION};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

struct Labels {
    values: Value,
    locale: &'static str,
}

impl Labels {
    fn t(&self, key: &'static str) -> &str {
        self.values[key].as_str().unwrap_or(key)
    }

    fn text(&self, zh: &'static str, en: &'static str) -> &'static str {
        if self.locale.starts_with("zh") {
            zh
        } else {
            en
        }
    }

    fn error<'a>(&'a self, message: &'a str) -> &'a str {
        let code = message.split(':').next().unwrap_or(message);
        match code {
            "voiceEditFieldChanged" => self.t("voiceEdit.errors.voiceEditFieldChanged"),
            "voiceEditTargetUnavailable" => self.t("voiceEdit.errors.voiceEditTargetUnavailable"),
            "askReferenceUnavailable" => self.t("askTurnReference.askReferenceUnavailable"),
            "askReferenceNewConversationRequired" => {
                self.t("askTurnReference.askReferenceNewConversationRequired")
            }
            "askSessionChanged" => self.t("askTurnReference.askSessionChanged"),
            _ => self.values[message].as_str().unwrap_or(message),
        }
    }
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

struct Connection {
    sender: SyncSender<Request>,
    next: u64,
    pending: HashMap<u64, (&'static str, Value)>,
    intent_session: Option<Value>,
    error: Option<String>,
    refresh: bool,
}

impl Connection {
    fn busy(&self, command: &str) -> bool {
        self.pending.values().any(|(name, _)| *name == command)
    }

    fn send(&mut self, command: &'static str, mut args: Value) -> bool {
        if self.busy(command) {
            return false;
        }
        if matches!(
            command,
            "confirm_selection_voice_intent_prompt" | "cancel_selection_voice_intent_prompt"
        ) {
            if let Some(id) = &self.intent_session {
                args["sessionId"] = id.clone();
            }
        }
        let id = self.next;
        self.next += 1;
        let request = Request {
            id,
            command: command.into(),
            args,
        };
        // A reply only needs the attachment identity, never the encoded image.
        let pending_args = if command == "ask_add_dropped_image" {
            json!({"conversationId":request.args["conversationId"]})
        } else {
            request.args.clone()
        };
        if self.sender.try_send(request).is_err() {
            self.error = Some("common.operationFailed".into());
            return false;
        }
        self.pending.insert(id, (command, pending_args));
        true
    }
}

enum Content {
    Ask(ask::Ask),
    Voice(voice::Voice),
    Card(cards::Card),
}

impl Content {
    fn new(kind: Panel, payload: Value) -> Self {
        match kind {
            Panel::Ask | Panel::QuickAnswer => Self::Ask(ask::Ask::new(kind)),
            Panel::VoiceEdit | Panel::SelectionIntent => Self::Voice(voice::Voice::new(kind)),
            _ => Self::Card(cards::Card::new(kind, payload)),
        }
    }
}

struct Window {
    panel: Panel,
    labels: Labels,
    content: Content,
    connection: Connection,
    incoming: Receiver<Message>,
    started: Instant,
    ready: bool,
    closing: bool,
    #[cfg(feature = "desktop-qa")]
    journey: Option<crate::qa::Journey>,
}

fn size(panel: Panel, payload: &Value) -> egui::Vec2 {
    match panel {
        Panel::Ask => vec2(640.0, 300.0),
        Panel::VoiceEdit => vec2(480.0, 620.0),
        Panel::SelectionIntent => vec2(420.0, 280.0),
        Panel::Vocabulary => vec2(
            320.0,
            72.0 + 36.0
                * payload
                    .as_array()
                    .or_else(|| payload["items"].as_array())
                    .map_or(1, Vec::len)
                    .clamp(1, 6) as f32,
        ),
        Panel::InsertFallback => vec2(360.0, 260.0),
        Panel::QuickAnswer => vec2(540.0, 520.0),
        Panel::Capsule => vec2(460.0, 108.0),
    }
}

fn apply_theme(context: &Context, theme: &str) {
    context.set_theme(match theme {
        "dark" => egui::ThemePreference::Dark,
        "light" => egui::ThemePreference::Light,
        _ => egui::ThemePreference::System,
    });
}

pub(super) fn run(
    panel: Panel,
    locale: String,
    theme: String,
    payload: Value,
    install_fonts: fn(&Context),
    reduce_motion: bool,
    mut options: eframe::NativeOptions,
    configure: fn(
        &eframe::CreationContext<'_>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
) -> eframe::Result<()> {
    let compact = matches!(
        panel,
        Panel::Vocabulary | Panel::InsertFallback | Panel::Capsule
    );
    let viewport = egui::ViewportBuilder::default()
        .with_title(format!("OpenLess · {panel:?}"))
        .with_app_id("com.openless.app")
        .with_inner_size(size(panel, &payload))
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(!compact)
        .with_active(!panel.passive())
        .with_always_on_top()
        .with_taskbar(false)
        .with_clamp_size_to_monitor_size(true);
    let initial = cards::placement(&payload["cardLayout"], size(panel, &payload));
    options.viewport = if let Some(rect) = initial {
        viewport
            .with_position(rect.min)
            .with_inner_size(rect.size())
    } else if compact {
        viewport
    } else {
        viewport.with_min_inner_size([360.0, 240.0])
    };
    options.centered = initial.is_none();
    eframe::run_native(
        "OpenLess",
        options,
        Box::new(move |creation| {
            configure(creation)?;
            let context = &creation.egui_ctx;
            install_fonts(context);
            design::install_style(context, reduce_motion);
            apply_theme(context, &theme);
            let (sender, incoming) = crate::connect(context.clone())?;
            let locale = crate::language_tag(&locale);
            let labels = Labels {
                values: crate::translations(locale)?,
                locale,
            };
            Ok(Box::new(Window {
                panel,
                labels,
                content: Content::new(panel, payload),
                connection: Connection {
                    sender,
                    next: 1,
                    pending: HashMap::new(),
                    intent_session: None,
                    error: None,
                    refresh: true,
                },
                incoming,
                started: Instant::now(),
                ready: false,
                closing: false,
                #[cfg(feature = "desktop-qa")]
                journey: crate::qa::Journey::start_panel(panel),
            }))
        }),
    )
}

impl Window {
    fn receive(&mut self, context: &Context, message: Message) {
        let connection = &mut self.connection;
        match message {
            Message::OpenPanel {
                version: VERSION,
                panel,
                locale,
                theme,
                payload,
            } if panel == self.panel => {
                // Repeated opens share the same process. Preserve the capsule's
                // ordering fence and the current fallback card's presentation ID.
                if let Content::Card(card) = &mut self.content {
                    if panel == Panel::Capsule {
                        card.event(connection, "capsule:state", payload);
                        apply_theme(context, &theme);
                        return;
                    }
                    if panel == Panel::InsertFallback && card.has_newer_presentation(&payload) {
                        return;
                    }
                }
                apply_theme(context, &theme);
                let locale = crate::language_tag(&locale);
                if self.labels.locale != locale {
                    if let Ok(values) = crate::translations(locale) {
                        self.labels = Labels { values, locale };
                    }
                }
                self.started = Instant::now();
                connection.error = None;
                connection.refresh = true;
                if !panel.passive() {
                    context.send_viewport_cmd(ViewportCommand::Focus);
                }
                if let Content::Ask(ask) = &mut self.content {
                    ask.activate(connection);
                } else {
                    connection.pending.clear();
                    connection.intent_session = None;
                    context.send_viewport_cmd(ViewportCommand::InnerSize(size(panel, &payload)));
                    self.content = Content::new(panel, payload);
                }
            }
            Message::PanelEvent { name, payload } if name == "interface:changed" => {
                if let Some(theme) = payload["theme"].as_str() {
                    apply_theme(context, theme);
                }
                if let Some(tag) = payload["locale"].as_str() {
                    let locale = crate::language_tag(tag);
                    if self.labels.locale != locale {
                        if let Ok(values) = crate::translations(locale) {
                            self.labels = Labels { values, locale };
                        }
                    }
                }
            }
            Message::PanelEvent { name, payload } => match &mut self.content {
                Content::Ask(ask) => ask.event(context, connection, &name, payload),
                Content::Voice(voice) => {
                    if name == "selection-voice-intent:shown" {
                        connection.intent_session = None;
                    }
                    voice.event(connection, &name)
                }
                Content::Card(card) => card.event(connection, &name, payload),
            },
            Message::Reply { id, result } => {
                let Some((command, args)) = connection.pending.remove(&id) else {
                    return;
                };
                let data = match result {
                    Ok(data) => data,
                    Err(error) => {
                        connection.error = Some(error);
                        match &mut self.content {
                            Content::Voice(voice) => voice.failed(command, connection),
                            Content::Ask(ask) => ask.failed(command, connection),
                            Content::Card(card) => card.failed(command, &args, connection),
                        }
                        return;
                    }
                };
                if command == "get_selection_voice_intent_prompt" {
                    connection.intent_session =
                        data.get("sessionId").filter(|id| id.is_string()).cloned();
                }
                match &mut self.content {
                    Content::Ask(ask) => ask.reply(context, connection, command, args, data),
                    Content::Voice(voice) => voice.reply(connection, command, args, data),
                    Content::Card(card) => card.reply(command, args, data),
                }
            }
            _ => {}
        }
    }
}

impl eframe::App for Window {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    #[cfg(feature = "desktop-qa")]
    fn raw_input_hook(&mut self, context: &Context, input: &mut egui::RawInput) {
        if let Some(journey) = &mut self.journey {
            journey.input(context, input);
        }
    }

    fn logic(&mut self, context: &Context, _: &mut eframe::Frame) {
        loop {
            match self.incoming.try_recv() {
                Ok(message) => self.receive(context, message),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.closing = true;
                    context.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if self.closing {
            return;
        }
        let context = ui.ctx().clone();
        let requested = context.input(|input| input.viewport().close_requested());
        if requested {
            context.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let composing = matches!(&self.content, Content::Ask(ask) if ask.composing(&context));
        let dismiss = requested
            || (!composing
                && !egui::Popup::is_any_open(&context)
                && context
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape)));
        let connection = &mut self.connection;
        let frame = if self.panel == Panel::Capsule {
            Frame::NONE
        } else {
            Frame::new()
                .fill(ui.visuals().panel_fill)
                .corner_radius(18)
                .stroke(ui.visuals().window_stroke)
                .inner_margin(Margin::same(15))
        };
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if ui.style().animation_time > 0.0 {
                let progress = (self.started.elapsed().as_secs_f32() / 0.16).min(1.0);
                if progress < 1.0 {
                    ui.multiply_opacity(1.0 - (1.0 - progress).powi(3));
                    context.request_repaint();
                }
            }
            if let Some(message) = connection.error.as_deref() {
                let message = self.labels.error(message);
                let close = ui.horizontal_top(|ui| {
                    let close =
                        design::icon_button(ui, "x", self.labels.t("common.close"), 22.0, true);
                    ui.add(
                        egui::Label::new(RichText::new(message).color(ui.visuals().error_fg_color))
                            .truncate(),
                    )
                    .on_hover_text(message);
                    close.clicked()
                });
                if close.inner {
                    connection.error = None;
                }
            }
            match &mut self.content {
                Content::Ask(ask) => ask.show(ui, &self.labels, connection, dismiss, requested),
                Content::Voice(voice) => voice.show(ui, &self.labels, connection, dismiss),
                Content::Card(card) => card.show(ui, &self.labels, connection, dismiss),
            }
            crate::motion::paint_toasts(ui);
        });
        if !self.ready {
            self.ready = connection
                .sender
                .try_send(Request {
                    id: 0,
                    command: "frame_ready".into(),
                    args: Value::from(VERSION),
                })
                .is_ok();
        }
        #[cfg(feature = "desktop-qa")]
        if let Some(journey) = &mut self.journey {
            journey.observe(
                &context,
                &self.labels.values,
                connection.error.as_deref(),
                &Default::default(),
            );
        }
    }
}

fn header(ui: &mut Ui, labels: &Labels, icon: &str, title: &str, hint: &str) -> bool {
    let mut close = false;
    let response = ui
        .horizontal(|ui| {
            icons::icon(ui, icon, 18.0, ui.visuals().hyperlink_color);
            let width = (ui.available_width() - 40.0).max(1.0);
            ui.add_sized(
                [width, 26.0],
                egui::Label::new(RichText::new(title).font(design::semibold(17.0))).truncate(),
            )
            .on_hover_text(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close =
                    design::icon_button(ui, "x", labels.t("common.close"), 28.0, true).clicked();
            });
        })
        .response;
    let mut rect = response.rect;
    rect.max.x -= 32.0;
    if ui
        .interact(rect, response.id.with("drag"), Sense::drag())
        .drag_started()
    {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if !hint.is_empty() {
        ui.add(egui::Label::new(RichText::new(hint).weak()).truncate())
            .on_hover_text(hint);
    }
    ui.separator();
    close
}
