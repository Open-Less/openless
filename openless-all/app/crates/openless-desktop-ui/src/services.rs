use crate::{icons, ui as design};
use egui::{self, vec2, Align, Color32, Layout, RichText, Stroke, Vec2};
use serde_json::{json, Value};

mod channel_list;
mod credentials;
mod models;
mod navigation;
mod tools;
pub(crate) use navigation::models_available;

pub(crate) const MODELS: usize = 4;
pub(crate) const CONNECTIONS: usize = 5;

const STATUS: &str = "get_credentials";
const ASR: &str = "services.channels.asr";
const LLM: &str = "services.channels.llm";
const DESCRIPTORS: &str = "services.descriptors";
const INVALIDATE: &[&str] = &[
    ASR,
    LLM,
    STATUS,
    "get_settings_snapshot",
    "services.models",
    "services.check",
];

#[derive(Default)]
pub(crate) struct Services {
    kind: usize,
    provider: String,
    created_before: Option<u64>,
    editor: Option<credentials::Editor>,
    tools: tools::Tools,
    mode_save: Option<u64>,
    preparing_suite: Option<u64>,
    siwc_refresh_at: f64,
    siwc_generation: u64,
    initialized: bool,
    models: models::Models,
    row_testing: Option<(String, f64, u64)>,
}

pub(crate) fn pipeline(prefs: &Value) -> &'static str {
    match prefs["pipelineMode"].as_str() {
        Some("multimodal") if prefs["multimodalPipelineEnabled"] == true => "multimodal",
        Some("deepseek") => "deepseek",
        _ => "traditional",
    }
}

pub(crate) fn activate(view: &mut crate::View<'_>, mode: &str) {
    view.edit("/pipelineMode", json!(mode));
    view.edit("/multimodalPipelineEnabled", json!(true));
    view.actions.invalidate.push(STATUS);
}

impl Services {
    pub(crate) fn pending(&self) -> bool {
        self.preparing_suite.is_some()
            || self
                .editor
                .as_ref()
                .is_some_and(credentials::Editor::pending)
    }

    pub(crate) fn select(&mut self, kind: usize) {
        self.clear_sensitive();
        self.editor = None;
        self.provider.clear();
        self.created_before = None;
        self.tools = tools::Tools::default();
        self.row_testing = None;
        self.kind = kind;
        self.initialized = true;
    }

