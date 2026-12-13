mod model;
use crate::{ui as design, View};
use egui::{vec2, RichText, Ui};
use model::{Dashboard, Reports, PURPOSES};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

const LEDGER: &str = "get_service_usage";
const HISTORY: &str = "usage_history";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum UsageTab {
    Overview,
    Purpose,
    Services,
}

pub(crate) struct Usage {
    tab: UsageTab,
    days: i32,
    cache: Option<(u64, u64, i32, i64, String)>,
    dashboard: Dashboard,
    cleared: u64,
    notice_until: f64,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            tab: UsageTab::Overview,
            days: 30,
            cache: None,
            dashboard: Dashboard::default(),
            cleared: 0,
            notice_until: 0.0,
        }
    }
}

impl Usage {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read(LEDGER);
        view.query(HISTORY, HISTORY, json!({}));
        let ledger = view.data(LEDGER);
        let history = view.data(HISTORY);
        let records = ledger["records"].as_array();
        ui.heading(view.t("shell.footer.usage"));
        ui.weak(view.t("desktopUsage.description"));
        ui.add_space(8.0);
        design::segments(ui, |ui| {
            ui.selectable_value(
                &mut self.tab,
                UsageTab::Overview,
                view.t("desktopUsage.tabs.overview"),
            );
            ui.selectable_value(
                &mut self.tab,
                UsageTab::Purpose,
                view.t("desktopUsage.tabs.purpose"),
            );
            ui.selectable_value(
                &mut self.tab,
                UsageTab::Services,
                view.t("desktopUsage.tabs.services"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            design::segments(ui, |ui| {
                ui.selectable_value(&mut self.days, 7, view.t("desktopUsage.periods.last7Days"));
                ui.selectable_value(
                    &mut self.days,
                    30,
                    view.t("desktopUsage.periods.last30Days"),
                );
            });
            if self.tab == UsageTab::Purpose && records.is_some() {
                let enabled = records.is_some_and(|rows| !rows.is_empty())
                    && !view.busy("clear_service_usage");
                if ui
                    .add_enabled(enabled, egui::Button::new(view.t("usage.clear")))
                    .clicked()
                {
                    view.confirm(
                        view.t("usage.clearScope").to_owned(),
                        "clear_service_usage",
                        json!({}),
                        &[LEDGER],
                    );
                }
            }
            if self.cleared != view.success("clear_service_usage") {
                self.cleared = view.success("clear_service_usage");
                self.notice_until = ui.ctx().time() + 2.0;
                ui.ctx().request_repaint_after_secs(2.0);
            }
            if ui.ctx().time() < self.notice_until {
                ui.weak(view.t("usage.cleared"));
            }
        });
        let now = now_ms();
        let today = view.data("today").as_str().unwrap_or_default();
        let key = (
            view.revision(LEDGER),
            view.revision(HISTORY),
            self.days,
            now / 60_000,
            today.to_owned(),
        );
        if self.cache.as_ref() != Some(&key) {
            self.dashboard = Dashboard::build(history, ledger, self.days, today, now);
            self.cache = Some(key);
        }
        ui.ctx().request_repaint_after_secs(60.0);
        egui::ScrollArea::vertical()
            .id_salt(self.tab)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.add_space(6.0);
                for (key, missing, label) in [
                    (
                        HISTORY,
                        !history.is_array() && self.tab != UsageTab::Purpose,
                        "emptyStates.failed.usageHistoryTitle",
                    ),
                    (LEDGER, records.is_none(), "emptyStates.failed.usageTitle"),
                ] {
                    if missing {
                        if view.loading(key) {
                            ui.spinner();
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(view.t(label));
                                if ui.button(view.t("emptyStates.tryAgain")).clicked() {
                                    view.actions.invalidate.push(key);
                                    ui.ctx().request_repaint();
                                }
                            });
                        }
                    }
                }
                if let Some(count) = ledger["droppedOrFailed"].as_u64().filter(|n| *n > 0) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{} · {count}", view.t("desktopUsage.droppedOrFailed")),
                    );
                }
                let data = &self.dashboard;
                match self.tab {
                    UsageTab::Overview => overview(ui, view, data, history.is_array()),
                    UsageTab::Purpose if records.is_some() => purposes(ui, view, data),
                    UsageTab::Purpose => (),
                    UsageTab::Services => services(ui, view, data),
                }
            });
    }
}

