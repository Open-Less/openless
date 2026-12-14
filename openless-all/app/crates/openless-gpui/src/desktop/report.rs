use super::Desktop;
use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone};
use super::theme::{RADIUS_CARD, RADIUS_PANEL};
use chrono::{Days, Local, NaiveDate};
use gpui::{
    Context, Div, FontWeight, PromptButton, PromptLevel, Window, div, prelude::*, px, relative,
};
use gpui_component::tooltip::Tooltip;
use openless_core::{
    HistorySource,
    usage_ledger::{CacheInputAccounting, ServiceKind, ServicePurpose, UsageLedger, UsageRecord},
};
use std::collections::BTreeMap;

const PURPOSES: [&str; 6] = [
    "dictationPostprocess",
    "quickNote",
    "translation",
    "selection",
    "question",
    "other",
];
const TOKEN_LABELS: [&str; 5] = ["input", "output", "cachedInput", "cacheWrite", "rate"];
const MAX_SAFE: u64 = 9_007_199_254_740_991;

#[derive(Default)]
struct Metric {
    sum: u64,
    count: usize,
}

impl Metric {
    fn add(&mut self, value: Option<u64>) {
        if let Some(value) = value.filter(|n| *n <= MAX_SAFE) {
            self.sum = self.sum.saturating_add(value);
            self.count += 1;
        }
    }
    fn display(&self) -> String {
        if self.count == 0 || self.sum > MAX_SAFE {
            "—".into()
        } else {
            compact(self.sum)
        }
    }
}

fn compact(value: u64) -> String {
    if value < 1000 {
        return value.to_string();
    }
    for (scale, suffix) in [(1_000_000_000., "B"), (1_000_000., "M"), (1000., "K")] {
        let scaled = value as f64 / scale;
        if scaled >= 0.99995 {
            let rounded = (scaled * 10.).round() / 10.;
            return format!("{rounded}{suffix}");
        }
    }
    value.to_string()
}

#[derive(Default)]
struct Totals {
    calls: usize,
    tokens: [Metric; 4],
    cached: u64,
    comparable: u64,
    coverage: usize,
}

impl Totals {
    fn append(&mut self, record: &UsageRecord) {
        self.calls += 1;
        for (metric, value) in self.tokens.iter_mut().zip([
            record.input_tokens,
            record.output_tokens,
            record.cached_input_tokens,
            record.cache_write_input_tokens,
        ]) {
            metric.add(value);
        }
        if !matches!(record.kind, ServiceKind::Llm | ServiceKind::Multimodal) {
            return;
        }
        let (Some(input), Some(read)) = (record.input_tokens, record.cached_input_tokens) else {
            return;
        };
        let total = match (record.input_accounting, record.cache_write_input_tokens) {
            (Some(CacheInputAccounting::Inclusive), _) => input,
            (Some(CacheInputAccounting::ExcludesCache), Some(write)) => {
                input.saturating_add(read).saturating_add(write)
            }
            _ => return,
        };
        if total > 0 && total <= MAX_SAFE && read <= total {
            self.cached = self.cached.saturating_add(read);
            self.comparable = self.comparable.saturating_add(total);
            self.coverage += 1;
        }
    }

    fn ratio(&self) -> Option<f64> {
        (self.comparable > 0 && self.comparable <= MAX_SAFE)
            .then(|| self.cached as f64 / self.comparable as f64)
    }

    fn rate(&self) -> String {
        self.ratio()
            .map(|ratio| format!("{:.1}%", ratio * 100.))
            .unwrap_or_else(|| "—".into())
    }
}

#[derive(PartialOrd, Ord, PartialEq, Eq)]
struct Model<'a> {
    service: Option<&'a str>,
    channel: Option<&'a str>,
    model: Option<&'a str>,
    protocol: Option<&'a str>,
}

struct Report<'a> {
    first: NaiveDate,
    daily: Vec<usize>,
    stages: [u64; 3],
    duration: Option<u64>,
    total: Totals,
    purposes: [Totals; 6],
    models: BTreeMap<Model<'a>, Totals>,
    services: BTreeMap<(&'static str, &'a str, Option<&'a str>), u64>,
}

