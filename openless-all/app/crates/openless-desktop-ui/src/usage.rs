use crate::View;
use egui::{RichText, Stroke};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE_INVALIDATION: &[&str] = &["get_service_usage"];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum UsageTab {
    #[default]
    Purpose,
    Services,
}

#[derive(Clone, Default)]
struct Totals {
    records: u64,
    succeeded: u64,
    failed: u64,
    cancelled: u64,
    unknown: u64,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    cache_write_input_tokens: Option<u64>,
    reasoning_tokens: Option<u64>,
    audio_ms: Option<u64>,
    synthesized_characters: Option<u64>,
}

impl Totals {
    fn add(&mut self, record: &Value) {
        self.records += 1;
        match record["outcome"].as_str().unwrap_or_default() {
            "succeeded" => self.succeeded += 1,
            "failed" => self.failed += 1,
            "cancelled" => self.cancelled += 1,
            _ => self.unknown += 1,
        }
        add_metric(&mut self.input_tokens, record, "inputTokens");
        add_metric(&mut self.output_tokens, record, "outputTokens");
        add_metric(&mut self.cached_input_tokens, record, "cachedInputTokens");
        add_metric(
            &mut self.cache_write_input_tokens,
            record,
            "cacheWriteInputTokens",
        );
        add_metric(&mut self.reasoning_tokens, record, "reasoningTokens");
        add_metric(&mut self.audio_ms, record, "audioMs");
        add_metric(
            &mut self.synthesized_characters,
            record,
            "synthesizedCharacters",
        );
    }
}

#[derive(Default)]
struct Aggregates {
    services: Vec<(String, Totals)>,
    purposes: Vec<(String, Totals)>,
    overall: Totals,
    dropped_or_failed: u64,
}

pub(crate) struct Usage {
    tab: UsageTab,
    period_days: u32,
    cache_key: Option<(u64, u32, i64)>,
    aggregates: Aggregates,
    last_clear_success: u64,
    success_notice_until: f64,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            tab: UsageTab::Purpose,
            period_days: 30,
            cache_key: None,
            aggregates: Aggregates::default(),
            last_clear_success: 0,
            success_notice_until: 0.0,
        }
    }
}