fn compact(value: Option<u64>) -> String {
    let Some(n) = value else {
        return "—".into();
    };
    for (threshold, divisor, suffix) in [
        (999_950_000, 1e9, "B"),
        (999_950, 1e6, "M"),
        (1000, 1e3, "K"),
    ] {
        if n >= threshold {
            let number = format!("{:.1}", n as f64 / divisor);
            return format!("{}{suffix}", number.trim_end_matches(".0"));
        }
    }
    n.to_string()
}

fn percent(rate: Option<f64>, view: &View<'_>) -> String {
    rate.map(|value| crate::overview::decimal(value * 100.0, view.locale) + "%")
        .unwrap_or_else(|| "—".into())
}

fn overview(ui: &mut Ui, view: &View<'_>, data: &Dashboard, ready: bool) {
    let reports = &data.overall;
    let duration = match data.duration {
        Some(ms) if ms > 0 && ms < 60000 => view
            .t("common.durationSeconds")
            .replace("{{value}}", &((ms + 500) / 1000).to_string()),
        Some(ms) => view.t("common.durationMinutes").replace(
            "{{value}}",
            &((ms.saturating_add(30000)) / 60000).to_string(),
        ),
        None => "—".into(),
    };
    let metrics = [
        ("desktopUsage.kinds.asr", ready.then_some(data.counts[0])),
        ("desktopUsage.processing", ready.then_some(data.counts[1])),
        (
            "desktopUsage.kinds.multimodal",
            ready.then_some(data.counts[2]),
        ),
        // React reserves the TTS card until there is a comparable usage unit.
        ("desktopUsage.kinds.tts", None),
        ("desktopUsage.input", reports.metrics[0].value()),
        ("desktopUsage.output", reports.metrics[1].value()),
        ("desktopUsage.rate", None),
        ("desktopUsage.duration", None),
    ];
    let columns = if ui.available_width() >= 740.0 {
        4
    } else if ui.available_width() >= 350.0 {
        2
    } else {
        1
    };
    for row in metrics.chunks(columns) {
        ui.columns(columns, |panels| {
            for (panel, &(key, number)) in panels.iter_mut().zip(row) {
                design::panel(panel).inner_margin(14).show(panel, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(82.0);
                    ui.weak(view.t(key));
                    let value = match key {
                        "desktopUsage.rate" => percent(reports.rate(), view),
                        "desktopUsage.duration" => duration.clone(),
                        _ => compact(number),
                    };
                    let label = ui.label(RichText::new(value).font(design::semibold(22.0)));
                    if let Some(n) = number {
                        label.on_hover_text(n.to_string());
                    }
                    if key == "desktopUsage.rate" && view.data(LEDGER)["records"].is_array() {
                        coverage(ui, view, reports);
                    }
                });
            }
        });
    }
    if !ready {
        return;
    }
    design::panel(ui).inner_margin(16).show(ui, |ui| {
        let peak = data.daily.values().copied().max().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.strong(view.t("desktopUsage.daily"));
            ui.weak(format!(
                "{} {} · {} {}",
                data.daily.values().sum::<u64>(),
                view.t("desktopUsage.records"),
                view.t("desktopUsage.peak"),
                peak
            ));
        });
        let (area, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 160.0), egui::Sense::hover());
        let step = area.width() / data.daily.len().max(1) as f32;
        let dense = data.daily.len() > 7 || step < 46.0;
        for (index, (date, &count)) in data.daily.iter().enumerate() {
            let x = area.left() + (index as f32 + 0.5) * step;
            let base = area.bottom() - 24.0;
            let height =
                (count as f32 / peak.max(1) as f32 * 110.0).max(if count == 0 { 3.0 } else { 6.0 });
            let bar = egui::Rect::from_center_size(
                egui::pos2(x, base - height / 2.0),
                vec2((step * 0.68).min(42.0), height),
            );
            let response = ui.interact(
                egui::Rect::from_center_size(
                    egui::pos2(x, area.center().y),
                    vec2(step, area.height()),
                ),
                ui.scope_id().with(date),
                egui::Sense::hover(),
            );
            let color = if count == 0 {
                design::dim(ui)
            } else if response.hovered() || index + 1 == data.daily.len() {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().selection.bg_fill
            };
            ui.painter().rect_filled(bar, 4, color);
            response.on_hover_text(format!(
                "{} · {count}",
                crate::overview::local_date(date, view.locale, true)
            ));
            if !dense {
                ui.painter().text(
                    egui::pos2(x, bar.top() - 9.0),
                    egui::Align2::CENTER_CENTER,
                    count,
                    design::medium(11.0),
                    design::secondary(ui),
                );
            }
            if !dense
                || index == 0
                || index == data.daily.len() / 2
                || index + 1 == data.daily.len()
            {
                ui.painter().text(
                    egui::pos2(
                        x.clamp(
                            area.left() + 20.0,
                            (area.right() - 20.0).max(area.left() + 20.0),
                        ),
                        base + 12.0,
                    ),
                    egui::Align2::CENTER_CENTER,
                    crate::overview::local_date(date, view.locale, false),
                    egui::FontId::proportional(11.0),
                    design::secondary(ui),
                );
            }
        }
    });
}