impl<'a> Report<'a> {
    fn collect(view: &'a Desktop) -> Self {
        let now = Local::now();
        let days = if view.usage_days == 7 { 7 } else { 30 };
        let cutoff = now.timestamp_millis() - days * 86_400_000;
        let first = now.date_naive() - Days::new((days - 1) as u64);
        let mut report = Self {
            first,
            daily: vec![0; days as usize],
            stages: [0; 3],
            duration: Some(0),
            total: Totals::default(),
            purposes: Default::default(),
            models: BTreeMap::new(),
            services: BTreeMap::new(),
        };
        for entry in &view.data.history {
            if entry.source != HistorySource::Voice {
                continue;
            }
            let Ok(time) = chrono::DateTime::parse_from_rfc3339(&entry.created_at) else {
                continue;
            };
            if time.timestamp_millis() < cutoff {
                continue;
            }
            let index = (time.with_timezone(&Local).date_naive() - first).num_days();
            if let Some(bucket) = report.daily.get_mut(index as usize) {
                *bucket += 1;
            }
            report.duration = report
                .duration
                .zip(entry.duration_ms)
                .map(|(a, b)| a.saturating_add(b));
            let mut stage =
                |i: usize, key: &'static str, provider: Option<&'a str>, model: Option<&'a str>| {
                    if let Some(provider) = provider.filter(|v| !v.is_empty()) {
                        report.stages[i] += 1;
                        *report
                            .services
                            .entry((key, provider, model.filter(|v| !v.is_empty())))
                            .or_default() += 1;
                    }
                };
            if entry.pipeline_mode.as_deref() == Some("multimodal") {
                stage(
                    2,
                    "desktopUsage.kinds.multimodal",
                    entry.llm_provider.as_deref(),
                    entry.llm_model.as_deref(),
                );
            } else {
                stage(
                    0,
                    "desktopUsage.kinds.asr",
                    entry.asr_provider.as_deref(),
                    entry.asr_model.as_deref(),
                );
                let key = if entry.translation_active {
                    "desktopUsage.purposes.translation"
                } else {
                    "desktopUsage.purposes.dictationPostprocess"
                };
                stage(
                    1,
                    key,
                    entry.llm_provider.as_deref(),
                    entry.llm_model.as_deref(),
                );
            }
        }
        for record in &view.data.usage {
            if !(cutoff..=now.timestamp_millis()).contains(&record.occurred_at_ms) {
                continue;
            }
            report.total.append(record);
            let model = Model {
                service: record.service.as_deref(),
                channel: record.channel.as_deref(),
                model: record.model.as_deref(),
                protocol: record.protocol.as_deref(),
            };
            report.models.entry(model).or_default().append(record);
            if matches!(record.kind, ServiceKind::Llm | ServiceKind::Multimodal) {
                let index = match record.purpose {
                    ServicePurpose::Dictation if record.kind == ServiceKind::Multimodal => 0,
                    ServicePurpose::DictationPostprocess => 0,
                    ServicePurpose::QuickNote => 1,
                    ServicePurpose::Translation => 2,
                    ServicePurpose::Selection => 3,
                    ServicePurpose::Question => 4,
                    _ => 5,
                };
                report.purposes[index].append(record);
            }
        }
        report
    }
}

