use crate::{ui as design, View};
use egui::{vec2, RichText, Ui};
use openless_desktop_bridge::usage::{Dashboard, Reports, PURPOSES};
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
        let compact_height = ui.available_height() < 520.0;
        ui.add_space(if compact_height { 8.0 } else { 16.0 });
        let periods = [
            (7, "desktopUsage.periods.last7Days"),
            (30, "desktopUsage.periods.last30Days"),
        ];
        let tabs = [
            (UsageTab::Overview, "desktopUsage.tabs.overview"),
            (UsageTab::Purpose, "desktopUsage.tabs.purpose"),
            (UsageTab::Services, "desktopUsage.tabs.services"),
        ];
        ui.horizontal_wrapped(|ui| {
            design::segments(ui, |ui| {
                for (tab, key) in tabs {
                    design::segment_value(ui, &mut self.tab, tab, view.t(key));
                }
            });
            let show_clear = self.tab == UsageTab::Purpose && records.is_some();
            let label_width = |key| {
                ui.painter()
                    .layout_no_wrap(
                        view.t(key).to_owned(),
                        egui::FontId::proportional(12.0),
                        ui.visuals().text_color(),
                    )
                    .size()
                    .x
            };
            let right_width = periods
                .iter()
                .map(|(_, key)| label_width(*key))
                .sum::<f32>()
                + 48.0
                + if show_clear {
                    label_width("usage.clear") + 32.0
                } else {
                    0.0
                };
            ui.add_space((ui.available_rect_before_wrap().width() - right_width).max(0.0));
            design::segments(ui, |ui| {
                for (days, key) in periods {
                    design::segment_value(ui, &mut self.days, days, view.t(key));
                }
            });
            if show_clear {
                let enabled = records.is_some_and(|rows| !rows.is_empty())
                    && !view.busy("clear_service_usage");
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(RichText::new(view.t("usage.clear")).size(12.0)),
                    )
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
        });
        if self.cleared != view.success("clear_service_usage") {
            self.cleared = view.success("clear_service_usage");
            self.notice_until = ui.ctx().time() + 2.0;
            ui.ctx().request_repaint_after_secs(2.0);
        }
        if ui.ctx().time() < self.notice_until {
            ui.weak(view.t("usage.cleared"));
        }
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
        let panel_bg = ui.visuals().panel_fill;
        let usage_scroll = egui::ScrollArea::vertical()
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
                    UsageTab::Overview => {
                        overview(ui, view, data, history.is_array(), compact_height)
                    }
                    UsageTab::Purpose if records.is_some() => purposes(ui, view, data),
                    UsageTab::Purpose => (),
                    UsageTab::Services => services(ui, view, data),
                }
            });
        design::scroll_fade_masks(ui, &usage_scroll, panel_bg, 22.0);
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