    pub(crate) fn clear_sensitive(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.clear_sensitive();
        }
    }

    pub(crate) fn connections(&self) -> bool {
        self.kind == CONNECTIONS
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.render(ui, view, false);
    }

    pub(crate) fn setup(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, kind: usize) {
        if self.kind != kind || !self.initialized {
            self.select(kind);
        }
        self.render(ui, view, true);
    }

    fn start_create(&mut self, view: &mut crate::View<'_>) {
        let Some(first) = items(view.data(DESCRIPTORS)).iter().find(|d| available(d)) else {
            return;
        };
        let provider = string(first, "providerType").to_owned();
        self.provider = provider.clone();
        self.created_before = Some(view.success("create_channel"));
        view.run(
            "create_channel",
            json!({"kind": self.kind_name(), "providerType": provider, "name": ""}),
            INVALIDATE,
        );
    }

    fn close_editor(&mut self, view: &mut crate::View<'_>, kind: &str) {
        if let Some(mut editor) = self.editor.take() {
            let recycle = editor.is_draft && !editor.touched && !editor.provider.is_empty();
            let id = editor.provider.clone();
            editor.clear_sensitive();
            if recycle {
                view.run(
                    "delete_channel_if_blank",
                    json!({"kind": kind, "id": id}),
                    INVALIDATE,
                );
            }
        }
        self.tools = tools::Tools::default();
    }

    fn render(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, setup: bool) {
        if !view.busy("update_setting_fields") {
            if self
                .mode_save
                .take()
                .is_some_and(|previous| view.success("update_setting_fields") > previous)
            {
                view.actions.invalidate.push(STATUS);
                ui.ctx().request_repaint();
            }
        }
        view.read(STATUS);
        if !setup {
            self.navigation(ui, view);
            if self.kind == CONNECTIONS {
                return;
            }
            if self.kind == MODELS {
                self.models.show(ui, view);
                return;
            }
        }
        let kind = self.kind_name();
        if self.kind < 3 {
            view.query(
                DESCRIPTORS,
                "list_provider_descriptors",
                json!({"kind":kind}),
            );
            if view.loading(DESCRIPTORS) {
                ui.spinner();
                return;
            }
            if !view.data(DESCRIPTORS).is_array() {
                self.retry_editor(ui, view, DESCRIPTORS);
                return;
            }
        }
        if self.kind == 3 {
            view.read("desktop_deepseek_status");
            if view.loading("desktop_deepseek_status") {
                ui.spinner();
                return;
            }
            if !view.data("desktop_deepseek_status").is_object() {
                self.retry_editor(ui, view, "desktop_deepseek_status");
                return;
            }
            if self.editor.is_none() {
                self.editor = Some(credentials::Editor::suite());
            }
            if let Some(editor) = &mut self.editor {
                editor.show(ui, view, &Value::Null);
            }
            return;
        }
        if self.kind == 2 {
            self.omni(ui, view);
            return;
        }
        let key = self.channel_key();
        view.query(key, "list_channels", json!({"kind":kind}));
        if !view.loading(key) && view.data(key).is_null() {
            self.retry_editor(ui, view, key);
            return;
        }
        // Complete inline row test if running.
        if let Some((testing_id, started_at, _)) = self.row_testing.clone() {
            if !view.loading("services.row.check") {
                self.row_testing = None;
                if let Some(passed) = view.data("services.row.check")["ok"]
                    .as_bool()
                    .filter(|_| view.settled("services.row.check"))
                {
                    let now = ui.input(|i| i.time);
                    let latency =
                        ((now - started_at).max(0.0) * 1000.0).min(u32::MAX as f64) as u32;
                    view.run(
                        "record_channel_test",
                        json!({
                            "kind": kind,
                            "id": testing_id,
                            "ok": passed,
                            "latencyMs": if passed { Some(latency) } else { None },
                            "error": if passed { None } else { Some("validateFailed") },
                        }),
                        &[ASR, LLM],
                    );
                }
            }
        }
        // Open centered channel editor modal right after `create_channel` returns the new channel.
        if !view.loading(key)
            && self
                .created_before
                .is_some_and(|previous| view.success("create_channel") > previous)
        {
            let created = view.data("create_channel");
            if let Some(channel) = items(view.data(key)).iter().find(|channel| {
                created.is_string()
                    && &channel["id"] == created
                    && string(channel, "providerType") == self.provider
            }) {
                let preset = descriptor(view.data(DESCRIPTORS), &self.provider);
                if !preset.is_null() {
                    self.editor = Some(credentials::Editor::channel(kind, channel, preset, true));
                    self.tools = tools::Tools::default();
                }
            }
            self.created_before = None;
        }

        // In onboarding (`setup == true`), render editor inline inside onboarding's existing modal.
        if setup && self.editor.is_some() {
            if !self.pending() && ui.button(view.t("settings.channels.backToList")).clicked() {
                self.close_editor(view, kind);
                return;
            }
            self.render_editor_body(ui, view, kind, key, true);
            return;
        }

        // Render the channel list behind (always visible behind the modal backdrop, matching Image #1).
        let can_add =
            !view.busy("create_channel") && items(view.data(DESCRIPTORS)).iter().any(available);
        if channel_list::heading(ui, view, kind, can_add) {
            self.start_create(view);
        }
        let channels = items(view.data(key));
        if channels.is_empty() {
            if view.loading(key) {
                ui.spinner();
            } else if channel_list::empty(ui, view, kind, can_add) {
                self.start_create(view);
            }
        }
        let active = view.prefs()[if self.kind == 0 {
            "activeAsrProvider"
        } else {
            "activeLlmProvider"
        }]
        .as_str()
        .unwrap_or_default();
        for (index, channel) in channels.iter().enumerate() {
            let id = string(channel, "id");
            let is_active = id == active;
            ui.push_id(id, |ui| {
                channel_list::channel(ui, is_active, |ui| {
                    let desc = descriptor(view.data(DESCRIPTORS), string(channel, "providerType"));
                    let label = provider_label(desc, string(channel, "providerType"), view);
                    let name = string(channel, "name").trim();
                    let display = if name.is_empty() { &label } else { name };
                    let mut enabled = boolean(channel, "enabled");
                    let can_test = string(desc, "validationProbe") != "unsupported";
                    let is_testing = self
                        .row_testing
                        .as_ref()
                        .is_some_and(|(tid, _, _)| tid == id);

                    ui.horizontal_top(|ui| {
                        // Left: reorder affordance + channel title/badges/status
                        let left_h = ui
                            .vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    // Subtle reorder grip arrows
                                    if channels.len() > 1 {
                                        for (glyph, offset) in [("↑", -1_isize), ("↓", 1_isize)] {
                                            let dest = index
                                                .checked_add_signed(offset)
                                                .filter(|d| *d < channels.len());
                                            if ui
                                                .add_enabled(
                                                    dest.is_some()
                                                        && !view.busy("reorder_channels"),
                                                    egui::Button::new(
                                                        RichText::new(glyph)
                                                            .size(11.0)
                                                            .color(ui.visuals().weak_text_color()),
                                                    )
                                                    .frame(false)
                                                    .min_size(vec2(16.0, 18.0)),
                                                )
                                                .on_hover_text(view.t("settings.channels.orderHint"))
                                                .clicked()
                                            {
                                                let mut ids: Vec<&str> = channels
                                                    .iter()
                                                    .map(|c| string(c, "id"))
                                                    .collect();
                                                if let Some(dest) = dest {
                                                    ids.swap(index, dest);
                                                }
                                                view.run(
                                                    "reorder_channels",
                                                    json!({"kind":kind,"ids":ids}),
                                                    INVALIDATE,
                                                );
                                            }
                                        }
                                    }
                                    ui.label(
                                        RichText::new(display).font(design::semibold(14.0)),
                                    );
                                    if is_active {
                                        design::pill_badge(
                                            ui,
                                            view.t("settings.channels.current"),
                                            design::BadgeTone::Blue,
                                        );
                                    } else if !enabled {
                                        design::pill_badge(
                                            ui,
                                            view.t("settings.channels.disabled"),
                                            design::BadgeTone::Neutral,
                                        );
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if !name.is_empty() {
                                        ui.label(RichText::new(&label).size(12.0).weak());
                                        ui.label(RichText::new("·").size(12.0).weak());
                                    }
                                    let subtitle = if string(desc, "authRequirement") == "none" {
                                        view.t("settings.channels.localModelManaged")
                                    } else if !string(desc, "defaultModel").is_empty() {
                                        string(desc, "defaultModel")
                                    } else {
                                        view.t("settings.channels.modelNotSet")
                                    };
                                    ui.label(RichText::new(subtitle).size(12.0).weak());
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    test_status(ui, view, &channel["lastTest"]);
                                });
                            })
                            .response
                            .rect
                            .height();

                        // Right: Verify + Enabled switch + Edit button (bounded to left column height so card never stretches).
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width().max(120.0), left_h.max(36.0)),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let edit_label = view.t("settings.channels.edit");
                            let fg = design::secondary(ui);
                            let pencil = egui::Atom::paint(Vec2::splat(13.0), move |ui, args| {
                                icons::paint(ui, "line-pencil", args.rect.center(), 13.0, fg);
                            });
                            let edit_btn = egui::Button::new((
                                pencil,
                                RichText::new(edit_label).font(design::medium(12.5)).color(fg),
                            ))
                            .gap(5.0)
                            .corner_radius(10)
                            .min_size(vec2(0.0, 30.0));
                            if ui.add(edit_btn).clicked() && !desc.is_null() {
                                self.editor = Some(credentials::Editor::channel(
                                    kind, channel, desc, false,
                                ));
                                self.tools = tools::Tools::default();
                            }

                            // Compact spring switch + "启用"
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new(view.t("settings.channels.enabled"))
                                        .size(12.5)
                                        .weak(),
                                );
                                let toggled = ui
                                    .add_enabled_ui(!view.busy("set_channel_enabled"), |ui| {
                                        design::inline_switch(
                                            ui,
                                            view.t("settings.channels.enabled"),
                                            &mut enabled,
                                            true,
                                        )
                                    })
                                    .inner;
                                if toggled {
                                    view.run(
                                        "set_channel_enabled",
                                        json!({"kind":kind,"id":channel["id"],"enabled":enabled}),
                                        INVALIDATE,
                                    );
                                }
                            });

                            if can_test {
                                let verify_label = view.t(if is_testing {
                                    "settings.channels.verifying"
                                } else {
                                    "settings.channels.verify"
                                });
                                if ui
                                    .add_enabled(
                                        !is_testing && !view.loading("services.row.check"),
                                        egui::Button::new(
                                            RichText::new(verify_label)
                                                .font(design::medium(12.5))
                                                .color(design::secondary(ui)),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    let attempt = ui.ctx().cumulative_frame_nr();
                                    let now = ui.input(|i| i.time);
                                    self.row_testing = Some((id.to_owned(), now, attempt));
                                    view.query(
                                        "services.row.check",
                                        "validate_provider_credentials",
                                        json!({"kind":kind,"channelId":id,"attempt":attempt}),
                                    );
                                }
                            }
                        });
                    });
                });
            });
            ui.add_space(6.0);
        }
        self.channel_failover(ui, view, kind, &channels, active);
        ui.add_space(38.0);
        ui.label(
            RichText::new(view.t("settings.providers.credentialStorageNotice"))
                .size(12.0)
                .line_height(Some(19.2))
                .weak(),
        );

        // Centered Modal Channel Editor (1:1 with User Image #1 & React ChannelEditor.tsx).
        if self.editor.is_some() {
            self.render_channel_modal(ui, view, kind, key);
        }
    }

    fn render_channel_modal(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        kind: &'static str,
        key: &'static str,
    ) {
        let Some((is_draft, channel_id, delete_name)) = self.editor.as_ref().map(|e| {
            let desc = descriptor(view.data(DESCRIPTORS), &e.provider_type);
            let fallback = provider_label(desc, &e.provider_type, view);
            (
                e.is_draft,
                e.provider.clone(),
                e.display_name(&fallback).to_owned(),
            )
        }) else {
            return;
        };

        let title = view.t(if is_draft {
            "settings.channels.createTitle"
        } else {
            "settings.channels.editTitle"
        });
        let kind_badge = view.t(if kind == "asr" {
            "settings.channels.asrTitle"
        } else {
            "settings.channels.llmTitle"
        });

        let modal_id = egui::Id::unique(("channel-editor-modal", &channel_id));
        let dark = ui.visuals().dark_mode;
        let card_fill = if dark {
            Color32::from_rgb(30, 31, 35)
        } else {
            Color32::WHITE
        };
        let card_stroke = Stroke::new(
            1.0,
            if dark {
                Color32::from_rgb(52, 53, 58)
            } else {
                Color32::from_rgb(228, 228, 231)
            },
        );

        let mut close_requested = false;
        let mut save_clicked = false;
        let mut delete_clicked = false;

        let modal = egui::Modal::new(modal_id)
            .backdrop_color(Color32::from_rgba_unmultiplied(0, 0, 0, 148))
            .frame(
                egui::Frame::new()
                    .fill(card_fill)
                    .stroke(card_stroke)
                    .corner_radius(22)
                    .inner_margin(0),
            )
            .show(ui.ctx(), |ui| {
                crate::motion::paint_modal_enter(ui, modal_id, |ui| {
                    let screen = ui.ctx().content_rect();
                    let modal_w = (screen.width() - 80.0).clamp(320.0, 580.0);
                    ui.set_width(modal_w);

                    // Header
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(24, 20))
                        .show(ui, |ui| {
                            ui.set_width(modal_w - 48.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.label(RichText::new(title).font(design::semibold(18.0)));
                                design::pill_badge(ui, kind_badge, design::BadgeTone::Neutral);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if design::icon_button(
                                        ui,
                                        "close",
                                        view.t("common.close"),
                                        28.0,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        close_requested = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(view.t("settings.channels.autoSaveHint"))
                                    .size(12.5)
                                    .weak(),
                            );
                        });
                    credentials::hairline(ui);

                    // Scrollable Body
                    let max_body_h = (screen.height() - 200.0).clamp(180.0, 580.0);
                    egui::ScrollArea::vertical()
                        .id_salt(("channel-modal-body", &channel_id))
                        .max_height(max_body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(24, 20))
                                .show(ui, |ui| {
                                    ui.set_width(modal_w - 48.0);
                                    self.render_editor_body(ui, view, kind, key, false);
                                });
                        });

                    credentials::hairline(ui);

                    // Sticky Footer (left: red outlined delete; right: auto-save hint + blue Save pill)
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(24, 16))
                        .show(ui, |ui| {
                            ui.set_width(modal_w - 48.0);
                            ui.horizontal(|ui| {
                                let busy = self.pending() || view.busy("delete_channel");
                                if design::danger_outline_button(
                                    ui,
                                    Some("line-trash"),
                                    view.t("settings.channels.delete"),
                                    !busy,
                                )
                                .clicked()
                                {
                                    delete_clicked = true;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    if design::primary_pill_button(
                                        ui,
                                        view.t("style.pack.save"),
                                        !busy,
                                    )
                                    .clicked()
                                    {
                                        save_clicked = true;
                                    }
                                    ui.label(
                                        RichText::new(view.t("modal.autoSaveHint"))
                                            .size(12.0)
                                            .weak(),
                                    );
                                });
                            });
                        });
                });
            });

        if delete_clicked {
            view.confirm(
                view.t("settings.channels.deleteScope")
                    .replace("{{name}}", &delete_name),
                "delete_channel",
                json!({"kind": kind, "id": channel_id}),
                INVALIDATE,
            );
        } else if save_clicked {
            if let Some(editor) = &mut self.editor {
                editor.touched = true;
                editor.flush_all(view);
            }
            if !self.pending() {
                self.close_editor(view, kind);
            }
        } else if close_requested || modal.should_close() {
            self.close_editor(view, kind);
        }
    }

    fn render_editor_body(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        kind: &'static str,
        key: &'static str,
        setup: bool,
    ) {
        let mut siwc_channel = None;
        let mut drop_editor = false;
        let mut open_models = false;

        if let Some(editor) = &mut self.editor {
            let channel = items(view.data(key))
                .iter()
                .find(|channel| string(channel, "id") == editor.provider);
            if let Some(channel) = channel {
                let desc = descriptor(view.data(DESCRIPTORS), string(channel, "providerType"));
                if desc.is_null() {
                    self.retry_editor(ui, view, DESCRIPTORS);
                    return;
                }
                if editor.provider_type != string(channel, "providerType") {
                    if editor.pending() {
                        self.retry_editor(ui, view, key);
                        return;
                    }
                    let was_draft = editor.is_draft;
                    let was_touched = editor.touched;
                    *editor = credentials::Editor::channel(kind, channel, desc, was_draft);
                    editor.touched = was_touched;
                    self.tools = tools::Tools::default();
                }
                let changing = view.busy("set_channel_provider_type") || view.loading(key);
                let editable = !changing
                    && !editor.pending()
                    && !view.loading("services.check")
                    && !view.loading("services.models");

                credentials::section_heading(
                    ui,
                    "cloud",
                    view.t("settings.channels.connectionTitle"),
                );
                ui.add_space(12.0);

                // Provider selector row (2-column, matching Image #1)
                let mut picked_provider: Option<String> = None;
                ui.add_enabled_ui(editable, |ui| {
                    let current_label = provider_label(desc, &editor.provider_type, view);
                    credentials::form_row(
                        ui,
                        view.t("settings.channels.providerLabel"),
                        None,
                        false,
                        |ui| {
                            credentials::styled_combo(
                                ui,
                                ("channel-provider", &editor.provider),
                                &current_label,
                                ui.available_width(),
                                |ui| {
                                    for preset in items(view.data(DESCRIPTORS))
                                        .iter()
                                        .filter(|item| available(item))
                                    {
                                        let provider = string(preset, "providerType");
                                        let label = provider_label(preset, provider, view);
                                        let selected = provider == editor.provider_type;
                                        if ui.selectable_label(selected, label.as_str()).clicked()
                                            && !selected
                                        {
                                            picked_provider = Some(provider.to_owned());
                                        }
                                    }
                                },
                            );
                        },
                    );
                });
                if let Some(provider) = picked_provider {
                    editor.touched = true;
                    view.run(
                        "set_channel_provider_type",
                        json!({"kind":kind,"id":channel["id"],"providerType":provider}),
                        INVALIDATE,
                    );
                }
                ui.add_space(14.0);

                ui.add_enabled_ui(!changing, |ui| {
                    editor.show_connection_fields(ui, view, desc, false);
                    editor.show_model_fields(ui, view, desc);
                });

                if !setup
                    && kind == "asr"
                    && models::supported(view)
                    && matches!(
                        editor.provider_type.as_str(),
                        "sherpa-onnx-local" | "foundry-local-whisper"
                    )
                {
                    let foundry = editor.provider_type == "foundry-local-whisper";
                    let manage = ui
                        .add_enabled_ui(!changing && !editor.pending(), |ui| {
                            self.models.picker(ui, view, foundry)
                        })
                        .inner;
                    if manage {
                        open_models = true;
                    }
                } else {
                    self.tools.show(
                        ui,
                        view,
                        kind,
                        Some(string(channel, "id")),
                        desc,
                        changing || editor.pending(),
                    );
                    if !changing && string(desc, "authRequirement") == "siwc" {
                        siwc_channel = Some(string(channel, "id").to_owned());
                    }
                }
            } else if !view.loading(key) {
                if editor.pending() {
                    self.retry_editor(ui, view, key);
                    return;
                }
                drop_editor = true;
            } else {
                loading(ui, view, key);
            }
        }
        if drop_editor {
            self.clear_sensitive();
            self.editor = None;
            return;
        }
        if open_models {
            self.select(MODELS);
            ui.ctx().request_repaint();
            return;
        }
        if let Some(channel) = siwc_channel {
            self.siwc(ui, view, &channel);
        }
    }

    fn channel_failover(
        &self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        kind: &str,
        channels: &[Value],
        active: &str,
    ) {
        let mode = pipeline(view.prefs());
        if mode == "deepseek" || mode == "multimodal" {
            return;
        }
        let field = if kind == "asr" {
            "asrFailoverChannels"
        } else {
            "llmFailoverChannels"
        };
        let pointer = if kind == "asr" {
            "/asrFailoverChannels"
        } else {
            "/llmFailoverChannels"
        };
        let approvals = view.prefs()[field]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let descriptors = items(view.data(DESCRIPTORS));
        let choices = openless_desktop_bridge::failover::backup_choices(
            kind,
            channels,
            (!active.is_empty()).then_some(active),
            &descriptors,
            &approvals,
        );
        if choices.is_empty() {
            return;
        }
        let approved_count = choices.iter().filter(|c| c.approved).count();
        let title = view
            .t("settings.channels.failoverTitle")
            .replace("{{n}}", &approved_count.to_string());
        let desc = view.t(if kind == "asr" {
            "settings.channels.failoverAsr"
        } else {
            "settings.channels.failoverLlm"
        });
        ui.add_space(12.0);
        egui::CollapsingHeader::new(RichText::new(title).size(13.0))
            .id_salt(("channel-failover", kind))
            .show(ui, |ui| {
                ui.label(RichText::new(desc).size(12.0).weak());
                ui.add_space(6.0);
                let busy = view.busy("update_setting_fields");
                for choice in &choices {
                    let descriptor = descriptor(view.data(DESCRIPTORS), &choice.provider_type);
                    let display = if choice.name.is_empty() {
                        provider_label(descriptor, &choice.provider_type, view)
                    } else {
                        choice.name.clone()
                    };
                    let mut checked = choice.approved;
                    let label = format!("{}. {display}", choice.rank);
                    if ui
                        .add_enabled(!busy, egui::Checkbox::new(&mut checked, label))
                        .changed()
                    {
                        let updated = openless_desktop_bridge::failover::approve_backup(
                            &approvals,
                            &choice.id,
                            &choice.provider_type,
                            checked,
                        );
                        view.edit(pointer, Value::Array(updated));
                    }
                }
            });
    }

    fn retry_editor(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, key: &'static str) {
        if ui.button(view.t("common.retry")).clicked() {
            view.actions.invalidate.push(key);
        }
        if self.pending() && ui.button(view.t("common.cancel")).clicked() {
            self.select(self.kind);
        }
    }

    fn omni(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let current = view.prefs()["activeOmniProvider"]
            .as_str()
            .unwrap_or_default();
        let mut selected = self
            .editor
            .as_ref()
            .map(|editor| editor.provider.as_str())
            .unwrap_or(current)
            .to_owned();
        ui.add_enabled_ui(!self.pending(), |ui| {
            credentials::styled_combo(
                ui,
                "services.omni.provider",
                &provider_label(
                    descriptor(view.data(DESCRIPTORS), &selected),
                    &selected,
                    view,
                ),
                ui.available_width(),
                |ui| {
                    for descriptor in items(view.data(DESCRIPTORS)) {
                        ui.selectable_value(
                            &mut selected,
                            string(descriptor, "providerType").to_owned(),
                            provider_label(descriptor, string(descriptor, "providerType"), view),
                        );
                    }
                },
            );
        });
        let descriptor = descriptor(view.data(DESCRIPTORS), &selected);
        if descriptor.is_null() {
            self.retry_editor(ui, view, DESCRIPTORS);
            return;
        }
        if self
            .editor
            .as_ref()
            .is_none_or(|editor| editor.provider != selected)
        {
            self.clear_sensitive();
            self.editor = Some(credentials::Editor::omni(&selected, descriptor));
            self.tools = tools::Tools::default();
        }
        ui.add_space(10.0);
        if button(
            ui,
            view,
            "set_active_omni_provider",
            "style.pack.activate",
            selected != current && !self.pending(),
        ) {
            view.run(
                "set_active_omni_provider",
                json!({"provider":selected}),
                INVALIDATE,
            );
        }
        ui.add_space(12.0);
        if let Some(editor) = &mut self.editor {
            editor.show(ui, view, descriptor);
            self.tools.show(
                ui,
                view,
                "omni",
                Some(&selected),
                descriptor,
                editor.has_input(),
            );
        }
    }

    fn siwc(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, channel: &str) {
        const KEY: &str = "services.siwc";
        let now = ui.input(|input| input.time);
        let status = view.data(KEY);
        if string(status, "state") == "authorizing"
            && now >= self.siwc_refresh_at
            && !view.loading(KEY)
        {
            self.siwc_generation += 1;
            self.siwc_refresh_at = now + 1.0;
        }
        view.query(
            KEY,
            "siwc_status",
            json!({"channelId":channel,"generation":self.siwc_generation}),
        );
        if view.loading(KEY) {
            ui.spinner();
            return;
        }
        panel(ui, |ui| {
            if let Some(label) = view.localized(&format!("siwc.states.{}", string(status, "state")))
            {
                ui.strong(label);
            }
            ui.horizontal_wrapped(|ui| {
                for (action, label) in [
                    ("sign_in", "siwc.reauthorize"),
                    ("add_account", "siwc.addAccount"),
                    ("enable_usage", "siwc.enableUsage"),
                    ("cancel", "siwc.cancel"),
                    ("retry", "siwc.retry"),
                ] {
                    let applicable = match action {
                        "cancel" => string(status, "state") == "authorizing",
                        "enable_usage" => string(status, "state") == "usage_disabled",
                        "retry" => string(status, "state") == "usage_limited",
                        "add_account" => {
                            string(status, "state") != "authorizing"
                                && !items(&status["accounts"]).is_empty()
                        }
                        _ => string(status, "state") != "authorizing",
                    };
                    if !applicable {
                        continue;
                    }
                    if button(ui, view, "siwc_action", label, true) {
                        view.run(
                            "siwc_action",
                            json!({"channelId":channel,"action":action,"registrationId":null}),
                            &[KEY, STATUS, LLM, "services.siwc.models"],
                        );
                    }
                }
                if button(
                    ui,
                    view,
                    "siwc_action",
                    "siwc.disconnect",
                    !status["account"].is_null(),
                ) {
                    view.confirm(
                        view.t("siwc.disconnect").to_owned(),
                        "siwc_action",
                        json!({"channelId":channel,"action":"disconnect","registrationId":null}),
                        &[KEY, STATUS, LLM, "services.siwc.models"],
                    );
                }
            });
            for account in items(&status["accounts"]) {
                if ui
                    .add_enabled(
                        !view.busy("siwc_action"),
                        egui::Button::new(string(account, "label"))
                            .selected(account["id"] == status["account"]["id"]),
                    )
                    .clicked()
                {
                    view.run("siwc_action", json!({"channelId":channel,"action":"select","registrationId":account["id"]}), &[KEY, STATUS, LLM, "services.siwc.models"]);
                }
            }
            if string(status, "state") == "connected" {
                view.query(
                    "services.siwc.models",
                    "siwc_models",
                    json!({"channelId":channel}),
                );
                if view.loading("services.siwc.models") {
                    ui.spinner();
                } else {
                    egui::CollapsingHeader::new(view.t("settings.channels.availableModels")).show(ui, |ui| {
                        for model in items(view.data("services.siwc.models")) {
                            if ui.add_enabled(!view.busy("set_credential"), egui::Button::new(string(model, "slug")).wrap()).clicked() {
                                view.run("set_credential", json!({"account":"ark.model_id","provider":channel,"value":model["slug"]}), INVALIDATE);
                            }
                        }
                    });
                }
            }
        });
        if string(status, "state") == "authorizing" {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn kind_name(&self) -> &'static str {
        match self.kind {
            0 => "asr",
            1 => "llm",
            _ => "omni",
        }
    }
    fn channel_key(&self) -> &'static str {
        if self.kind == 0 {
            ASR
        } else {
            LLM
        }
    }
}

