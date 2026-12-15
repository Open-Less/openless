use super::*;
use crate::{icons, ui as design};
use egui::{vec2, Align, Frame, Layout, Rect, RichText, Sense, Stroke, Vec2};
use openless_desktop_bridge::credentials::{
    choice_label, fields, validate_field, CredentialField as Field, FieldControl, FieldSection,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const CREDS_KEY: &str = "services.channel.creds";

pub(super) struct Editor {
    pub(super) provider: String,
    pub(super) provider_type: String,
    pub(super) is_draft: bool,
    pub(super) touched: bool,
    kind: &'static str,
    name: String,
    original_name: String,
    fields: Vec<Field>,
    values: BTreeMap<String, String>,
    saved_values: BTreeMap<String, String>,
    revealed: BTreeSet<String>,
    copied_until: BTreeMap<String, f64>,
    loaded_key: String,
    loaded_revision: u64,
    save_queue: VecDeque<(String, String)>,
    in_flight_account: Option<String>,
    in_flight_value: String,
    saved_flash: bool,
    save_before: Option<u64>,
    suite_input: String,
    suite_voice: bool,
    saved_voice: bool,
    suite_revision: u64,
    rename_before: Option<u64>,
    submitted_name: String,
}

impl Editor {
    pub(super) fn channel(
        kind: &'static str,
        channel: &Value,
        descriptor: &Value,
        is_draft: bool,
    ) -> Self {
        Self::new(
            kind,
            string(channel, "id"),
            string(channel, "providerType"),
            string(channel, "name"),
            descriptor,
            is_draft,
        )
    }

    pub(super) fn omni(provider: &str, descriptor: &Value) -> Self {
        Self::new("omni", provider, provider, "", descriptor, false)
    }

    pub(super) fn suite() -> Self {
        Self::new("deepseek", "", "deepseek", "", &Value::Null, false)
    }

    fn new(
        kind: &'static str,
        provider: &str,
        provider_type: &str,
        name: &str,
        descriptor: &Value,
        is_draft: bool,
    ) -> Self {
        let field_list = fields(kind, descriptor);
        let mut values = BTreeMap::new();
        for f in &field_list {
            if !f.default_value.is_empty() && !f.secret {
                values.insert(f.account.to_owned(), f.default_value.clone());
            }
        }
        Self {
            provider: provider.to_owned(),
            provider_type: provider_type.to_owned(),
            is_draft,
            touched: false,
            kind,
            name: name.to_owned(),
            original_name: name.to_owned(),
            fields: field_list,
            values,
            saved_values: BTreeMap::new(),
            revealed: BTreeSet::new(),
            copied_until: BTreeMap::new(),
            loaded_key: String::new(),
            loaded_revision: 0,
            save_queue: VecDeque::new(),
            in_flight_account: None,
            in_flight_value: String::new(),
            saved_flash: false,
            save_before: None,
            suite_input: String::new(),
            suite_voice: false,
            saved_voice: false,
            suite_revision: 0,
            rename_before: None,
            submitted_name: String::new(),
        }
    }

    pub(super) fn display_name<'a>(&'a self, fallback: &'a str) -> &'a str {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            fallback
        } else {
            trimmed
        }
    }

    pub(super) fn has_input(&self) -> bool {
        if self.kind == "deepseek" {
            return !self.suite_input.is_empty();
        }
        self.fields.iter().any(|field| self.is_dirty(field))
    }

    pub(super) fn pending(&self) -> bool {
        self.save_before.is_some()
            || self.rename_before.is_some()
            || !self.save_queue.is_empty()
            || (self.kind == "deepseek"
                && (!self.suite_input.is_empty() || self.saved_voice != self.suite_voice))
    }

    pub(super) fn clear_sensitive(&mut self) {
        wipe(&mut self.suite_input);
        for value in self.values.values_mut() {
            wipe(value);
        }
        for value in self.saved_values.values_mut() {
            wipe(value);
        }
        for (_, mut value) in self.save_queue.drain(..) {
            wipe(&mut value);
        }
        wipe(&mut self.in_flight_value);
        self.values.clear();
        self.saved_values.clear();
        self.revealed.clear();
    }

    fn is_dirty(&self, field: &Field) -> bool {
        let current = self
            .values
            .get(field.account)
            .map(String::as_str)
            .unwrap_or_default()
            .trim();
        let baseline = self
            .saved_values
            .get(field.account)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
            .unwrap_or(if field.secret { "" } else { &field.default_value })
            .trim();
        current != baseline
    }

    fn queue_save(&mut self, account: &str, value: String) {
        self.touched = true;
        self.saved_flash = false;
        self.save_queue.retain(|(existing, _)| existing != account);
        self.save_queue.push_back((account.to_owned(), value));
    }

    pub(super) fn flush_all(&mut self, view: &mut crate::View<'_>) {
        if (self.kind == "asr" || self.kind == "llm")
            && self.name.trim() != self.original_name.trim()
            && self.rename_before.is_none()
            && !view.busy("rename_channel")
        {
            self.touched = true;
            self.rename_before = Some(view.success("rename_channel"));
            self.submitted_name = self.name.trim().to_owned();
            view.run(
                "rename_channel",
                json!({"kind":self.kind,"id":self.provider,"name":self.submitted_name}),
                &[ASR, LLM],
            );
        }
        let dirty: Vec<(String, String)> = self
            .fields
            .iter()
            .filter(|f| self.is_dirty(f))
            .filter_map(|f| {
                let value = self
                    .values
                    .get(f.account)
                    .cloned()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if validate_field(f.account, &value, &f.choices).is_some() {
                    return None;
                }
                Some((f.account.to_owned(), value))
            })
            .collect();
        for (account, value) in dirty {
            self.queue_save(&account, value);
        }
        self.pump_saves(view);
    }

    fn pump_saves(&mut self, view: &mut crate::View<'_>) {
        if self.save_before.is_some() || view.busy("set_credential") {
            return;
        }
        if let Some((account, value)) = self.save_queue.pop_front() {
            self.save_before = Some(view.success("set_credential"));
            self.in_flight_account = Some(account.clone());
            self.in_flight_value = value.clone();
            let provider = if self.provider.is_empty() {
                None
            } else {
                Some(self.provider.as_str())
            };
            view.run(
                "set_credential",
                json!({"account": account, "provider": provider, "value": value}),
                INVALIDATE,
            );
        }
    }

    fn sync_loaded(&mut self, view: &mut crate::View<'_>) {
        if self.fields.is_empty() || self.kind == "deepseek" {
            return;
        }
        let accounts: Vec<&str> = self.fields.iter().map(|f| f.account).collect();
        let cache_tag = format!("{}:{}:{}", self.kind, self.provider, self.provider_type);
        view.query(
            CREDS_KEY,
            "read_channel_credentials",
            json!({
                "provider": if self.provider.is_empty() { Value::Null } else { json!(self.provider) },
                "accounts": accounts,
            }),
        );
        let revision = view.revision(CREDS_KEY);
        if !view.loading(CREDS_KEY)
            && view.settled(CREDS_KEY)
            && (self.loaded_key != cache_tag || self.loaded_revision != revision)
        {
            if let Some(map) = view.data(CREDS_KEY).as_object() {
                for field in &self.fields {
                    let stored = map
                        .get(field.account)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let was_dirty = self.loaded_key == cache_tag && self.is_dirty(field);
                    self.saved_values
                        .insert(field.account.to_owned(), stored.clone());
                    if !was_dirty {
                        let effective = if !stored.is_empty() {
                            stored
                        } else if !field.secret {
                            field.default_value.clone()
                        } else {
                            String::new()
                        };
                        self.values.insert(field.account.to_owned(), effective);
                    }
                }
                self.loaded_key = cache_tag;
                self.loaded_revision = revision;
            }
        }
    }

    pub(super) fn tick_async(&mut self, view: &mut crate::View<'_>) {
        let native_suite = self.kind == "deepseek";
        let save_command = if native_suite {
            "desktop_deepseek_save"
        } else {
            "set_credential"
        };
        if native_suite && self.suite_revision != view.revision("desktop_deepseek_status") {
            self.suite_revision = view.revision("desktop_deepseek_status");
            if self.saved_voice == self.suite_voice || self.save_before.is_some() {
                self.suite_voice = view.data("desktop_deepseek_status")["voice"] == "tide";
            }
            self.saved_voice = view.data("desktop_deepseek_status")["voice"] == "tide";
        }
        if let Some(previous) = self.rename_before {
            if !view.busy("rename_channel") {
                if view.success("rename_channel") > previous {
                    self.original_name.clone_from(&self.submitted_name);
                    self.name.clone_from(&self.submitted_name);
                    self.saved_flash = true;
                }
                self.rename_before = None;
            }
        }
        if let Some(previous) = self.save_before {
            if !view.busy(save_command) {
                let ok = view.success(save_command) > previous;
                if ok {
                    self.saved_flash = true;
                    if native_suite {
                        self.saved_voice = self.suite_voice;
                        wipe(&mut self.suite_input);
                    } else if let Some(account) = self.in_flight_account.take() {
                        self.saved_values
                            .insert(account, std::mem::take(&mut self.in_flight_value));
                    }
                } else {
                    self.in_flight_account = None;
                    wipe(&mut self.in_flight_value);
                }
                self.save_before = None;
            }
        }
        if !native_suite {
            self.pump_saves(view);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
    ) {
        self.tick_async(view);
        if self.kind == "deepseek" {
            let enabled = self.save_before.is_none() && !view.busy("desktop_deepseek_save");
            ui.add_enabled_ui(enabled, |ui| self.suite_form(ui, view));
            return;
        }
        self.sync_loaded(view);
        self.show_connection_fields(ui, view, descriptor, true);
        self.show_model_fields(ui, view, descriptor);
    }

    /// Renders the `渠道名称（可选）` row and all `Connection` section fields inside the channel modal.
    pub(super) fn show_connection_fields(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
        include_section_heading: bool,
    ) {
        self.tick_async(view);
        self.sync_loaded(view);

        if include_section_heading && self.kind == "omni" {
            section_heading(ui, "cloud", view.t("settings.channels.connectionTitle"));
            ui.add_space(10.0);
        }

        if self.kind == "asr" || self.kind == "llm" {
            let rename_busy = self.rename_before.is_some() || view.busy("rename_channel");
            let mut commit_name = false;
            form_row(
                ui,
                view.t("settings.channels.nameLabel"),
                None,
                false,
                |ui| {
                    let response = styled_text_input(
                        ui,
                        ui.make_persistent_id(("channel-name", &self.provider)),
                        &mut self.name,
                        view.t("settings.channels.namePlaceholder"),
                        false,
                        !rename_busy,
                        ui.available_width(),
                    );
                    if response.changed() {
                        self.touched = true;
                        self.saved_flash = false;
                    }
                    if (response.lost_focus()
                        || (response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                        && self.name.trim() != self.original_name.trim()
                    {
                        commit_name = true;
                    }
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(view.t("settings.channels.nameHint"))
                            .size(11.5)
                            .weak(),
                    );
                },
            );
            if commit_name && !rename_busy {
                self.rename_before = Some(view.success("rename_channel"));
                self.submitted_name = self.name.trim().to_owned();
                view.run(
                    "rename_channel",
                    json!({"kind":self.kind,"id":self.provider,"name":self.submitted_name}),
                    &[ASR, LLM],
                );
            }
            ui.add_space(14.0);
        }

        if self.fields.is_empty() {
            ui.label(
                RichText::new(view.t(match string(descriptor, "authRequirement") {
                    "o_auth" => "settings.providers.codexOAuthNotice",
                    "siwc" => "siwc.description",
                    _ => "settings.providers.localEngineNoCredentials",
                }))
                .size(12.5)
                .weak(),
            );
            if string(descriptor, "authRequirement") == "none" {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(view.t("settings.channels.localEngineModelHint"))
                        .size(12.0)
                        .weak(),
                );
            }
            return;
        }

        let volcengine_service = self
            .values
            .get("volcengine.service")
            .cloned()
            .unwrap_or_else(|| "standard".into());
        let volcengine_auth = self
            .values
            .get("volcengine.auth_mode")
            .cloned()
            .unwrap_or_else(|| "app_id_token".into());

        let connection_fields: Vec<Field> = self
            .fields
            .iter()
            .filter(|f| f.section == FieldSection::Connection)
            .cloned()
            .collect();
        for field in &connection_fields {
            if !volcengine_field_visible(field.account, &volcengine_service, &volcengine_auth) {
                continue;
            }
            self.render_field(ui, view, descriptor, field);
            ui.add_space(14.0);
        }
    }

    /// Renders the `⚙ 模型设置` section fields inside the channel modal.
    pub(super) fn show_model_fields(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
    ) {
        let model_fields: Vec<Field> = self
            .fields
            .iter()
            .filter(|f| f.section == FieldSection::Model)
            .cloned()
            .collect();
        if model_fields.is_empty() {
            return;
        }
        ui.add_space(4.0);
        hairline(ui);
        ui.add_space(16.0);
        section_heading(ui, "settings", view.t("settings.channels.modelTitle"));
        if let Some(hint) = view.localized("settings.channels.modelHint") {
            ui.add_space(4.0);
            ui.label(RichText::new(hint).size(12.0).weak());
        }
        ui.add_space(12.0);
        for field in &model_fields {
            self.render_field(ui, view, descriptor, field);
            ui.add_space(14.0);
        }
        if self.kind == "llm" {
            let mut thinking = view.prefs()["llmThinkingEnabled"] == true;
            let hint = view.localized("settings.providers.thinkingModeHint");
            let label = view.t("settings.providers.thinkingModeLabel");
            form_row(ui, label, hint, hint.is_some(), |ui| {
                ui.horizontal(|ui| {
                    if design::inline_switch(ui, label, &mut thinking, false) {
                        self.touched = true;
                        view.edit("/llmThinkingEnabled", json!(thinking));
                    }
                    ui.add_space(4.0);
                    let state_text = view.t(if thinking {
                        "settings.providers.thinkingModeOn"
                    } else {
                        "settings.providers.thinkingModeOff"
                    });
                    let color = if thinking {
                        ui.visuals().hyperlink_color
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    ui.label(RichText::new(state_text).size(12.0).color(color));
                });
            });
            ui.add_space(12.0);
        }
    }

    fn render_field(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
        field: &Field,
    ) {
        let account = field.account;
        let label = view.t(field.label);
        let value_now = self
            .values
            .get(account)
            .cloned()
            .unwrap_or_else(|| field.default_value.clone());

        // Endpoint preset selector ("服务" row right above "接口地址", matching Image #1).
        if !field.endpoint_presets.is_empty() {
            let default_ep = string(descriptor, "defaultEndpoint");
            let default_name = provider_label(descriptor, &self.provider_type, view);
            let mut options: Vec<(String, String)> = Vec::new();
            if !default_ep.is_empty() {
                options.push((default_name, default_ep.to_owned()));
            }
            for preset in &field.endpoint_presets {
                if !options.iter().any(|(_, ep)| ep == &preset.endpoint) {
                    options.push((preset.label.clone(), preset.endpoint.clone()));
                }
            }
            if !options.is_empty() {
                let current_label = options
                    .iter()
                    .find(|(_, ep)| ep.trim_end_matches('/') == value_now.trim_end_matches('/'))
                    .map(|(name, _)| name.as_str())
                    .unwrap_or(view.t("settings.providers.presetListLabel"));
                let mut picked_endpoint: Option<String> = None;
                form_row(
                    ui,
                    view.t("settings.providers.volcengineServiceLabel"),
                    None,
                    false,
                    |ui| {
                        styled_combo(
                            ui,
                            ("channel-endpoint-preset", &self.provider, account),
                            current_label,
                            ui.available_width(),
                            |ui| {
                                for (opt_label, opt_ep) in &options {
                                    let selected =
                                        opt_ep.trim_end_matches('/') == value_now.trim_end_matches('/');
                                    if ui.selectable_label(selected, opt_label).clicked()
                                        && !selected
                                    {
                                        picked_endpoint = Some(opt_ep.clone());
                                    }
                                }
                            },
                        );
                    },
                );
                if let Some(ep) = picked_endpoint {
                    self.values.insert(account.to_owned(), ep.clone());
                    self.queue_save(account, ep);
                    self.pump_saves(view);
                }
                ui.add_space(14.0);
            }
        }

        match field.control {
            FieldControl::Toggle => {
                let mut enabled = value_now.trim() == "fast";
                let tooltip = view.localized("settings.providers.serviceTierHint");
                form_row(ui, label, tooltip, tooltip.is_some(), |ui| {
                    if design::inline_switch(ui, label, &mut enabled, false) {
                        let next = if enabled { "fast".to_owned() } else { String::new() };
                        self.values.insert(account.to_owned(), next.clone());
                        self.queue_save(account, next);
                        self.pump_saves(view);
                    }
                });
            }
            FieldControl::Select => {
                let display = format_choice(account, &value_now, view);
                let mut picked: Option<String> = None;
                form_row(ui, label, None, false, |ui| {
                    let combo_w = if account == "ark.request_format" {
                        ui.available_width().min(220.0)
                    } else {
                        ui.available_width()
                    };
                    styled_combo(
                        ui,
                        ("channel-select", &self.provider, account),
                        &display,
                        combo_w,
                        |ui| {
                            for choice in &field.choices {
                                let text = format_choice(account, choice, view);
                                let selected = choice == &value_now;
                                if ui.selectable_label(selected, &text).clicked() && !selected {
                                    picked = Some(choice.clone());
                                }
                            }
                        },
                    );
                });
                if let Some(next) = picked {
                    self.values.insert(account.to_owned(), next.clone());
                    self.queue_save(account, next);
                    self.pump_saves(view);
                }
            }
            FieldControl::Secret => {
                let revealed = self.revealed.contains(account);
                let now = ui.input(|i| i.time);
                let copied = self
                    .copied_until
                    .get(account)
                    .is_some_and(|until| *until > now);
                let mut buf = self.values.get(account).cloned().unwrap_or_default();
                let mut toggle_reveal = false;
                let mut do_copy = false;
                let mut commit = false;
                let mut changed = false;
                form_row(ui, label, None, false, |ui| {
                    let total_w = ui.available_width();
                    let input_w = (total_w - 38.0).max(120.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (input_resp, eye_clicked) = secret_text_input(
                            ui,
                            ui.make_persistent_id(("channel-secret", &self.provider, account)),
                            &mut buf,
                            &field.hint,
                            revealed,
                            input_w,
                        );
                        if eye_clicked {
                            toggle_reveal = true;
                        }
                        if input_resp.changed() {
                            changed = true;
                        }
                        if input_resp.lost_focus()
                            || (input_resp.has_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            commit = true;
                        }
                        let copy_icon = if copied { "check" } else { "line-copy" };
                        let copy_resp = design::icon_button(
                            ui,
                            copy_icon,
                            view.t("common.copy"),
                            30.0,
                            !buf.is_empty(),
                        );
                        if copy_resp.clicked() && !buf.is_empty() {
                            do_copy = true;
                        }
                    });
                });
                if changed {
                    self.touched = true;
                    self.saved_flash = false;
                    self.values.insert(account.to_owned(), buf.clone());
                }
                if toggle_reveal {
                    if revealed {
                        self.revealed.remove(account);
                    } else {
                        self.revealed.insert(account.to_owned());
                    }
                }
                if do_copy {
                    ui.ctx().copy_text(buf.clone());
                    self.copied_until.insert(account.to_owned(), now + 1.5);
                    crate::motion::push_toast(
                        ui.ctx(),
                        view.t("common.copied"),
                        crate::motion::ToastTone::Success,
                    );
                }
                if commit && self.is_dirty(field) {
                    let trimmed = buf.trim().to_owned();
                    self.values.insert(account.to_owned(), trimmed.clone());
                    self.queue_save(account, trimmed);
                    self.pump_saves(view);
                }
            }
            FieldControl::Text => {
                let mut buf = value_now;
                let mut changed = false;
                let mut commit = false;
                let mut picked_choice: Option<String> = None;
                // Reserve consistent trailing slot (`28px`) so dirty/saved toggling never shifts input width (`vibedesign.tips` No. 028).
                let has_saved_check = !self.is_dirty(field) && !buf.trim().is_empty();
                let validation_err = validate_field(account, &buf, &field.choices);

                form_row(ui, label, None, false, |ui| {
                    let total_w = ui.available_width();
                    let input_w = (total_w - 28.0).max(120.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let resp = styled_text_input(
                            ui,
                            ui.make_persistent_id(("channel-text", &self.provider, account)),
                            &mut buf,
                            &field.hint,
                            false,
                            true,
                            input_w,
                        );
                        if resp.changed() {
                            changed = true;
                        }
                        if resp.lost_focus()
                            || (resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            commit = true;
                        }
                        let (check_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        let check_scale = crate::motion::spring_bool(
                            ui,
                            ui.scope_id().with(("saved-check", &self.provider, account)),
                            has_saved_check,
                            crate::motion::DURATION_SM,
                            crate::motion::ease_overshoot,
                        );
                        if check_scale > 0.02 {
                            icons::paint(
                                ui,
                                "check",
                                check_rect.center(),
                                (14.0 * check_scale).clamp(2.0, 16.0),
                                ui.visuals()
                                    .weak_text_color()
                                    .gamma_multiply(check_scale.clamp(0.0, 1.0)),
                            );
                        }
                    });
                    if let Some(err_key) = validation_err {
                        ui.add_space(4.0);
                        ui.colored_label(ui.visuals().error_fg_color, view.t(err_key));
                    }
                    // Static model preset chips (when descriptor provides staticModels)
                    if !field.choices.is_empty() && field.endpoint_presets.is_empty() {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for choice in field.choices.iter().take(8) {
                                let selected = buf.trim() == choice;
                                let pill = egui::Button::selectable(
                                    selected,
                                    RichText::new(choice).size(11.5),
                                )
                                .corner_radius(10);
                                if ui.add(pill).clicked() && !selected {
                                    picked_choice = Some(choice.clone());
                                }
                            }
                        });
                    }
                });
                if changed {
                    self.touched = true;
                    self.saved_flash = false;
                    self.values.insert(account.to_owned(), buf.clone());
                }
                if let Some(choice) = picked_choice {
                    self.values.insert(account.to_owned(), choice.clone());
                    self.queue_save(account, choice);
                    self.pump_saves(view);
                } else if commit
                    && self.is_dirty(field)
                    && validate_field(account, &buf, &field.choices).is_none()
                {
                    let trimmed = buf.trim().to_owned();
                    self.values.insert(account.to_owned(), trimmed.clone());
                    self.queue_save(account, trimmed);
                    self.pump_saves(view);
                }
            }
        }
    }

    fn suite_form(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        const SAVE: &str = "desktop_deepseek_save";
        const REFRESH: &[&str] = &["desktop_deepseek_status", STATUS, "get_settings_snapshot"];
        let configured = view.data("desktop_deepseek_status")["configured"] == true;
        ui.add_space(18.0);
        panel(ui, |ui| {
            ui.strong("DeepSeek API Key");
            let mut output = egui::TextEdit::singleline(&mut self.suite_input)
                .password(true)
                .hint_text(if configured {
                    "••••••••"
                } else {
                    "sk-…"
                })
                .desired_width(ui.available_width().min(400.0))
                .char_limit(16384)
                .show(ui);
            output.state.clear_undoer();
            output.state.store(ui.ctx(), output.response.id);
            let chinese = view.locale.starts_with("zh");
            let previous = self.suite_voice;
            ui.horizontal_wrapped(|ui| {
                ui.label(if chinese { "朗读音色" } else { "Voice" });
                ui.selectable_value(
                    &mut self.suite_voice,
                    false,
                    if chinese {
                        "海星 · 女声"
                    } else {
                        "Stella"
                    },
                );
                ui.selectable_value(
                    &mut self.suite_voice,
                    true,
                    if chinese { "暗潮 · 男声" } else { "Tide" },
                );
            });
            if output.response.changed() || previous != self.suite_voice {
                self.saved_flash = false;
            }
            ui.horizontal_wrapped(|ui| {
                let key = self.suite_input.trim();
                let valid = !key.is_empty()
                    || (configured
                        && self.suite_input.is_empty()
                        && self.suite_voice != self.saved_voice);
                if button(ui, view, SAVE, "style.pack.save", valid) {
                    self.save_before = Some(view.success(SAVE));
                    let mut args = json!({"voice":if self.suite_voice {"tide"} else {"stella"}});
                    if !key.is_empty() {
                        args["apiKey"] = json!(key);
                    }
                    view.run(SAVE, args, REFRESH);
                }
                if configured && button(ui, view, SAVE, "common.clear", !self.pending()) {
                    self.saved_flash = false;
                    view.confirm(
                        format!("{} · DeepSeek API Key", view.t("common.clear")),
                        SAVE,
                        json!({"clear":true}),
                        REFRESH,
                    );
                }
                if self.saved_flash {
                    ui.weak(view.t("common.saved"));
                }
            });
        });
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.clear_sensitive();
    }
}