fn overview(ui: &mut Ui, view: &View<'_>, data: &Dashboard, ready: bool, compact_height: bool) {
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
        (
            "mic",
            "desktopUsage.asrRecords",
            ready.then_some(data.counts[0]),
        ),
        (
            "sparkle",
            "desktopUsage.processing",
            ready.then_some(data.counts[1]),
        ),
        (
            "layout",
            "desktopUsage.omniRecords",
            ready.then_some(data.counts[2]),
        ),
        ("play", "desktopUsage.ttsUsage", None),
        (
            "download",
            "desktopUsage.reportedInput",
            reports.metrics[0].value(),
        ),
        (
            "upload",
            "desktopUsage.reportedOutput",
            reports.metrics[1].value(),
        ),
        ("bolt", "desktopUsage.rate", None),
        ("clock", "desktopUsage.duration", None),
    ];
    let columns = if ui.available_width() >= 600.0 {
        4
    } else if ui.available_width() >= 300.0 {
        2
    } else {
        1
    };
    let gap = if compact_height { 12.0 } else { 16.0 };
    let card_height = if compact_height { 82.0 } else { 88.0 };
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    for row in metrics.chunks(columns) {
        let (_, bounds) = ui.allocate_space(vec2(ui.available_width(), card_height));
        let width = (bounds.width() + gap) / columns as f32 - gap;
        for (index, &(icon, key, number)) in row.iter().enumerate() {
            let card = egui::Rect::from_min_size(
                bounds.min + vec2(index as f32 * (width + gap), 0.0),
                vec2(width, card_height),
            );
            ui.painter()
                .rect_filled(card, 25, ui.visuals().window_fill());
            let inner = card.shrink(16.0);
            let muted = ui.visuals().weak_text_color();
            let mut label = egui::Rect::from_min_size(inner.min, vec2(inner.width(), 18.0));
            crate::icons::paint(ui, icon, label.left_center() + vec2(6.0, 0.0), 13.0, muted);
            label.min.x += 19.0;
            let mut tooltip = view.t(key).to_owned();
            let value = match key {
                "desktopUsage.rate" => {
                    if view.data(LEDGER)["records"].is_array() {
                        let counts = format!("{}/{}", reports.comparable.count, reports.records);
                        let font = design::medium(10.0);
                        let badge_width = ui
                            .painter()
                            .layout_no_wrap(counts.clone(), font.clone(), muted)
                            .size()
                            .x
                            + 12.0;
                        if badge_width + 30.0 < label.width() {
                            let badge = egui::Rect::from_min_size(
                                label.right_top() - vec2(badge_width, 0.0),
                                vec2(badge_width, 18.0),
                            );
                            ui.painter().rect_filled(
                                badge,
                                9,
                                ui.visuals().widgets.inactive.weak_bg_fill,
                            );
                            ui.painter().text(
                                badge.center(),
                                egui::Align2::CENTER_CENTER,
                                &counts,
                                font,
                                muted,
                            );
                            label.max.x = badge.left() - 6.0;
                        }
                        tooltip
                            .push_str(&format!("\n{} · {counts}", view.t("desktopUsage.coverage")));
                    }
                    percent(reports.rate(), view)
                }
                "desktopUsage.duration" => duration.clone(),
                _ => compact(number),
            };
            design::line(
                ui,
                label,
                view.t(key),
                egui::FontId::proportional(12.0),
                muted,
            );
            let amount = egui::Rect::from_min_size(
                inner.left_bottom() - vec2(0.0, 28.0),
                vec2(inner.width(), 28.0),
            );
            let color = if value == "—" {
                design::dim(ui)
            } else {
                ui.visuals().text_color()
            };
            design::line(ui, amount, &value, design::semibold(22.0), color);
            let exact = number.map(|n| n.to_string()).unwrap_or(value);
            ui.interact(card, ui.scope_id().with(key), egui::Sense::hover())
                .on_hover_text(format!("{tooltip}\n{exact}"));
        }
    }
    if !ready {
        return;
    }
    design::panel(ui)
        .inner_margin(18)
        .corner_radius(25)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            let peak = data.daily.values().copied().max().unwrap_or_default();
            let total = data.daily.values().sum::<u64>();
            let average = total as f64 / data.daily.len().max(1) as f64;
            let average = if average >= 10.0 {
                average.round().to_string()
            } else {
                crate::overview::decimal(average, view.locale)
                    .trim_end_matches(".0")
                    .trim_end_matches(",0")
                    .to_owned()
            };
            let summary = view
                .t("desktopUsage.summary")
                .replace("{{count}}", &total.to_string())
                .replace("{{average}}", &average);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(view.t("desktopUsage.daily")).font(design::semibold(14.0)));
                ui.label(RichText::new(summary).size(12.0).weak());
                if peak > 0 {
                    let text = view
                        .t("desktopUsage.dailyPeak")
                        .replace("{{count}}", &peak.to_string());
                    let font = design::medium(11.0);
                    let color = ui.visuals().weak_text_color();
                    let width = ui
                        .painter()
                        .layout_no_wrap(text.clone(), font.clone(), color)
                        .size()
                        .x
                        + 16.0;
                    ui.add_space((ui.available_rect_before_wrap().width() - width - 2.0).max(0.0));
                    let (_, pill) = ui.allocate_space(vec2(width, 20.0));
                    ui.painter()
                        .rect_filled(pill, 10, ui.visuals().widgets.inactive.weak_bg_fill);
                    ui.painter().text(
                        pill.center(),
                        egui::Align2::CENTER_CENTER,
                        text,
                        font,
                        color,
                    );
                }
            });
            let height = if compact_height { 134.0 } else { 160.0 };
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
            let step = area.width() / data.daily.len().max(1) as f32;
            let dense = data.daily.len() > 7 || step < 46.0;
            for (index, (date, &count)) in data.daily.iter().enumerate() {
                let x = area.left() + (index as f32 + 0.5) * step;
                let base = area.bottom() - 24.0;
                let track = area.height() - if dense { 30.0 } else { 46.0 };
                let height = if count == 0 {
                    3.0
                } else {
                    (count as f32 / peak.max(1) as f32).max(0.06) * track
                };
                let bar = egui::Rect::from_center_size(
                    egui::pos2(x, base - height / 2.0),
                    vec2(
                        (step - if dense { 4.0 } else { 6.0 }).clamp(1.0, 72.0),
                        height,
                    ),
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
                    ui.visuals().widgets.inactive.weak_bg_fill
                } else if response.hovered() || index + 1 == data.daily.len() {
                    ui.visuals().hyperlink_color
                } else {
                    ui.visuals().weak_text_color().gamma_multiply(0.52)
                };
                ui.painter().rect_filled(bar, 4, color);
                response.on_hover_text(format!(
                    "{} · {count}",
                    crate::overview::local_date(date, view.locale, true)
                ));
                if !dense {
                    ui.painter().text(
                        egui::pos2(x, area.top() + 9.0),
                        egui::Align2::CENTER_CENTER,
                        count,
                        design::medium(11.0),
                        design::secondary(ui),
                    );
                }
                if !dense
                    || index == 0
                    || index == data.daily.len().saturating_sub(1) / 2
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
