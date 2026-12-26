use crate::{overview::local_time, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use jiff::{Span, ZonedDateTime, civil::Date};
use openless_core::{
    HistorySource,
    usage_ledger::{
        CacheCoverageStatus, ServicePurpose, UsageFilter, UsageMetrics, UsageRecord, UsageSummary,
        aggregate_usage,
    },
};
use std::collections::BTreeMap;

pub struct Usage {
    tab: usize,
    days: usize,
    purpose_filter: Option<ServicePurpose>,
    loading: bool,
    again: bool,
    data: Report,
    error: Option<String>,
}
impl Default for Usage {
    fn default() -> Self {
        Self {
            tab: 0,
            days: 30,
            purpose_filter: None,
            loading: false,
            again: false,
            data: Report::default(),
            error: None,
        }
    }
}

const METRIC_CARD_MIN_H_DP: f32 = 96.;
const METRIC_CARD_GAP_DP: f32 = 8.;
const METRIC_GRID_GAP_DP: f32 = 14.;
const METRIC_TITLE_LINE_H_DP: f32 = 18.;
const CACHE_SUBCARD_GAP_DP: f32 = 12.;
const CACHE_EMPTY_NOTE_KEY: &str = "desktop.usageCacheEmptyNote";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheTagTone {
    Accent,
    Neutral,
    Muted,
}

fn format_compact_count(n: u128) -> String {
    if n >= 1000 {
        let (factor, unit) = if n >= 999_950_000 {
            (1e9, "B")
        } else if n >= 999_950 {
            (1e6, "M")
        } else {
            (1e3, "K")
        };
        let val = format!("{:.1}", n as f64 / factor);
        return format!("{}{unit}", val.strip_suffix(".0").unwrap_or(&val));
    }
    n.to_string()
}

fn format_reported_metric(sum: u128, reported_calls: usize) -> String {
    if reported_calls == 0 {
        return "—".into();
    }
    format_compact_count(sum)
}

fn format_sample_ratio(reported_calls: usize, eligible_calls: usize) -> Option<String> {
    (eligible_calls > 0).then(|| format!("{reported_calls}/{eligible_calls}"))
}

fn format_hit_rate(metrics: &UsageMetrics) -> String {
    metrics
        .hit_rate_percent()
        .map_or_else(|| "—".into(), |rate| {
            if rate > 0.0 && rate < 0.1 { "<0.1%".into() } else { format!("{rate:.1}%") }
        })
}

fn format_covered_tokens(metrics: &UsageMetrics) -> Option<String> {
    (metrics.comparable_input_tokens > 0).then(|| {
        format!(
            "{} / {}",
            format_compact_count(metrics.comparable_cached_tokens),
            format_compact_count(metrics.comparable_input_tokens)
        )
    })
}

fn format_cache_rate_detail(metrics: &UsageMetrics, coverage_label: &str) -> Option<String> {
    if metrics.eligible_calls == 0 {
        return None;
    }
    Some(match format_covered_tokens(metrics) {
        Some(tokens) => format!("{tokens} · {coverage_label}"),
        None => coverage_label.to_owned(),
    })
}

fn usage_stretched_row(gap_dp: f32) -> Div {
    let mut line = div().flex().flex_row().w_full().min_w_0().gap(dp(gap_dp));
    line.style().align_items = Some(AlignItems::Stretch);
    line
}

fn usage_metric_card_shell(p: Palette) -> Div {
    p.card()
        .flex_1()
        .min_w_0()
        .min_h(dp(METRIC_CARD_MIN_H_DP))
        .justify_between()
        .gap(dp(METRIC_CARD_GAP_DP))
}

fn cache_status_tags(status: CacheCoverageStatus) -> Vec<(&'static str, CacheTagTone)> {
    match status {
        CacheCoverageStatus::NoEligibleCalls => {
            vec![("usage.cacheStatusNoEligible", CacheTagTone::Muted)]
        }
        CacheCoverageStatus::Unreported => {
            vec![("usage.cacheStatusUnreported", CacheTagTone::Muted)]
        }
        CacheCoverageStatus::WriteOnly => {
            vec![("usage.cacheStatusWriteOnly", CacheTagTone::Accent)]
        }
        CacheCoverageStatus::Uncomparable => {
            vec![("usage.cacheStatusUncomparable", CacheTagTone::Neutral)]
        }
        CacheCoverageStatus::ZeroHits {
            partial,
            has_writes,
        } => {
            let mut tags = vec![("usage.cacheStatusZeroHits", CacheTagTone::Neutral)];
            if has_writes {
                tags.push(("usage.cacheStatusWithWrites", CacheTagTone::Accent));
            }
            if partial {
                tags.push(("usage.cacheStatusPartial", CacheTagTone::Muted));
            }
            tags
        }
        CacheCoverageStatus::Hits {
            partial,
            has_writes,
        } => {
            let mut tags = Vec::new();
            if has_writes {
                tags.push(("usage.cacheStatusWithWrites", CacheTagTone::Accent));
            }
            if partial {
                tags.push(("usage.cacheStatusPartial", CacheTagTone::Muted));
            }
            tags
        }
    }
}

fn cache_tag_colors(p: Palette, tone: CacheTagTone) -> (Hsla, Hsla) {
    match tone {
        CacheTagTone::Accent => (p.subtle, p.blue),
        CacheTagTone::Neutral => (p.surface, p.secondary),
        CacheTagTone::Muted => (p.surface, p.muted),
    }
}

#[derive(Default)]
struct Report {
    loaded_days: usize,
    stages: [usize; 3],
    duration: Option<u64>,
    records: Vec<UsageRecord>,
    missed: u64,
    days: Vec<(Date, usize)>,
    calls: BTreeMap<(&'static str, String), usize>,
}
fn purpose(value: ServicePurpose) -> &'static str {
    match value {
        ServicePurpose::Dictation => "ledger.dictation",
        ServicePurpose::DictationPostprocess => "ledger.processing",
        ServicePurpose::Translation => "nav.translation",
        ServicePurpose::Selection => "ledger.selection",
        ServicePurpose::Question => "ledger.question",
        ServicePurpose::QuickNote => "nav.quickNote",
        ServicePurpose::VoiceEdit => "history.voiceEdit",
        ServicePurpose::CloudNote => "ledger.cloudNote",
        ServicePurpose::Other => "ledger.other",
    }
}
fn build_usage_days(today: Date, period: usize) -> Vec<(Date, usize)> {
    (0..period)
        .rev()
        .filter_map(|i| {
            today
                .checked_sub(Span::new().days(i64::try_from(i).ok()?))
                .ok()
        })
        .map(|day| (day, 0))
        .collect()
}

fn usage_day_index(today: Date, entry_day: Date, period: usize) -> Option<usize> {
    let days_ago = usize::try_from(today.since(entry_day).ok()?.get_days()).ok()?;
    period.checked_sub(1)?.checked_sub(days_ago)
}

impl Report {
    fn load(core: &openless_core::OpenLessBackend, period: usize) -> anyhow::Result<Self> {
        let now = ZonedDateTime::now();
        let to = now.timestamp().as_millisecond();
        let from = to - (period as i64) * 86_400_000;
        let mut data = Report {
            loaded_days: period,
            duration: Some(0),
            days: build_usage_days(now.date(), period),
            ..Default::default()
        };
        for entry in core
            .list_history()?
            .into_iter()
            .filter(|item| item.source == HistorySource::Voice)
        {
            let Some(date) = local_time(&entry)
                .filter(|t| (from..=to).contains(&t.timestamp().as_millisecond()))
            else {
                continue;
            };
            if let Some(slot) = usage_day_index(now.date(), date.date(), period)
                && let Some((_, count)) = data.days.get_mut(slot)
            {
                *count += 1;
            }
            data.duration = data
                .duration
                .zip(entry.duration_ms)
                .map(|(a, b)| a.saturating_add(b));
            let mut stage = |index: usize,
                             name: &'static str,
                             provider: Option<String>,
                             model: Option<String>| {
                if let Some(service) = provider.filter(|s| !s.is_empty()) {
                    let key = if let Some(model) = model {
                        format!("{service} · {model}")
                    } else {
                        service
                    };
                    data.stages[index] += 1;
                    *data.calls.entry((name, key)).or_default() += 1;
                }
            };
            if entry.pipeline_mode.as_deref() == Some("multimodal") {
                stage(2, "overview.omniKind", entry.llm_provider, entry.llm_model);
            } else {
                stage(0, "overview.asrKind", entry.asr_provider, entry.asr_model);
                stage(
                    1,
                    if entry.translation_active {
                        "nav.translation"
                    } else {
                        "ledger.processing"
                    },
                    entry.llm_provider,
                    entry.llm_model,
                );
            }
        }
        if let Some(recorder) = core.services().usage_recorder.as_ref() {
            let (records, dropped) = recorder.snapshot()?;
            data.missed = dropped;
            data.records = records
                .into_iter()
                .filter(|r| (from..=to).contains(&r.occurred_at_ms))
                .collect();
        }
        Ok(data)
    }
}

impl Workspace {
    pub fn read_usage(&mut self, cx: &mut Context<Self>) {
        if self.usage.loading {
            self.usage.again = true;
            return;
        }
        self.usage.loading = true;
        let core = self.desktop.core.clone();
        let period = self.usage.days;
        self.work(
            cx,
            async move { tokio::task::spawn_blocking(move || Report::load(&core, period)).await? },
            move |s, result, cx| {
                s.usage.loading = false;
                if s.usage.days == period {
                    match result {
                        Ok(data) => {
                            s.usage.data = data;
                            s.usage.error = None;
                        }
                        Err(error) => s.usage.error = Some(error.to_string()),
                    }
                }
                if std::mem::take(&mut s.usage.again) {
                    s.read_usage(cx);
                }
            },
        );
    }
    pub fn usage_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let u = &self.usage;
        let d = &u.data;
        let segments = p.segments();
        let nav = segments.track().children(
            ["nav.overview", "ledger.purpose", "ledger.services"]
                .into_iter()
                .enumerate()
                .map(|(i, key)| {
                    segments
                        .item(("tab", i), self.t(key), u.tab == i)
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.usage.tab = i;
                            cx.notify();
                        }))
                }),
        );
        let segments = p.segments();
        let periods = segments.track().children([7usize, 30].into_iter().map(|n| {
            p.tabular(segments.item(
                ("days", n),
                self.t(&format!("overview.period.last{n}Days")),
                u.days == n,
            ))
            .on_press(self.click(cx, move |s, _, cx| {
                s.usage.days = n;
                s.read_usage(cx);
                cx.notify();
            }))
        }));
        let compact = self.prefs.stacked_row_layout || self.size.width < 970.;
        let header = row()
            .flex_none()
            .flex_wrap()
            .min_h(dp(36.))
            .justify_between()
            .gap(dp(10.))
            .child(
                row()
                    .flex_wrap()
                    .gap(dp(10.))
                    .child(nav)
                    .child(periods),
            )
            .when(u.tab == 1, |d| {
                d.child(
                    p.button("reset", self.t("usage.clear"))
                        .text_color(p.red)
                        .on_press(self.click(cx, |s, w, cx| {
                            let label = s.t("usage.clear");
                            s.destructive(
                                label.clone(),
                                s.t("usage.clearScope"),
                                label,
                                w,
                                cx,
                                |s, _, cx| {
                                    let core = s.desktop.core.clone();
                                    let unavailable = s.t("desktop.usageLedgerUnavailable").to_string();
                                    s.save_dialog(
                                        cx,
                                        async move {
                                            let recorder =
                                                core.services().usage_recorder.clone().ok_or_else(
                                                    || anyhow::anyhow!("{unavailable}"),
                                                )?;
                                            Ok(tokio::task::spawn_blocking(move || {
                                                recorder.clear()
                                            })
                                            .await??)
                                        },
                                        |s, _, cx| {
                                            s.read_usage(cx);
                                            s.toast(s.t("usage.cleared"), false, cx);
                                        },
                                    );
                                },
                            );
                        })),
                )
            });
        let summary = aggregate_usage(
            &d.records,
            &UsageFilter {
                purpose: u.purpose_filter,
                ..UsageFilter::default()
            },
        );
        let mut filter_purposes = summary.available_purposes.clone();
        if let Some(active_purpose) = u.purpose_filter
            && !filter_purposes.contains(&active_purpose)
        {
            filter_purposes.push(active_purpose);
        }
        let purpose_filters = (!filter_purposes.is_empty()).then(|| {
            let mut options = vec![None];
            options.extend(filter_purposes.into_iter().map(Some));
            row()
                .flex_none()
                .flex_wrap()
                .gap(dp(6.))
                .mb(dp(12.))
                .children(options.into_iter().enumerate().map(|(idx, target)| {
                    let selected = u.purpose_filter == target;
                    let text = match target {
                        None => self.t("usage.filterAll"),
                        Some(kind) => self.t(purpose(kind)),
                    };
                    p.control(("usage-purpose-filter", idx))
                        .named(text.clone())
                        .h(dp(28.))
                        .px(dp(10.))
                        .rounded(radius::sm())
                        .text_size(dp(12.))
                        .bg(if selected { p.subtle } else { p.surface })
                        .text_color(if selected { p.blue } else { p.secondary })
                        .child(text)
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.usage.purpose_filter = target;
                            cx.notify();
                        }))
                }))
        });
        let page = col()
            .size_full()
            .child(
                p.heading(
                    "",
                    self.t("shell.footer.usage"),
                    self.t("ledger.description"),
                )
                .flex_none()
                .mb(dp(24.)),
            )
            .child(div().mb(dp(14.)).child(header))
            .children(purpose_filters)
            .child(crate::motion::Disclosure {
                id: "usage-missed".into(),
                body: (d.missed != 0).then(|| {
                    div().pb(dp(14.)).child(p.numeric(
                        self.lang.count("ledger.incidents", d.missed),
                        13.,
                        p.red,
                    ))
                }),
            });
        if let Some(error) = &u.error {
            return page.child(self.empty_failed(
                "usage-failed",
                EmptySize::Page,
                ErrorScope::Usage,
                error,
                u.loading,
                self.click(cx, |s, _, cx| s.read_usage(cx)),
            ));
        }
        if u.loading && d.days.is_empty() && d.records.is_empty() {
            let skel_body = if u.tab == 0 {
                let cols = if compact { 2 } else { 4 };
                col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .gap(dp(12.))
                    .child(crate::skeleton::card_grid_gapped(
                        "usage-metrics-skel",
                        p,
                        cols,
                        8,
                        METRIC_CARD_MIN_H_DP,
                        METRIC_GRID_GAP_DP,
                        METRIC_GRID_GAP_DP,
                    ))
                    .child(
                        p.card()
                            .h(dp(250.))
                            .flex_shrink_0()
                            .gap(dp(14.))
                            .child(
                                row()
                                    .justify_between()
                                    .h(dp(22.))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .w(dp(110.))
                                            .h(dp(14.))
                                            .rounded(dp(7.))
                                            .bg(p.line.opacity(0.8)),
                                    )
                                    .child(
                                        div()
                                            .w(dp(84.))
                                            .h(dp(20.))
                                            .rounded(radius::sm())
                                            .bg(p.line.opacity(0.65)),
                                    ),
                            )
                            .child(crate::skeleton::chart_bars(
                                "usage-chart-skel",
                                p,
                                u.days.min(15),
                            ))
                            .child(div().h(dp(16.)).flex_shrink_0()),
                    )
                    .into_any_element()
            } else {
                let rows = crate::skeleton::fill_rows(
                    (self.size.height - 260.).max(200.),
                    76.,
                    3,
                    8,
                );
                p.card()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(crate::skeleton::list_rows_sized(
                        "usage-tab-skel",
                        p,
                        rows,
                        68.,
                        8.,
                        true,
                    ))
                    .into_any_element()
            };
            return page.child(skel_body);
        }
        if u.tab == 2 {
            return page.child(self.service_report(&summary, compact));
        }
        let mut content = col()
            .id(("usage", u.tab))
            .gap(dp(12.))
            .overflow_y_scroll()
            .flex_1();
        if u.tab == 1 {
            if summary.by_purpose.is_empty() {
                content = content.child(
                    self.empty_state(
                        "usage-purpose-empty",
                        EmptySize::Page,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.usageServicesTitle"),
                    )
                    .description(self.t("ledger.description"))
                    .icon("chart-bar"),
                );
            }
            for ((purpose_kind, model), data) in &summary.by_purpose {
                let status_tags = cache_status_tags(data.cache_status());
                let coverage = self.cache_coverage_label(data);
                let rate_subtitle = format_cache_rate_detail(data, &coverage);
                content = content.child(
                    p.card()
                        .gap(dp(13.))
                        .flex_shrink_0()
                        .child(
                            row()
                                .flex_wrap()
                                .gap(dp(8.))
                                .child(
                                    p.badge(self.t(purpose(*purpose_kind)))
                                        .bg(p.subtle)
                                        .text_color(p.blue),
                                )
                                .child(
                                    p.truncated(
                                        if model.is_empty() {
                                            self.t("ledger.unknown")
                                        } else {
                                            model.clone().into()
                                        },
                                        13.,
                                        FontWeight::NORMAL,
                                        p.ink,
                                    )
                                    .flex_1(),
                                )
                                .children(status_tags.into_iter().map(|(key, tone)| {
                                    let (bg, fg) = cache_tag_colors(p, tone);
                                    p.badge(self.t(key)).bg(bg).text_color(fg)
                                })),
                        )
                        .child(
                            div()
                                .grid()
                                .grid_cols(if compact { 3 } else { 5 })
                                .w_full()
                                .gap(dp(8.))
                                .children(
                                    [
                                        (
                                            "ledger.input",
                                            format_reported_metric(
                                                data.input_tokens,
                                                data.input_reported_calls,
                                            ),
                                            Some(format!(
                                                "{}/{}",
                                                data.input_reported_calls, data.calls
                                            )),
                                        ),
                                        (
                                            "ledger.output",
                                            format_reported_metric(
                                                data.output_tokens,
                                                data.output_reported_calls,
                                            ),
                                            Some(format!(
                                                "{}/{}",
                                                data.output_reported_calls, data.calls
                                            )),
                                        ),
                                        (
                                            "ledger.reads",
                                            format_reported_metric(
                                                data.cached_input_tokens,
                                                data.cache_read_reported_calls,
                                            ),
                                            format_sample_ratio(
                                                data.cache_read_reported_calls,
                                                data.eligible_calls,
                                            ),
                                        ),
                                        (
                                            "ledger.writes",
                                            format_reported_metric(
                                                data.cache_write_input_tokens,
                                                data.cache_write_reported_calls,
                                            ),
                                            format_sample_ratio(
                                                data.cache_write_reported_calls,
                                                data.eligible_calls,
                                            ),
                                        ),
                                        ("ledger.rate", format_hit_rate(data), rate_subtitle),
                                    ]
                                    .into_iter()
                                    .map(|(key, value, subtitle)| {
                                        col()
                                            .flex_1()
                                            .child(paragraph(self.t(key), 12., p.muted))
                                            .child(
                                                p.numeric(value, 17., p.ink)
                                                    .font_weight(FontWeight::SEMIBOLD),
                                            )
                                            .when_some(subtitle, |d, subtitle| {
                                                d.child(
                                                    p.tabular(paragraph(subtitle, 11., p.muted))
                                                        .font_family(p.fonts.numbers),
                                                )
                                            })
                                    }),
                                ),
                        ),
                );
            }
            if !summary.by_purpose.is_empty() {
                content = content.child(
                    div()
                        .px(dp(4.))
                        .child(paragraph(self.t("usage.cacheDenominatorNote"), 11.5, p.muted)),
                );
            }
            return page.child(content);
        }
        let totals = &summary.totals;
        let metrics = [
            ("asr", "mic", d.stages[0].to_string()),
            ("llm", "sparkle", d.stages[1].to_string()),
            ("omni", "layout", d.stages[2].to_string()),
            (
                "tts",
                "play",
                format_reported_metric(totals.synthesized_characters, totals.tts_reported_calls),
            ),
            (
                "input",
                "download",
                format_reported_metric(totals.input_tokens, totals.input_reported_calls),
            ),
            (
                "output",
                "upload",
                format_reported_metric(totals.output_tokens, totals.output_reported_calls),
            ),
            ("rate", "bolt", format_hit_rate(totals)),
            (
                "duration",
                "clock",
                d.duration
                    .map_or_else(|| "—".to_owned(), |ms| self.lang.duration(ms).to_string()),
            ),
        ];
        let metric_cols = if compact { 2 } else { 4 };
        let rate_badge = format_sample_ratio(totals.comparable_calls, totals.eligible_calls);
        // Use explicit flex rows instead of GPUI's implicit-row CSS grid with `h_full()` so
        // row 1 never stretches to the combined 2-row height or hides row 2 under later cards.
        content = content.child(
            col()
                .w_full()
                .gap(dp(METRIC_GRID_GAP_DP))
                .flex_shrink_0()
                .children(metrics.chunks(metric_cols).map(|chunk| {
                    usage_stretched_row(METRIC_GRID_GAP_DP).children(chunk.iter().map(
                        |(key, glyph, value)| {
                            usage_metric_card_shell(p)
                                .child(
                                    row()
                                        .gap(dp(7.))
                                        .items_start()
                                        .child(icon(glyph, 14., p.secondary).mt(dp(2.)))
                                        .child(
                                            paragraph(
                                                self.t(&format!("ledger.{key}")),
                                                12.,
                                                p.secondary,
                                            )
                                            .flex_1()
                                            .line_height(dp(METRIC_TITLE_LINE_H_DP))
                                            .line_clamp(2)
                                            .text_ellipsis(),
                                        ),
                                )
                                .child(
                                    row()
                                        .flex_wrap()
                                        .justify_between()
                                        .gap(dp(6.))
                                        .min_w_0()
                                        .child(
                                            p.numeric(value.clone(), 22., p.ink)
                                                .min_w_0()
                                                .overflow_hidden()
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .when_some(
                                            (*key == "rate")
                                                .then(|| rate_badge.clone())
                                                .flatten(),
                                            |d1, ratio| d1.child(p.numeric_badge(ratio, 38.)),
                                        ),
                                )
                        },
                    ))
                })),
        );
        let cache_tags = cache_status_tags(totals.cache_status());
        let has_eligible_cache = totals.eligible_calls > 0;
        let cache_coverage = self.cache_coverage_label(totals);
        let cache_rate_detail = format_cache_rate_detail(totals, &cache_coverage);
        let cache_reads_detail =
            format_sample_ratio(totals.cache_read_reported_calls, totals.eligible_calls);
        let cache_writes_detail =
            format_sample_ratio(totals.cache_write_reported_calls, totals.eligible_calls);
        let cache_rate_color = if matches!(totals.cache_status(), CacheCoverageStatus::Hits { .. })
        {
            p.green
        } else {
            p.ink
        };
        let cache_tiles = if compact {
            col().w_full().gap(dp(CACHE_SUBCARD_GAP_DP))
        } else {
            usage_stretched_row(CACHE_SUBCARD_GAP_DP)
        }
        .children(
            [
                (
                    "ledger.rate",
                    format_hit_rate(totals),
                    cache_rate_color,
                    cache_rate_detail,
                ),
                (
                    "ledger.reads",
                    format_reported_metric(
                        totals.cached_input_tokens,
                        totals.cache_read_reported_calls,
                    ),
                    p.ink,
                    cache_reads_detail,
                ),
                (
                    "ledger.writes",
                    format_reported_metric(
                        totals.cache_write_input_tokens,
                        totals.cache_write_reported_calls,
                    ),
                    p.ink,
                    cache_writes_detail,
                ),
            ]
            .into_iter()
            .map(|(key, value, value_color, detail)| {
                col()
                    .when_else(compact, |d| d.w_full().min_w_0(), |d| d.flex_1().min_w_0())
                    .gap(dp(3.))
                    .p(dp(12.))
                    .rounded(radius::inner(radius::CARD, 16.))
                    .bg(p.bg)
                    .child(paragraph(self.t(key), 12., p.secondary))
                    .child(
                        p.numeric(value, 20., value_color)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when_some(detail, |d, detail| {
                        d.child(
                            p.tabular(paragraph(detail, 11.5, p.muted))
                                .font_family(p.fonts.numbers),
                        )
                    })
            }),
        );
        let cache_card = p
            .card()
            .flex_shrink_0()
            .gap(dp(12.))
            .child(
                row()
                    .flex_wrap()
                    .min_h(dp(24.))
                    .justify_between()
                    .gap(dp(8.))
                    .child(
                        label(self.t("ledger.cache"), 15., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when(!cache_tags.is_empty(), |header_row| {
                        header_row.child(row().flex_wrap().gap(dp(6.)).children(
                            cache_tags.into_iter().map(|(key, tone)| {
                                let (bg, fg) = cache_tag_colors(p, tone);
                                p.badge(self.t(key)).bg(bg).text_color(fg)
                            }),
                        ))
                    }),
            )
            .child(
                col()
                    .w_full()
                    .gap(dp(3.))
                    .child(cache_tiles)
                    .when(!has_eligible_cache, |d| {
                        d.child(paragraph(self.t(CACHE_EMPTY_NOTE_KEY), 11.5, p.muted))
                    }),
            )
            .child(paragraph(self.t("usage.cacheDenominatorNote"), 11.5, p.muted));
        content = content.child(cache_card);
        let peak = d.days.iter().map(|(_, n)| *n).max().unwrap_or_default();
        let total = d.days.iter().map(|(_, n)| n).sum::<usize>();
        let loaded_days = if d.loaded_days == 0 {
            u.days
        } else {
            d.loaded_days
        };
        let chart = p
            .card()
            .h(dp(250.))
            .flex_shrink_0()
            .gap(dp(14.))
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .gap(dp(8.))
                    .child(
                        label(self.t("ledger.daily"), 15., p.ink).font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(p.numeric(
                        format!(
                            "{} · {}",
                            self.lang.number(total),
                            self.lang.fmt(
                                "overview.period.dailyAverage",
                                &[("value", self.lang.decimal(total as f64 / loaded_days as f64))]
                            )
                        ),
                        12.,
                        p.muted,
                    ))
                    .child(p.numeric_badge(self.lang.count("ledger.peak", peak), 84.)),
            )
            .child(if d.days.is_empty() {
                crate::skeleton::chart_bars("usage-daily-skel", p, u.days.min(15))
                    .into_any_element()
            } else {
                let show_counts = loaded_days == 7 && d.days.len() <= 7;
                div()
                    .hover_group("usage-daily")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(dp(7.))
                    .children(d.days.iter().enumerate().map(|(i, (day, n))| {
                        let title = SharedString::from(format!("{day} · {n}"));
                        let last = i + 1 == d.days.len();
                        col()
                            .id(("usage-bar", i))
                            .flex_1()
                            .h_full()
                            .justify_end()
                            .items_center()
                            .gap(dp(5.))
                            .when(show_counts, |d| {
                                d.child(
                                    row()
                                        .h(dp(16.))
                                        .flex_shrink_0()
                                        .justify_center()
                                        .child(p.numeric(n.to_string(), 11., p.muted)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .w_full()
                                    .min_h_0()
                                    .items_end()
                                    .child(
                                        div()
                                            .rounded(dp(4.))
                                            .bg(if *n == 0 {
                                                p.line
                                            } else if last {
                                                p.blue
                                            } else {
                                                p.idle
                                            })
                                            .w_full()
                                            .min_h(dp(3.))
                                            .h(relative(*n as f32 / peak.max(1) as f32 * 0.85)),
                                    ),
                            )
                            .hover_label_in("usage-daily", Placement::Top, title)
                    }))
                    .into_any_element()
            })
            .child(
                row().h(dp(16.)).flex_shrink_0().justify_between().children(
                    d.days
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| {
                            (loaded_days == 7 && d.days.len() <= 7) || matches!(i, 0 | 14 | 29)
                        })
                        .map(|(_, (day, _))| {
                            p.numeric(day.strftime("%m/%d").to_string(), 11., p.muted)
                        }),
                ),
            );
        page.child(content.child(chart))
    }
    fn cache_coverage_label(&self, metrics: &UsageMetrics) -> String {
        self.lang
            .fmt(
                "usage.cacheCoverage",
                &[
                    ("covered", metrics.comparable_calls.to_string()),
                    ("eligible", metrics.eligible_calls.to_string()),
                ],
            )
            .to_string()
    }

    fn service_report(&self, summary: &UsageSummary, compact: bool) -> Div {
        let d = &self.usage.data;
        let p = self.p;
        let mut models = summary.by_model.iter().collect::<Vec<_>>();
        models.sort_by_key(|(_, t)| {
            std::cmp::Reverse((t.comparable_calls, t.eligible_calls, t.calls))
        });
        let mut calls = d.calls.iter().collect::<Vec<_>>();
        calls.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let total = d.calls.values().sum::<usize>();
        let panel = |key: &'static str| {
            p.card()
                .flex_1()
                .gap(dp(14.))
                .child(label(self.t(key), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
        };
        let has_models = !models.is_empty();
        let left = panel("ledger.cache")
            .child(
                col()
                    .id("models")
                    .flex_1()
                    .overflow_y_scroll()
                    .gap(dp(10.))
                    .when(!has_models, |d| {
                        d.child(
                            self.empty_state(
                                "usage-cache-empty",
                                EmptySize::Card,
                                EmptyKind::FirstUse,
                                self.t("emptyStates.firstUse.usageCacheTitle"),
                            )
                            .icon("chart-bar"),
                        )
                    })
                    .children(models.into_iter().map(|(key, t)| {
                        let tags = cache_status_tags(t.cache_status());
                        let coverage = self.cache_coverage_label(t);
                        let rate_color =
                            if matches!(t.cache_status(), CacheCoverageStatus::Hits { .. }) {
                                p.green
                            } else {
                                p.ink
                            };
                        let reads =
                            format_reported_metric(t.cached_input_tokens, t.cache_read_reported_calls);
                        let writes = format_reported_metric(
                            t.cache_write_input_tokens,
                            t.cache_write_reported_calls,
                        );
                        col()
                            .gap(dp(6.))
                            .p(dp(12.))
                            .rounded(radius::inner(radius::CARD, 16.))
                            .bg(p.bg)
                            .flex_shrink_0()
                            .child(
                                row()
                                    .flex_wrap()
                                    .justify_between()
                                    .gap(dp(6.))
                                    .child(
                                        paragraph(
                                            if key.is_empty() {
                                                self.t("ledger.unknown")
                                            } else {
                                                key.clone().into()
                                            },
                                            13.,
                                            p.text,
                                        )
                                        .flex_1(),
                                    )
                                    .children(tags.into_iter().map(|(tag_key, tone)| {
                                        let (bg, fg) = cache_tag_colors(p, tone);
                                        p.badge(self.t(tag_key)).bg(bg).text_color(fg)
                                    })),
                            )
                            .child(
                                row()
                                    .flex_wrap()
                                    .justify_between()
                                    .gap(dp(8.))
                                    .child(
                                        p.numeric(format_hit_rate(t), 17., rate_color)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .when_some(
                                        format_cache_rate_detail(t, &coverage),
                                        |r, detail| {
                                            r.child(
                                                p.tabular(paragraph(detail, 12., p.muted).w_auto())
                                                    .font_family(p.fonts.numbers),
                                            )
                                        },
                                    ),
                            )
                            .when(t.eligible_calls > 0, |card| {
                                card.child(
                                    row()
                                        .flex_wrap()
                                        .gap(dp(12.))
                                        .child(p.numeric(
                                            format!("{}: {reads}", self.t("ledger.reads")),
                                            11.5,
                                            p.muted,
                                        ))
                                        .child(p.numeric(
                                            format!("{}: {writes}", self.t("ledger.writes")),
                                            11.5,
                                            p.muted,
                                        )),
                                )
                            })
                    })),
            )
            .when(has_models, |panel| {
                panel.child(paragraph(
                    self.t("usage.cacheDenominatorNote"),
                    11.5,
                    p.muted,
                ))
            });
        let right = panel("ledger.calls").child(
            col()
                .id("calls")
                .flex_1()
                .overflow_y_scroll()
                .gap(dp(8.))
                .when(calls.is_empty(), |d| {
                    d.child(
                        self.empty_state(
                            "usage-calls-empty",
                            EmptySize::Card,
                            EmptyKind::FirstUse,
                            self.t("emptyStates.firstUse.usageServicesTitle"),
                        )
                        .icon("layers"),
                    )
                })
                .children(calls.into_iter().map(|((stage, model), n)| {
                    col()
                        .gap(dp(8.))
                        .p(dp(12.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.bg)
                        .flex_shrink_0()
                        .child(
                            row()
                                .flex_wrap()
                                .justify_between()
                                .gap(dp(6.))
                                .child(p.badge(self.t(stage)).bg(p.subtle))
                                .child(p.numeric(n.to_string(), 13., p.ink)),
                        )
                        .child(paragraph(model.clone(), 13., p.text))
                        .child(
                            div().h(dp(5.)).w_full().rounded_full().bg(p.line).child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(p.blue)
                                    .w(relative(*n as f32 / total.max(1) as f32)),
                            ),
                        )
                })),
        );
        if compact {
            col().gap(dp(12.))
        } else {
            div().flex().flex_row().gap(dp(16.))
        }
        .min_h_0()
        .flex_1()
        .child(left)
        .child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CACHE_EMPTY_NOTE_KEY, CacheTagTone, Date, METRIC_CARD_MIN_H_DP, METRIC_GRID_GAP_DP,
        build_usage_days, cache_status_tags, format_cache_rate_detail, format_covered_tokens,
        format_hit_rate, format_reported_metric, format_sample_ratio, usage_day_index,
        usage_metric_card_shell, usage_stretched_row,
    };
    use crate::{
        locale::{LANGUAGES, Language},
        widgets::Palette,
    };
    use gpui::{AlignItems, DefiniteLength, Display, FlexDirection, Length, Styled, px};
    use openless_core::usage_ledger::{
        CacheCoverageStatus, CacheInputAccounting, ServiceKind, ServiceOutcome, ServicePurpose,
        UsageFilter, UsageMetrics, UsageRecord, aggregate_usage,
    };

    fn sample_record(purpose: ServicePurpose, kind: ServiceKind) -> UsageRecord {
        UsageRecord {
            id: uuid::Uuid::new_v4(),
            occurred_at_ms: 1_800_000_000_000,
            kind,
            purpose,
            outcome: ServiceOutcome::Succeeded,
            provider: Some("openai".into()),
            service: Some("openai".into()),
            protocol: Some("chat_completions".into()),
            input_accounting: Some(CacheInputAccounting::Inclusive),
            channel: Some("main".into()),
            model: Some("gpt-5.4".into()),
            audio_ms: None,
            input_tokens: Some(1_000),
            output_tokens: Some(100),
            cached_input_tokens: Some(800),
            cache_write_input_tokens: None,
            reasoning_tokens: None,
            synthesized_characters: None,
        }
    }

    #[test]
    fn usage_days_cross_leap_day_and_index_safely_across_boundaries() {
        let today = Date::new(2024, 3, 3).unwrap();
        let days = build_usage_days(today, 7);
        assert_eq!(days.len(), 7);
        assert_eq!(days.first().unwrap().0, Date::new(2024, 2, 26).unwrap());
        assert_eq!(days.last().unwrap().0, today);
        assert!(
            days.iter()
                .any(|(d, _)| *d == Date::new(2024, 2, 29).unwrap())
        );

        assert_eq!(usage_day_index(today, today, 0), None);
        assert_eq!(usage_day_index(today, today, 7), Some(6));
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 29).unwrap(), 7),
            Some(3)
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 26).unwrap(), 7),
            Some(0)
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 25).unwrap(), 7),
            None
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 3, 4).unwrap(), 7),
            None
        );

        let dst_next = Date::new(2024, 3, 11).unwrap();
        let dst_day = Date::new(2024, 3, 10).unwrap();
        assert_eq!(usage_day_index(dst_next, dst_day, 7), Some(5));
    }

    #[test]
    fn all_eight_locales_provide_prompt_cache_status_and_filter_strings() {
        let keys = [
            "usage.filterAll",
            "usage.cacheStatusNoEligible",
            "usage.cacheStatusUnreported",
            "usage.cacheStatusWriteOnly",
            "usage.cacheStatusUncomparable",
            "usage.cacheStatusZeroHits",
            "usage.cacheStatusPartial",
            "usage.cacheStatusWithWrites",
            "usage.cacheCoverage",
            "usage.cacheDenominatorNote",
            CACHE_EMPTY_NOTE_KEY,
        ];
        for (code, _) in LANGUAGES {
            let lang = Language::new(code);
            for key in keys {
                let text = lang
                    .find(key)
                    .unwrap_or_else(|| panic!("missing locale key {key} for {code}"));
                assert!(
                    !text.trim().is_empty(),
                    "empty locale key {key} for {code}"
                );
            }
            let rendered = lang.fmt(
                "usage.cacheCoverage",
                &[("covered", "3".into()), ("eligible", "5".into())],
            );
            assert!(rendered.contains('3') && rendered.contains('5'), "{code}: {rendered}");
        }
    }

    #[test]
    fn cache_status_formatting_distinguishes_states_and_legacy_records() {
        assert_eq!(
            cache_status_tags(CacheCoverageStatus::NoEligibleCalls),
            vec![("usage.cacheStatusNoEligible", CacheTagTone::Muted)]
        );
        assert_eq!(
            cache_status_tags(CacheCoverageStatus::Unreported),
            vec![("usage.cacheStatusUnreported", CacheTagTone::Muted)]
        );
        assert_eq!(
            cache_status_tags(CacheCoverageStatus::WriteOnly),
            vec![("usage.cacheStatusWriteOnly", CacheTagTone::Accent)]
        );
        assert_eq!(
            cache_status_tags(CacheCoverageStatus::Uncomparable),
            vec![("usage.cacheStatusUncomparable", CacheTagTone::Neutral)]
        );
        assert_eq!(
            cache_status_tags(CacheCoverageStatus::ZeroHits {
                partial: true,
                has_writes: true,
            }),
            vec![
                ("usage.cacheStatusZeroHits", CacheTagTone::Neutral),
                ("usage.cacheStatusWithWrites", CacheTagTone::Accent),
                ("usage.cacheStatusPartial", CacheTagTone::Muted),
            ]
        );
        assert!(
            cache_status_tags(CacheCoverageStatus::Hits {
                partial: false,
                has_writes: false,
            })
            .is_empty()
        );

        let mut sparse = sample_record(ServicePurpose::DictationPostprocess, ServiceKind::Llm);
        sparse.input_tokens = Some(10_000);
        sparse.cached_input_tokens = Some(1);
        let low = aggregate_usage(&[sparse], &UsageFilter::default());
        assert_eq!(format_hit_rate(&low.totals), "<0.1%");
        let mut legacy = sample_record(ServicePurpose::DictationPostprocess, ServiceKind::Llm);
        legacy.input_accounting = None;
        let legacy_summary = aggregate_usage(&[legacy], &UsageFilter::default());
        assert_eq!(format_hit_rate(&legacy_summary.totals), "—");
        assert_eq!(format_covered_tokens(&legacy_summary.totals), None);
        assert_eq!(
            legacy_summary.totals.cache_status(),
            CacheCoverageStatus::Uncomparable
        );

        let hit = sample_record(ServicePurpose::DictationPostprocess, ServiceKind::Llm);
        let mut zero = sample_record(ServicePurpose::Question, ServiceKind::Llm);
        zero.cached_input_tokens = Some(0);
        let summary = aggregate_usage(
            &[hit, zero],
            &UsageFilter {
                purpose: Some(ServicePurpose::Question),
                ..UsageFilter::default()
            },
        );
        assert_eq!(format_hit_rate(&summary.totals), "0.0%");
        assert_eq!(
            format_covered_tokens(&summary.totals).as_deref(),
            Some("0 / 1K")
        );
        assert_eq!(format_reported_metric(0, 0), "—");
        assert_eq!(format_reported_metric(0, 1), "0");
    }

    #[test]
    fn cache_display_avoids_zero_over_zero_when_empty_and_preserves_coverage_with_data() {
        // Empty ledger: dashes only, no 0/0 badges or subtitles.
        let empty = UsageMetrics::default();
        assert_eq!(format_hit_rate(&empty), "—");
        assert_eq!(
            format_reported_metric(empty.cached_input_tokens, empty.cache_read_reported_calls),
            "—"
        );
        assert_eq!(
            format_reported_metric(
                empty.cache_write_input_tokens,
                empty.cache_write_reported_calls
            ),
            "—"
        );
        assert_eq!(
            format_sample_ratio(empty.comparable_calls, empty.eligible_calls),
            None
        );
        assert_eq!(
            format_sample_ratio(empty.cache_read_reported_calls, empty.eligible_calls),
            None
        );
        assert_eq!(
            format_sample_ratio(empty.cache_write_reported_calls, empty.eligible_calls),
            None
        );
        assert_eq!(format_cache_rate_detail(&empty, "0/0 covered"), None);
        assert_eq!(
            cache_status_tags(empty.cache_status()),
            vec![("usage.cacheStatusNoEligible", CacheTagTone::Muted)]
        );

        // Non-eligible calls only (e.g. ASR): records exist, eligible_calls stays 0.
        let mut asr = sample_record(ServicePurpose::Dictation, ServiceKind::Asr);
        asr.input_tokens = None;
        asr.output_tokens = None;
        asr.cached_input_tokens = None;
        let asr_only = aggregate_usage(&[asr], &UsageFilter::default());
        assert_eq!(asr_only.totals.calls, 1);
        assert_eq!(asr_only.totals.eligible_calls, 0);
        assert_eq!(format_sample_ratio(0, asr_only.totals.eligible_calls), None);
        assert_eq!(
            format_cache_rate_detail(&asr_only.totals, "0/0 covered"),
            None
        );

        // Eligible call without cache fields: real denominator (0/1) stays visible.
        let mut unreported = sample_record(ServicePurpose::Question, ServiceKind::Llm);
        unreported.cached_input_tokens = None;
        let unreported_summary = aggregate_usage(&[unreported], &UsageFilter::default());
        assert_eq!(unreported_summary.totals.eligible_calls, 1);
        assert_eq!(
            format_sample_ratio(
                unreported_summary.totals.cache_read_reported_calls,
                unreported_summary.totals.eligible_calls
            )
            .as_deref(),
            Some("0/1")
        );
        assert_eq!(
            format_cache_rate_detail(&unreported_summary.totals, "0/1 covered").as_deref(),
            Some("0/1 covered")
        );
        assert_eq!(format_hit_rate(&unreported_summary.totals), "—");

        // Populated partial coverage with writes: ratios, tokens, and hit rate stay intact.
        let hit = sample_record(ServicePurpose::DictationPostprocess, ServiceKind::Llm);
        let mut write_only = sample_record(ServicePurpose::DictationPostprocess, ServiceKind::Llm);
        write_only.cached_input_tokens = None;
        write_only.cache_write_input_tokens = Some(250);
        let populated = aggregate_usage(&[hit, write_only], &UsageFilter::default());
        assert_eq!(populated.totals.eligible_calls, 2);
        assert_eq!(format_hit_rate(&populated.totals), "80.0%");
        assert_eq!(
            format_sample_ratio(
                populated.totals.comparable_calls,
                populated.totals.eligible_calls
            )
            .as_deref(),
            Some("1/2")
        );
        assert_eq!(
            format_sample_ratio(
                populated.totals.cache_read_reported_calls,
                populated.totals.eligible_calls
            )
            .as_deref(),
            Some("1/2")
        );
        assert_eq!(
            format_sample_ratio(
                populated.totals.cache_write_reported_calls,
                populated.totals.eligible_calls
            )
            .as_deref(),
            Some("1/2")
        );
        assert_eq!(
            format_cache_rate_detail(&populated.totals, "1/2 covered").as_deref(),
            Some("800 / 1K · 1/2 covered")
        );
    }

    #[test]
    fn metric_card_uses_stretch_row_and_content_height_without_h_full() {
        let mut row_el = usage_stretched_row(METRIC_GRID_GAP_DP);
        let row_style = row_el.style();
        assert_eq!(row_style.display, Some(Display::Flex));
        assert_eq!(row_style.flex_direction, Some(FlexDirection::Row));
        assert_eq!(row_style.align_items, Some(AlignItems::Stretch));

        let mut card_el = usage_metric_card_shell(Palette::new(false));
        let card_style = card_el.style();
        assert!(
            card_style.size.height.is_none(),
            "metric card must not set h_full() inside multi-row summary layout"
        );
        assert_eq!(card_style.flex_grow, Some(1.));
        let min_h_matches = match card_style.min_size.height {
            Some(Length::Definite(DefiniteLength::Absolute(len))) => {
                len.to_pixels(px(16.)) == px(METRIC_CARD_MIN_H_DP)
            }
            _ => false,
        };
        assert!(
            min_h_matches,
            "metric card min height must match skeleton height ({METRIC_CARD_MIN_H_DP}dp)"
        );
        let min_w_is_zero = match card_style.min_size.width {
            Some(Length::Definite(DefiniteLength::Absolute(len))) => {
                len.to_pixels(px(16.)) == px(0.)
            }
            Some(Length::Definite(DefiniteLength::Fraction(f))) => f == 0.,
            _ => false,
        };
        assert!(min_w_is_zero, "metric card must allow shrinking to 0");
    }
}