fn string<'value>(value: &'value Value, key: &str) -> &'value str {
    value[key].as_str().unwrap_or_default()
}
fn boolean(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or(false)
}
fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn descriptor<'value>(catalog: &'value Value, provider: &str) -> &'value Value {
    items(catalog)
        .iter()
        .find(|descriptor| string(descriptor, "providerType") == provider)
        .unwrap_or(&Value::Null)
}
fn provider_label(descriptor: &Value, fallback: &str, view: &crate::View<'_>) -> String {
    let key = format!(
        "settings.providers.presets.{}",
        string(descriptor, "labelKey")
    );
    view.localized(&key).unwrap_or(fallback).to_owned()
}
fn panel(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}
fn button(
    ui: &mut egui::Ui,
    view: &crate::View<'_>,
    command: &str,
    label: &'static str,
    enabled: bool,
) -> bool {
    ui.add_enabled(
        enabled && !view.busy(command),
        egui::Button::new(view.t(label)).wrap(),
    )
    .clicked()
}
fn loading(ui: &mut egui::Ui, view: &crate::View<'_>, key: &str) {
    if view.loading(key) {
        ui.spinner();
        ui.weak(view.t("common.loading"));
    } else {
        ui.weak(view.t("settings.channels.empty"));
    }
}
fn test_status(ui: &mut egui::Ui, view: &crate::View<'_>, test: &Value) {
    ui.weak(view.t(if test.is_null() {
        "settings.channels.notVerified"
    } else if boolean(test, "ok") {
        "settings.channels.passed"
    } else {
        "settings.channels.failedPlain"
    }));
    if let Some(latency) = test["latencyMs"].as_u64() {
        ui.weak(
            view.t("settings.channels.elapsed")
                .replace("{{ms}}", &latency.to_string()),
        );
    }
}
fn available(descriptor: &Value) -> bool {
    let provider = string(descriptor, "providerType");
    if provider.starts_with("experimental-")
        || matches!(
            provider,
            "local-qwen3" | "bailian-qwen3-realtime" | "bailian-fun-asr-flash"
        )
    {
        return false;
    }
    if cfg!(target_os = "macos")
        && matches!(
            provider,
            "local-qwen3-mlx" | "local-qwen3-c" | "local-whisper" | "apple-whisper"
        )
    {
        return false;
    }
    match provider {
        "apple-speech" => cfg!(target_os = "macos"),
        "foundry-local-whisper" => cfg!(target_os = "windows"),
        _ => true,
    }
}