pub(super) fn section_heading(ui: &mut egui::Ui, icon_name: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        icons::icon(ui, icon_name, 15.0, design::secondary(ui));
        ui.label(RichText::new(title).font(design::semibold(13.5)));
    });
}

pub(super) fn hairline(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(0.6, ui.visuals().window_stroke.color),
    );
}

pub(super) fn form_row(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: Option<&str>,
    dotted: bool,
    content: impl FnOnce(&mut egui::Ui),
) {
    let width = ui.available_width();
    if width < 400.0 {
        render_form_label(ui, label, tooltip, dotted);
        ui.add_space(6.0);
        content(ui);
        return;
    }
    let label_w = 148.0;
    let control_w = (width - label_w - 14.0).max(120.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.allocate_ui_with_layout(
            vec2(label_w, 38.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(label_w);
                ui.set_max_width(label_w);
                render_form_label(ui, label, tooltip, dotted);
            },
        );
        ui.vertical(|ui| {
            ui.set_min_width(control_w);
            ui.set_width(control_w);
            content(ui);
        });
    });
}

fn render_form_label(ui: &mut egui::Ui, label: &str, tooltip: Option<&str>, dotted: bool) {
    let color = design::secondary(ui);
    let resp = ui.add(
        egui::Label::new(RichText::new(label).font(design::medium(13.0)).color(color)).wrap(),
    );
    if dotted {
        let y = resp.rect.bottom() + 1.0;
        let dot_color = ui.visuals().weak_text_color().gamma_multiply(0.55);
        let mut x = resp.rect.left();
        while x < resp.rect.right() {
            ui.painter()
                .hline(x..=(x + 2.0).min(resp.rect.right()), y, Stroke::new(1.0, dot_color));
            x += 4.5;
        }
    }
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip);
    }
}