impl Usage {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut View<'_>) {
        view.read("get_service_usage");
        let revision = view.revision("get_service_usage");
        let minute: i64 = now_ms() / 60_000;
        let key = (revision, self.period_days, minute);
        let has_records = view.data("get_service_usage")["records"]
            .as_array()
            .is_some_and(|records| !records.is_empty());
        if self.cache_key != Some(key) {
            self.aggregates = aggregate(
                view.data("get_service_usage"),
                self.period_days,
                now_ms(),
                view,
            );
            self.cache_key = Some(key);
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.heading(view.t("shell.footer.usage"));
                });
                ui.label(RichText::new(view.t("desktopUsage.description")).weak());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for (tab, label) in [
                        (UsageTab::Purpose, "desktopUsage.tabs.purpose"),
                        (UsageTab::Services, "desktopUsage.tabs.services"),
                    ] {
                        if ui
                            .selectable_label(self.tab == tab, view.t(label))
                            .clicked()
                        {
                            self.tab = tab;
                        }
                    }
                    if self.tab == UsageTab::Purpose {
                        let clear = ui.add_enabled(
                            !view.busy("clear_service_usage") && has_records,
                            egui::Button::new(view.t("usage.clear")),
                        );
                        if clear.clicked() {
                            view.confirm(
                                view.t("usage.clearScope").to_owned(),
                                "clear_service_usage",
                                json!({}),
                                USAGE_INVALIDATION,
                            );
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (days, label) in [
                        (7, "desktopUsage.periods.last7Days"),
                        (30, "desktopUsage.periods.last30Days"),
                    ] {
                        if ui
                            .selectable_label(self.period_days == days, view.t(label))
                            .clicked()
                        {
                            self.period_days = days;
                            self.cache_key = None;
                        }
                    }
                });
                ui.add_space(10.0);

                let data = view.data("get_service_usage");
                let records_ready = data["records"].is_array();
                if !records_ready {
                    let loading = view.loading("get_service_usage");
                    ui.label(if loading {
                        view.t("common.loading")
                    } else {
                        view.t("emptyStates.failed.usageTitle")
                    });
                    if !loading {
                        ui.label(RichText::new(view.t("emptyStates.failed.usageDesc")).weak());
                    }
                    return;
                }

                if self.aggregates.dropped_or_failed > 0 {
                    ui.label(format!(
                        "{} {}",
                        view.t("desktopUsage.droppedOrFailed"),
                        self.aggregates.dropped_or_failed
                    ));
                }
                if self.aggregates.overall.records == 0 {
                    ui.label(view.t("emptyStates.firstUse.usageServicesTitle"));
                } else {
                    Self::totals(ui, &self.aggregates.overall, view);
                    ui.add_space(10.0);
                    if self.tab == UsageTab::Services {
                        for (name, totals) in &self.aggregates.services {
                            Self::row(ui, name, totals, view);
                        }
                    } else {
                        for (name, totals) in &self.aggregates.purposes {
                            Self::row(ui, name, totals, view);
                        }
                    }
                }

                if ui.input(|input| input.time) < self.success_notice_until {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(view.t("usage.cleared"))
                            .color(ui.visuals().strong_text_color()),
                    );
                }
            });

        let clear_success = view.success("clear_service_usage");
        if clear_success > self.last_clear_success {
            self.last_clear_success = clear_success;
            self.cache_key = None;
            self.success_notice_until = ui.input(|input| input.time) + 2.0;
        }
    }

    fn row(ui: &mut egui::Ui, name: &str, totals: &Totals, view: &View<'_>) {
        egui::Frame::group(ui.style())
            .fill(ui.visuals().window_fill())
            .stroke(Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(RichText::new(name).strong());
                Self::totals(ui, totals, view);
            });
    }

    fn totals(ui: &mut egui::Ui, totals: &Totals, view: &View<'_>) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} {} · {} {}",
                number_text(totals.records),
                view.t("desktopUsage.records"),
                number_text(totals.succeeded),
                view.t("desktopUsage.succeeded")
            ));
            for (key, value) in [
                ("desktopUsage.input", totals.input_tokens),
                ("desktopUsage.output", totals.output_tokens),
                ("desktopUsage.cachedInput", totals.cached_input_tokens),
                ("desktopUsage.cacheWrite", totals.cache_write_input_tokens),
                ("desktopUsage.reasoning", totals.reasoning_tokens),
                ("desktopUsage.audio", totals.audio_ms),
                ("desktopUsage.characters", totals.synthesized_characters),
            ] {
                if let Some(value) = value {
                    ui.label(format!("{} {}", view.t(key), number_text(value)));
                }
            }
            if totals.failed > 0 {
                ui.label(format!(
                    "{} {}",
                    view.t("desktopUsage.failed"),
                    number_text(totals.failed)
                ));
            }
            if totals.cancelled > 0 {
                ui.label(format!(
                    "{} {}",
                    view.t("desktopUsage.cancelled"),
                    number_text(totals.cancelled)
                ));
            }
            if totals.unknown > 0 {
                ui.label(format!(
                    "{} {}",
                    view.t("desktopUsage.unknownOutcome"),
                    number_text(totals.unknown)
                ));
            }
        });
    }
}