impl Desktop {
    fn clear_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let confirmation = window.prompt(
            PromptLevel::Warning,
            &self.t("usage.clear"),
            Some(&self.t("usage.clearScope")),
            &[
                PromptButton::ok(self.t("common.delete")),
                PromptButton::cancel(self.t("common.cancel")),
            ],
            cx,
        );
        let backend = self.backend.clone();
        self.perform(cx, async move {
            if confirmation.await? == 0 {
                if let Some(recorder) = &backend.services().usage_recorder {
                    recorder.clear()?;
                } else {
                    UsageLedger::at_data_dir(&backend.config().data_dir)?.clear()?;
                }
            }
            Ok(())
        });
    }

    pub(super) fn usage(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let width = self.content_width(window);
        let totals = Report::collect(self);
        let mut tabs = self.segmented_track();
        for (i, key) in ["overview", "purpose", "services"].into_iter().enumerate() {
            tabs = tabs.child(self.segmented_option(
                ("usage-tab", i),
                self.t(&format!("desktopUsage.tabs.{key}")),
                None,
                self.usage_tab == i,
                false,
                cx,
                move |view, _, cx| {
                    view.usage_tab = i;
                    cx.notify();
                },
            ));
        }
        let mut periods = self.segmented_track();
        for days in [7, 30] {
            periods = periods.child(self.segmented_option(
                ("usage-period", days as usize),
                self.t(&format!("desktopUsage.periods.last{days}Days")),
                None,
                self.usage_days == days,
                true,
                cx,
                move |view, _, cx| {
                    view.usage_days = days;
                    cx.notify();
                },
            ));
        }
        let controls = self.row().justify_between().flex_wrap().child(tabs).child(
            self.row()
                .flex_wrap()
                .child(periods)
                .when(self.usage_tab == 1, |row| {
                    row.child(self.ol_button_icon(
                        "clear-usage",
                        "trash",
                        self.t("usage.clear"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        Self::clear_usage,
                    ))
                }),
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16. * s))
            .child(controls);
        if self.loading && self.data.history.is_empty() && self.data.usage.is_empty() {
            return body;
        }
        match self.usage_tab {
            1 => body = body.child(self.purpose_cards(&totals, width)),
            2 => body = body.child(self.service_columns(&totals, width, window)),
            _ => {
                body = body
                    .child(self.usage_metrics(&totals, width))
                    .child(self.daily_usage(&totals))
            }
        }
        body
    }

    fn usage_badge(&self, text: String) -> Div {
        self.pill(text, PillTone::Default, PillSize::Sm)
    }

    fn usage_metrics(&self, report: &Report, width: f32) -> Div {
        let s = self.scale();
        let duration = report
            .duration
            .map(|ms| {
                if ms > 0 && ms < 60000 {
                    self.t("common.durationSeconds")
                        .replace("{{value}}", &((ms + 500) / 1000).to_string())
                } else {
                    self.t("overview.period.minutes")
                        .replace("{{value}}", &(ms.saturating_add(30000) / 60000).to_string())
                }
            })
            .unwrap_or_else(|| "—".into());
        let total = &report.total;
        let items = [
            (
                "asrRecords",
                "mic",
                compact(report.stages[0]),
                Some(report.stages[0]),
            ),
            (
                "processing",
                "sparkle",
                compact(report.stages[1]),
                Some(report.stages[1]),
            ),
            (
                "omniRecords",
                "layout",
                compact(report.stages[2]),
                Some(report.stages[2]),
            ),
            ("ttsUsage", "play", "—".to_owned(), None),
            (
                "reportedInput",
                "download",
                total.tokens[0].display(),
                Some(total.tokens[0].sum),
            ),
            (
                "reportedOutput",
                "upload",
                total.tokens[1].display(),
                Some(total.tokens[1].sum),
            ),
            ("rate", "bolt", total.rate(), None),
            ("duration", "clock", duration, None),
        ];
        let mut grid = div().flex().flex_col().gap(px(14. * s));
        for chunk in items.chunks(if width < 600. { 2 } else { 4 }) {
            let mut line = div().flex().gap(px(14. * s));
            for (key, icon, value, exact) in chunk {
                let label = self.t(&format!("desktopUsage.{key}"));
                let hint = if *key == "rate" {
                    self.t("desktopUsage.coverage")
                } else if value == "—" {
                    label.clone()
                } else {
                    format!(
                        "{} · {}",
                        label,
                        exact
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| value.clone())
                    )
                };
                line = line.child(
                    self.card()
                        .id(*key)
                        .flex_1()
                        .rounded(px(RADIUS_CARD * s))
                        .p(px(16. * s))
                        .gap(px(8. * s))
                        .tooltip(move |win, cx| Tooltip::new(hint.clone()).build(win, cx))
                        .child(
                            self.row()
                                .items_start()
                                .min_h(px(30. * s))
                                .gap(px(6. * s))
                                .text_color(self.colors.ink_3)
                                .child(
                                    crate::assets::icon(icon)
                                        .size(px(14. * s))
                                        .mt(px(1. * s))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    self.label(label)
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.5 * s))
                                        .line_height(px(15. * s)),
                                )
                                .when(*key == "rate", |row| {
                                    row.child(self.usage_badge(format!(
                                        "{}/{}",
                                        total.coverage, total.calls
                                    )))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(24. * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .when_some(self.font_family("numbers"), |el, f| el.font_family(f))
                                .when(value == "—", |v| v.text_color(self.colors.ink_4))
                                .child(value.clone()),
                        ),
                );
            }
            grid = grid.child(line);
        }
        grid
    }

    fn daily_usage(&self, report: &Report) -> Div {
        let s = self.scale();
        let sum: usize = report.daily.iter().sum();
        let peak = report.daily.iter().copied().max().unwrap_or(0);
        let count = report.daily.len();
        let mean = sum as f64 / count as f64;
        let average = if mean >= 10. {
            mean.round()
        } else {
            (mean * 10.).round() / 10.
        };
        let dense = count > 7;
        let mut bars = div()
            .flex()
            .items_end()
            .h(px(64. * s))
            .gap(px(if dense { 4. } else { 10. } * s));
        let mut labels = self.row().justify_between();
        for (i, &value) in report.daily.iter().enumerate() {
            let day = report.first + Days::new(i as u64);
            let tooltip = format!("{} · {value}", self.day_label(day));
            let height = if value == 0 {
                4.
            } else {
                (value as f32 / peak.max(1) as f32 * 46.).max(8.)
            };
            bars = bars.child(
                div()
                    .id(("usage-day", i))
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .hover(|node| node.opacity(0.72))
                    .tooltip(move |win, cx| Tooltip::new(tooltip.clone()).build(win, cx))
                    .when(!dense, |col| {
                        col.child(
                            self.label(value.to_string())
                                .text_size(px(10. * s))
                                .text_center()
                                .whitespace_nowrap()
                                .mb_1(),
                        )
                    })
                    .child(div().rounded(px(4. * s)).w_full().h(px(height * s)).bg(
                        if value == 0 {
                            self.colors.line_strong
                        } else {
                            self.colors.blue
                        },
                    )),
            );
            if !dense || [0, (count - 1) / 2, count - 1].contains(&i) {
                labels = labels.child(
                    self.label(day.format("%-m/%-d").to_string())
                        .text_size(px(11. * s)),
                );
            }
        }
        self.card()
            .rounded(px(RADIUS_CARD * s))
            .child(
                self.row()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(15.5 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.colors.ink)
                            .child(self.t("desktopUsage.daily")),
                    )
                    .child(
                        self.label(
                            self.t("desktopUsage.summary")
                                .replace("{{count}}", &sum.to_string())
                                .replace("{{average}}", &average.to_string()),
                        ),
                    )
                    .child(div().flex_1())
                    .when(sum > 0, |row| {
                        row.child(
                            self.usage_badge(
                                self.t("desktopUsage.dailyPeak")
                                    .replace("{{count}}", &peak.to_string()),
                            ),
                        )
                    }),
            )
            .child(bars.border_b(px(0.5)).border_color(self.colors.line_soft).pb(px(4. * s)))
            .child(labels)
    }

    fn purpose_cards(&self, report: &Report, width: f32) -> Div {
        let s = self.scale();
        let count = if width >= 720. {
            3
        } else if width >= 460. {
            2
        } else {
            1
        };
        let mut grid = div().flex().flex_col().gap(px(14. * s));
        for (i, group) in report.purposes.chunks(count).enumerate() {
            let mut row = div().flex().gap(px(14. * s));
            for (j, stats) in group.iter().enumerate() {
                let mut panel = self.card().flex_1().gap_2().rounded(px(RADIUS_CARD * s)).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .mb_1()
                        .child(self.t(&format!(
                            "desktopUsage.purposes.{}",
                            PURPOSES[i * count + j]
                        ))),
                );
                for (index, label) in TOKEN_LABELS.iter().enumerate() {
                    let (value, coverage) = stats
                        .tokens
                        .get(index)
                        .map(|m| (m.display(), m.count))
                        .unwrap_or_else(|| (stats.rate(), stats.coverage));
                    panel = panel.child(
                        self.row()
                            .child(
                                self.label(self.t(&format!("desktopUsage.{label}")))
                                    .flex_1(),
                            )
                            .when(coverage > 0 && coverage < stats.calls, |r| {
                                r.child(self.usage_badge(format!("{coverage}/{}", stats.calls)))
                            })
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(value == "—", |v| v.text_color(self.colors.faint))
                                    .child(value),
                            ),
                    );
                }
                row = row.child(panel);
            }
            grid = grid.child(row);
        }
        grid
    }

    fn service_columns(&self, report: &Report, width: f32, window: &Window) -> Div {
        let s = self.scale();
        let narrow = width < 630.;
        let panel_height = (f32::from(window.viewport_size().height) / s - 260.).max(250.);
        let panel = |key: &str, items: usize, body: gpui::Stateful<Div>| {
            self.card()
                .rounded(px(RADIUS_CARD * s))
                .when(!narrow, |node| node.flex_1())
                .h(px(panel_height * s))
                .child(
                    self.row()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(self.t(key)))
                        .child(self.usage_badge(items.to_string())),
                )
                .child(
                    body.flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .rounded(px(RADIUS_PANEL * s))
                        .bg(self.colors.surface)
                        .px(px(14. * s)),
                )
        };
        let meter = |ratio: f32| {
            let clamped = if ratio > 0. {
                ratio.clamp(0.04, 1.)
            } else {
                0.
            };
            div()
                .rounded_full()
                .w_full()
                .h(px(5. * s))
                .bg(self.colors.surface_2)
                .child(
                    div()
                        .rounded_full()
                        .h_full()
                        .w(relative(clamped))
                        .bg(self.colors.blue),
                )
        };
        let translated = |group: &str, name: &str| {
            let key = format!("desktopUsage.{group}.{name}");
            let value = self.t(&key);
            if value == key { name.to_owned() } else { value }
        };
        let mut models = div().id("usage-cache");
        let mut reports = report.models.iter().collect::<Vec<_>>();
        reports.sort_by_key(|(_, stats)| std::cmp::Reverse((stats.coverage, stats.calls)));
        for (model, stats) in reports {
            let title = model
                .model
                .map(str::to_owned)
                .unwrap_or_else(|| self.t("desktopUsage.service.unknown"));
            let mut labels = Vec::new();
            if let Some(name) = model.service {
                labels.push(translated("services", name));
            }
            if let Some(channel) = model.channel {
                labels.push(channel.to_owned());
            }
            labels.dedup();
            labels.retain(|label| label != &title && !label.is_empty());
            let protocol_pill = model.protocol.map(|p| translated("protocols", p));
            models = models.child(
                self.row()
                    .py_3()
                    .border_b_1()
                    .border_color(self.colors.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                self.row()
                                    .flex_wrap()
                                    .gap(px(6. * s))
                                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                                    .when_some(protocol_pill, |r, p| {
                                        r.child(self.pill(p, PillTone::Outline, PillSize::Sm))
                                    }),
                            )
                            .child(self.label(labels.join(" · "))),
                    )
                    .child(
                        div()
                            .w(relative(0.32))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_right()
                            .child(stats.rate())
                            .child(meter(stats.ratio().unwrap_or_default() as f32))
                            .child(self.label(format!("{}/{}", stats.coverage, stats.calls))),
                    ),
            );
        }
        if report.models.is_empty() {
            models = models.child(
                self.label(self.t("emptyStates.firstUse.usageCacheTitle"))
                    .py_4(),
            );
        }
        let mut services = div().id("usage-services");
        let total: u64 = report.services.values().sum();
        let mut groups = report.services.iter().collect::<Vec<_>>();
        groups.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        for ((key, provider, model), calls) in groups {
            let share = *calls as f32 / total.max(1) as f32;
            let name = match model {
                Some(model) if model != provider => format!("{provider} · {model}"),
                _ => provider.to_string(),
            };
            let badge_tone = match *key {
                "desktopUsage.kinds.asr" => PillTone::Blue,
                "desktopUsage.kinds.multimodal" => PillTone::Ok,
                _ => PillTone::Outline,
            };
            services = services.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .py_3()
                    .border_b_1()
                    .border_color(self.colors.line)
                    .child(
                        self.row()
                            .flex_wrap()
                            .child(self.pill(self.t(key), badge_tone, PillSize::Sm))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(75. * s))
                                    .text_size(px(12. * s))
                                    .child(name),
                            )
                            .child(calls.to_string())
                            .child(self.label(format!("{:.1}%", share * 100.))),
                    )
                    .child(meter(share)),
            );
        }
        if report.services.is_empty() {
            services = services.child(self.label(self.t("overview.metricNoData")).py_4());
        }
        div()
            .flex()
            .gap(px(16. * s))
            .when(narrow, |node| node.flex_col())
            .child(panel("desktopUsage.models", report.models.len(), models))
            .child(panel("desktopUsage.calls", report.services.len(), services))
    }
}