pub(super) fn styled_combo(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    selected_text: &str,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.scope(|ui| {
        let bg = ui.visuals().extreme_bg_color;
        let stroke = ui.visuals().window_stroke;
        ui.spacing_mut().interact_size.y = 38.0;
        ui.spacing_mut().button_padding = vec2(12.0, 8.0);
        let widgets = &mut ui.visuals_mut().widgets;
        for widget in [&mut widgets.inactive, &mut widgets.open] {
            widget.weak_bg_fill = bg;
            widget.bg_fill = bg;
            widget.bg_stroke = stroke;
            widget.corner_radius = egui::CornerRadius::same(10);
        }
        ui.visuals_mut().widgets.hovered.bg_stroke =
            Stroke::new(0.8, ui.visuals().hyperlink_color.gamma_multiply(0.5));
        ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(10);
        egui::ComboBox::from_id_salt(salt)
            .selected_text(RichText::new(selected_text).size(13.0))
            .width(width)
            .show_ui(ui, content);
    });
}

fn styled_text_input(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    placeholder: &str,
    password: bool,
    enabled: bool,
    width: f32,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(vec2(width, 38.0));
    let bg_slot = ui.painter().add(egui::Shape::Noop);
    let inner = rect.shrink2(vec2(12.0, 4.0));
    let mut edit = egui::TextEdit::singleline(value)
        .id(id)
        .password(password)
        .frame(Frame::new())
        .align(egui::Align2::LEFT_CENTER)
        .min_size(inner.size())
        .hint_text(placeholder.to_owned())
        .font(egui::FontId::proportional(13.0))
        .char_limit(16384)
        .desired_width(inner.width());
    if !enabled {
        edit = edit.interactive(false);
    }
    let output = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| edit.show(ui)).inner;
    let stroke = if output.response.has_focus() {
        Stroke::new(1.0, ui.visuals().hyperlink_color)
    } else {
        ui.visuals().window_stroke
    };
    ui.painter().set(
        bg_slot,
        egui::Shape::rect_filled(rect, 10, ui.visuals().extreme_bg_color),
    );
    ui.painter()
        .rect_stroke(rect, 10, stroke, egui::StrokeKind::Inside);
    output.response.response
}