fn aggregate(data: &Value, period_days: u32, now: i64, view: &View<'_>) -> Aggregates {
    let mut result = Aggregates {
        dropped_or_failed: number(data, "droppedOrFailed"),
        ..Aggregates::default()
    };
    let cutoff = now.saturating_sub(i64::from(period_days) * 86_400_000);
    let mut services = BTreeMap::<(String, String, String, String, String, String), Totals>::new();
    let mut purposes = BTreeMap::<String, Totals>::new();
    if let Some(records) = data["records"].as_array() {
        for record in records {
            let occurred_at = record["occurredAtMs"].as_i64().unwrap_or(0);
            if occurred_at < cutoff || occurred_at > now {
                continue;
            }
            result.overall.add(record);
            let kind = string(record, "kind");
            let service_key = (
                kind.clone(),
                string(record, "provider"),
                string(record, "service"),
                string(record, "protocol"),
                string(record, "channel"),
                string(record, "model"),
            );
            services.entry(service_key).or_default().add(record);
            purposes
                .entry(string(record, "purpose"))
                .or_default()
                .add(record);
        }
    }
    result.services = services
        .into_iter()
        .map(|(key, totals)| (service_name(&key, view), totals))
        .collect();
    result
        .services
        .sort_by(|(left_name, left), (right_name, right)| {
            right
                .records
                .cmp(&left.records)
                .then_with(|| left_name.cmp(right_name))
        });
    result.purposes = purposes
        .into_iter()
        .map(|(purpose, totals)| (purpose_name(&purpose, view), totals))
        .collect();
    result
        .purposes
        .sort_by(|(left_name, left), (right_name, right)| {
            right
                .records
                .cmp(&left.records)
                .then_with(|| left_name.cmp(right_name))
        });
    result
}

fn service_name(key: &(String, String, String, String, String, String), view: &View<'_>) -> String {
    let kind_key = match key.0.as_str() {
        "asr" => "desktopUsage.kinds.asr",
        "llm" => "desktopUsage.kinds.llm",
        "multimodal" => "desktopUsage.kinds.multimodal",
        "tts" => "desktopUsage.kinds.tts",
        _ => "desktopUsage.service.unknown",
    };
    let service = if key.2.is_empty() {
        view.t("desktopUsage.service.unknown").to_owned()
    } else {
        service_label(&key.2, view)
    };
    let protocol = if key.3.is_empty() {
        String::new()
    } else {
        protocol_label(&key.3, view)
    };
    let mut parts = vec![view.t(kind_key).to_owned(), service];
    parts.extend([
        service_label(&key.1, view),
        protocol,
        key.4.clone(),
        key.5.clone(),
    ]);
    let mut unique_parts = Vec::new();
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        if !unique_parts.contains(&part) {
            unique_parts.push(part);
        }
    }
    unique_parts.join(" · ")
}

fn purpose_name(purpose: &str, view: &View<'_>) -> String {
    let key = match purpose {
        "dictation" => "desktopUsage.purposes.dictation",
        "dictationPostprocess" => "desktopUsage.purposes.dictationPostprocess",
        "translation" => "desktopUsage.purposes.translation",
        "selection" => "desktopUsage.purposes.selection",
        "question" => "desktopUsage.purposes.question",
        "quickNote" => "desktopUsage.purposes.quickNote",
        "voiceEdit" => "desktopUsage.purposes.voiceEdit",
        "cloudNote" => "desktopUsage.purposes.cloudNote",
        _ => "desktopUsage.purposes.other",
    };
    view.t(key).to_owned()
}

fn service_label(service: &str, view: &View<'_>) -> String {
    let key = match service {
        "anthropic" => "desktopUsage.services.anthropic",
        "dashscope" => "desktopUsage.services.dashscope",
        "openrouter" => "desktopUsage.services.openrouter",
        "zhipu" => "desktopUsage.services.zhipu",
        "groq" => "desktopUsage.services.groq",
        "zenmux" => "desktopUsage.services.zenmux",
        "minimax" => "desktopUsage.services.minimax",
        "api-route" => "desktopUsage.services.apiRoute",
        _ => {
            return if service.is_empty() {
                String::new()
            } else {
                service.to_owned()
            }
        }
    };
    view.t(key).to_owned()
}

fn protocol_label(protocol: &str, view: &View<'_>) -> String {
    let key = match protocol {
        "chat_completions" => "desktopUsage.protocols.chatCompletions",
        "responses" => "desktopUsage.protocols.responses",
        "messages" => "desktopUsage.protocols.messages",
        _ => return protocol.to_owned(),
    };
    view.t(key).to_owned()
}

fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn add_metric(total: &mut Option<u64>, record: &Value, key: &str) {
    if let Some(value) = record.get(key).and_then(Value::as_u64) {
        *total = Some((*total).unwrap_or(0).saturating_add(value));
    }
}

fn number_text(value: u64) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            output.push(',');
        }
        output.push(character);
    }
    output
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