fn coverage(ui: &mut Ui, view: &View<'_>, reports: &Reports) {
    ui.weak(format!("{}/{}", reports.comparable.count, reports.records))
        .on_hover_text(view.t("desktopUsage.coverage"));
}

fn purposes(ui: &mut Ui, view: &View<'_>, data: &Dashboard) {
    for (purpose, group) in PURPOSES.iter().zip(&data.purposes) {
        design::panel(ui).inner_margin(14).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong(format!(
                "{} · {} {}",
                purpose_name(purpose, view),
                group.records,
                view.t("desktopUsage.records")
            ));
            ui.horizontal_wrapped(|ui| {
                for (key, metric) in [
                    "desktopUsage.input",
                    "desktopUsage.output",
                    "desktopUsage.cachedInput",
                    "desktopUsage.cacheWrite",
                ]
                .iter()
                .zip(&group.metrics)
                {
                    ui.vertical(|ui| {
                        ui.weak(view.t(key));
                        ui.strong(compact(metric.value())).on_hover_text(
                            metric
                                .value()
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "—".into()),
                        );
                        ui.weak(format!("{}/{}", metric.count, group.records))
                            .on_hover_text(view.t("desktopUsage.coverage"));
                    });
                }
                ui.vertical(|ui| {
                    ui.weak(view.t("desktopUsage.rate"));
                    ui.strong(percent(group.rate(), view));
                    coverage(ui, view, group);
                });
            });
        });
    }
}

fn services(ui: &mut Ui, view: &View<'_>, data: &Dashboard) {
    let total = data.calls.iter().map(|(_, n)| n).sum::<u64>();
    let models = |ui: &mut Ui| {
        ui.strong(format!(
            "{} · {}",
            view.t("desktopUsage.models"),
            data.models.len()
        ));
        if data.models.is_empty() && view.data(LEDGER)["records"].is_array() {
            ui.weak(view.t("emptyStates.firstUse.usageCacheTitle"));
        }
        for ([service, channel, model, protocol], group) in &data.models {
            design::panel(ui).inner_margin(12).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.strong(if model.is_empty() {
                    view.t("desktopUsage.service.unknown")
                } else {
                    model.as_str()
                });
                let labels = [
                    service_label(service, view),
                    channel.clone(),
                    protocol_label(protocol, view),
                ];
                let details = labels
                    .into_iter()
                    .filter(|label| !label.is_empty() && !label.eq_ignore_ascii_case(model))
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !details.is_empty() {
                    ui.weak(details);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.strong(percent(group.rate(), view));
                    coverage(ui, view, group);
                });
                if let Some(rate) = group.rate() {
                    ui.add_sized(
                        [ui.available_width(), 5.0],
                        egui::ProgressBar::new(rate as f32),
                    );
                }
            });
        }
    };
    let calls = |ui: &mut Ui| {
        ui.strong(format!("{} · {total}", view.t("desktopUsage.calls")));
        if total == 0 && view.data(HISTORY).is_array() {
            ui.weak(view.t("emptyStates.firstUse.usageServicesTitle"));
        }
        for ((stage, provider, model), count) in &data.calls {
            design::panel(ui).inner_margin(12).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let kind = [
                    "desktopUsage.kinds.asr",
                    "desktopUsage.purposes.dictationPostprocess",
                    "desktopUsage.kinds.multimodal",
                    "desktopUsage.purposes.translation",
                ][*stage];
                let share = *count as f64 / total as f64;
                ui.strong(format!(
                    "{} · {count} · {}",
                    view.t(kind),
                    percent(Some(share), view)
                ));
                ui.weak(
                    [provider.as_str(), model.as_str()]
                        .into_iter()
                        .filter(|label| !label.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                );
                ui.add_sized(
                    [ui.available_width(), 5.0],
                    egui::ProgressBar::new(share as f32),
                );
            });
        }
    };
    if ui.available_width() >= 700.0 {
        ui.columns(2, |panels| {
            models(&mut panels[0]);
            calls(&mut panels[1]);
        });
    } else {
        models(ui);
        calls(ui);
    }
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

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