fn secret_text_input(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    placeholder: &str,
    revealed: bool,
    width: f32,
) -> (egui::Response, bool) {
    let (_, rect) = ui.allocate_space(vec2(width, 38.0));
    let bg_slot = ui.painter().add(egui::Shape::Noop);
    let mut inner = rect.shrink2(vec2(12.0, 4.0));
    inner.max.x -= 28.0;
    let mut output = ui
        .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::TextEdit::singleline(value)
                .id(id)
                .password(!revealed)
                .frame(Frame::new())
                .align(egui::Align2::LEFT_CENTER)
                .min_size(inner.size())
                .hint_text(placeholder.to_owned())
                .font(egui::FontId::proportional(13.0))
                .char_limit(16384)
                .desired_width(inner.width())
                .show(ui)
        })
        .inner;
    output.state.clear_undoer();
    output.state.store(ui.ctx(), output.response.id);
    let stroke = if output.response.has_focus() {
        Stroke::new(1.0, ui.visuals().hyperlink_color)
    } else {
        ui.visuals().window_stroke
    };
    ui.painter().set(
        bg_slot,
        egui::Shape::rect_filled(rect, 10, ui.visuals().extreme_bg_color),
    );
    ui.painter()
        .rect_stroke(rect, 10, stroke, egui::StrokeKind::Inside);
    let eye_center = rect.right_center() - vec2(18.0, 0.0);
    let eye_rect = Rect::from_center_size(eye_center, Vec2::splat(26.0));
    let eye_resp = ui.interact(eye_rect, id.with("eye"), Sense::click());
    if eye_resp.hovered() {
        ui.painter()
            .rect_filled(eye_rect, 7, ui.visuals().faint_bg_color);
    }
    icons::paint(
        ui,
        if revealed { "eye" } else { "eyeOff" },
        eye_center,
        15.0,
        ui.visuals().weak_text_color(),
    );
    (output.response.response, eye_resp.clicked())
}

fn format_choice(account: &str, value: &str, view: &crate::View<'_>) -> String {
    if let Some(pretty) = choice_label(account, value) {
        return pretty.to_owned();
    }
    match (account, value) {
        ("volcengine.service", "standard") => {
            view.t("settings.providers.volcengineServiceStandard").to_owned()
        }
        ("volcengine.auth_mode", "app_id_token") => {
            view.t("settings.providers.volcengineAuthModeAppIdToken").to_owned()
        }
        ("volcengine.auth_mode", "api_key") => {
            view.t("settings.providers.volcengineAuthModeApiKey").to_owned()
        }
        ("asr.protocol", "auto") => view.t("settings.providers.bailianProtocolOptions.auto").to_owned(),
        ("asr.protocol", "dashscope-realtime") => view
            .t("settings.providers.bailianProtocolOptions.dashscope-realtime")
            .to_owned(),
        ("asr.protocol", "qwen-realtime") => view
            .t("settings.providers.bailianProtocolOptions.qwen-realtime")
            .to_owned(),
        ("asr.protocol", "multimodal") => view
            .t("settings.providers.bailianProtocolOptions.multimodal")
            .to_owned(),
        ("asr.protocol", "qwen-multimodal") => view
            .t("settings.providers.bailianProtocolOptions.qwen-multimodal")
            .to_owned(),
        ("asr.protocol", "async-transcription") => view
            .t("settings.providers.bailianProtocolOptions.async-transcription")
            .to_owned(),
        _ => value.to_owned(),
    }
}

fn volcengine_field_visible(account: &str, service: &str, auth_mode: &str) -> bool {
    let agent_plan = service == "agent_plan";
    match account {
        "volcengine.auth_mode" => !agent_plan,
        "volcengine.app_key" | "volcengine.access_key" => !agent_plan && auth_mode == "app_id_token",
        "volcengine.api_key" => agent_plan || auth_mode == "api_key",
        _ => true,
    }
}

fn wipe(buffer: &mut String) {
    let mut bytes = std::mem::take(buffer).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&mut bytes);
}
