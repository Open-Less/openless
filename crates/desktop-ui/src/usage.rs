use crate::{
    access::{Choice, Menu, MenuTrigger},
    locale::Language,
    overview::{format_compact_count, local_time},
    shell::{SIDEBAR_WIDTH_DP, Workspace},
    ui::{OdometerNumber, OverlayScroll, SemanticText, space, type_size},
    widgets::*,
};
use gpui::{prelude::*, *};
use jiff::{Span, Timestamp, ZonedDateTime, civil::Date};
use openless_core::{
    HistorySource,
    usage_ledger::{
        CacheCoverageStatus, ServiceKind, ServicePurpose, UsageFilter, UsageMetrics, UsageRecord,
        UsageSummary, aggregate_usage, usage_model_key,
    },
};
use std::{collections::BTreeMap, rc::Rc};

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

const CONTROL_H: f32 = 34.;
const KPI_H: f32 = 72.;
const KPI_GAP: f32 = space::ITEM;
const PANEL_GAP: f32 = space::CONTROL;
const CHART_STACK_H: f32 = 252.;
const CACHE_EMPTY_NOTE_KEY: &str = "desktop.usageCacheEmptyNote";

#[derive(Clone, Copy, Debug)]
struct UsageLayout {
    width: f32,
    stacked: bool,
    dense: bool,
}

impl UsageLayout {
    fn new(window: Size<f32>, scale: f32, force_stack: bool) -> Self {
        // Workspace.size is in scaled design points. Breakpoints refer to the
        // whole window, including the fixed sidebar and both content insets.
        let width = window.width - SIDEBAR_WIDTH_DP - space::SECTION * 2.;
        let stacked = force_stack
            || window.width * scale < 880.
            || window.height * scale < 640.
            || width < 520.
            || window.height < 570.;
        Self {
            width,
            stacked,
            dense: !stacked && (window.height < 650. || width < 616.),
        }
    }

    fn columns(self, count: usize) -> usize {
        if self.width >= 860. {
            count
        } else if self.width >= 520. {
            count.div_ceil(2)
        } else if self.width >= 300. {
            2
        } else {
            1
        }
    }

    fn cache_width(self) -> f32 {
        if self.stacked {
            self.width
        } else {
            ((self.width - PANEL_GAP) * 0.4).max(244.)
        }
    }

    fn chart_width(self) -> f32 {
        if self.stacked {
            self.width
        } else {
            self.width - PANEL_GAP - self.cache_width()
        }
    }

    fn split(self, chart: Div, cache: Div) -> Div {
        if self.stacked {
            col()
                .w_full()
                .gap(dp(PANEL_GAP))
                .flex_none()
                .child(chart.w_full().h(dp(CHART_STACK_H)).flex_none())
                .child(cache.w_full().flex_none())
        } else {
            usage_stretched_row(PANEL_GAP)
                .flex_1()
                .min_h_0()
                .child(chart.flex_1().min_h_0())
                .child(cache.w(dp(self.cache_width())).flex_none().min_h_0())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheTagTone {
    Accent,
    Neutral,
    Muted,
}

fn recording_duration(ms: u64, l: Language) -> SharedString {
    if ms >= 3_600_000 {
        let seconds = ms / 1_000;
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
        .into()
    } else {
        l.duration(ms)
    }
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
    metrics.hit_rate_percent().map_or_else(
        || "—".into(),
        |rate| {
            if rate > 0.0 && rate < 0.1 {
                "<0.1%".into()
            } else if rate >= 99.95
                && metrics.comparable_cached_tokens < metrics.comparable_input_tokens
            {
                ">99.9%".into()
            } else {
                format!("{rate:.1}%")
            }
        },
    )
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

#[derive(Clone, Debug, PartialEq)]
struct Stat {
    display: SharedString,
    exact: SharedString,
}

impl Stat {
    fn new(display: impl Into<SharedString>, exact: impl Into<SharedString>) -> Self {
        Self {
            display: display.into(),
            exact: exact.into(),
        }
    }

    fn reported(total: u128, calls: usize) -> Self {
        let display = format_reported_metric(total, calls);
        let exact = if calls == 0 {
            "—".to_owned()
        } else {
            total.to_string()
        };
        Self::new(display, exact)
    }

    fn count(n: usize) -> Self {
        Self::reported(n as u128, 1)
    }

    fn rate(data: &UsageMetrics) -> Self {
        let exact = data.hit_rate_percent().map_or_else(
            || "—".into(),
            |rate| {
                format!(
                    "{rate}% · {} / {}",
                    data.comparable_cached_tokens, data.comparable_input_tokens
                )
            },
        );
        Self::new(format_hit_rate(data), exact)
    }

    fn number(
        self,
        id: impl Into<ElementId>,
        p: Palette,
        size: f32,
        color: Hsla,
    ) -> OdometerNumber {
        OdometerNumber::new(id, p, self.display, size, color)
            .font_weight(FontWeight::SEMIBOLD)
            .exact(self.exact)
    }
}

fn usage_metric_card_shell(p: Palette) -> Div {
    p.card()
        .flex_1()
        .min_w_0()
        .h(dp(KPI_H))
        .py(dp(8.))
        .px(dp(12.))
        .justify_between()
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
                tags.push(("usage.cacheStatusWithWrites", CacheTagTone::Neutral));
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
                tags.push(("usage.cacheStatusWithWrites", CacheTagTone::Neutral));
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
        CacheTagTone::Neutral => (p.ink.opacity(0.06), p.secondary),
        CacheTagTone::Muted => (p.surface, p.muted),
    }
}

#[derive(Default)]
struct Report {
    missed: u64,
    all: UsageSlice,
    by_purpose: BTreeMap<ServicePurpose, UsageSlice>,
}

#[derive(Default)]
struct UsageSlice {
    summary: UsageSummary,
    stages: [usize; 3],
    duration: Option<u64>,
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

fn first_day_ms(now: &ZonedDateTime, period: usize) -> anyhow::Result<i64> {
    let offset = i64::try_from(period.saturating_sub(1))?;
    Ok(now
        .date()
        .checked_sub(Span::new().days(offset))?
        .to_zoned_datetime(now.time_zone().clone())?
        .timestamp()
        .as_millisecond())
}

impl UsageSlice {
    fn stage(&mut self, index: usize, name: &'static str, service: String) {
        self.stages[index] += 1;
        *self.calls.entry((name, service)).or_default() += 1;
    }

    fn add_day(&mut self, today: Date, date: Date) {
        if let Some(slot) = usage_day_index(today, date, self.days.len()) {
            self.days[slot].1 += 1;
        }
    }
}

impl Report {
    fn load(core: &openless_core::OpenLessBackend, period: usize) -> anyhow::Result<Self> {
        let now = ZonedDateTime::now();
        let to = now.timestamp().as_millisecond();
        let from = first_day_ms(&now, period)?;
        let mut data = Report::default();
        data.all.duration = Some(0);
        data.all.days = build_usage_days(now.date(), period);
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
            data.all.add_day(now.date(), date.date());
            data.all.duration = data
                .all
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
                    data.all.stage(index, name, key);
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
            let records = records
                .into_iter()
                .filter(|r| (from..=to).contains(&r.occurred_at_ms))
                .collect::<Vec<_>>();
            data.add_ledger(&now, records);
        }
        Ok(data)
    }

    // Keep the unfiltered local voice history intact, including after clearing
    // the ledger. Only ledger records carry an explicit service purpose.
    // Prepare each slice on the worker, never during an animation frame.
    fn add_ledger(&mut self, now: &ZonedDateTime, records: Vec<UsageRecord>) {
        self.all.summary = aggregate_usage(&records, &UsageFilter::default());
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for record in records {
            groups.entry(record.purpose).or_default().push(record);
        }
        for (purpose, records) in groups {
            let mut slice = UsageSlice {
                summary: aggregate_usage(&records, &UsageFilter::default()),
                days: build_usage_days(now.date(), self.all.days.len()),
                ..Default::default()
            };
            let mut audio = records
                .iter()
                .filter(|r| matches!(r.kind, ServiceKind::Asr | ServiceKind::Multimodal))
                .peekable();
            if audio.peek().is_some() {
                slice.duration =
                    audio.try_fold(0u64, |sum, r| Some(sum.saturating_add(r.audio_ms?)));
            }
            for record in &records {
                if let Ok(timestamp) = Timestamp::from_millisecond(record.occurred_at_ms) {
                    slice.add_day(
                        now.date(),
                        timestamp.to_zoned_datetime(now.time_zone().clone()).date(),
                    );
                }
                let key = usage_model_key(record);
                match record.kind {
                    ServiceKind::Asr => slice.stage(0, "overview.asrKind", key),
                    ServiceKind::Llm => slice.stage(1, "overview.llmKind", key),
                    ServiceKind::Multimodal => slice.stage(2, "overview.omniKind", key),
                    ServiceKind::Tts => *slice.calls.entry(("ledger.tts", key)).or_default() += 1,
                }
            }
            self.by_purpose.insert(purpose, slice);
        }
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

    fn clear_usage(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let label = self.t("usage.clear");
        self.destructive(
            label.clone(),
            self.t("usage.clearScope"),
            label,
            w,
            cx,
            |s, _, cx| {
                let core = s.desktop.core.clone();
                let unavailable = s.t("desktop.usageLedgerUnavailable").to_string();
                s.save_dialog(
                    cx,
                    async move {
                        let recorder = core
                            .services()
                            .usage_recorder
                            .clone()
                            .ok_or_else(|| anyhow::anyhow!("{unavailable}"))?;
                        Ok(tokio::task::spawn_blocking(move || recorder.clear()).await??)
                    },
                    |s, _, cx| {
                        s.usage.purpose_filter = None;
                        s.read_usage(cx);
                        s.toast(s.t("usage.cleared"), false, cx);
                    },
                );
            },
        );
    }
}

fn track_width(widths: &[f32], inset: f32) -> f32 {
    let n = widths.len() as f32;
    widths.iter().map(|v| v.ceil()).sum::<f32>() + 2. * inset * n + (n + 1.) * space::INSET
}

fn use_segments(widths: &[f32], available: f32, inset: f32) -> bool {
    (2..=4).contains(&widths.len())
        && widths.iter().all(|w| *w <= 96.)
        && track_width(widths, inset) + space::INSET <= available
}

#[derive(IntoElement)]
struct UsageBar {
    ws: Entity<Workspace>,
    width: f32,
}

impl RenderOnce for UsageBar {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let ws = &self.ws;
        let s = ws.read(cx);
        let p = s.p;
        let u = &s.usage;
        let tabs = ["nav.overview", "ledger.purpose", "ledger.services"].map(|key| s.t(key));
        let periods =
            ["overview.period.last7Days", "overview.period.last30Days"].map(|key| s.t(key));
        let measure = |text: &SharedString| {
            p.text_width(w, text.clone(), type_size::SMALL, FontWeight::MEDIUM)
        };
        let tabs_w = tabs.each_ref().map(measure);
        let periods_w = periods.each_ref().map(measure);
        let left_width =
            |pad| track_width(&tabs_w, pad) + track_width(&periods_w, pad) + 2. * space::ITEM;
        // Tabular digits and device-pixel snapping can add a few pixels to a
        // measured run. Reserve that slack before deciding to show a selector.
        let room = |pad| self.width - left_width(pad) - space::ITEM;
        let pad = [12., 8., 6., 4.]
            .into_iter()
            .find(|pad| room(*pad) >= 100.)
            .unwrap_or(if self.width < 520. { 4. } else { 2. });
        let free = room(pad);
        let nav =
            row()
                .flex_none()
                .gap(dp(space::INSET))
                .children(tabs.into_iter().enumerate().map(|(i, text)| {
                    let active = u.tab == i;
                    p.control(("usage-tab", i))
                        .tab(text.clone(), active)
                        .h(dp(CONTROL_H))
                        .px(dp(pad))
                        .rounded(radius::micro())
                        .text_size(dp(type_size::SMALL))
                        .text_color(if active { p.ink } else { p.secondary })
                        .border_b_2()
                        .border_color(if active { p.blue } else { transparent_black() })
                        .child(text)
                        .on_press(Workspace::ws_click(ws, move |s, _, cx| {
                            s.usage.tab = i;
                            cx.notify();
                        }))
                }));
        let range = p.segments();
        let range = range
            .track()
            .children([7usize, 30].into_iter().zip(periods).map(|(days, text)| {
                p.tabular(range.item(("usage-days", days), text, u.days == days))
                    .px(dp(pad))
                    .on_press(Workspace::ws_click(ws, move |s, _, cx| {
                        if s.usage.days != days {
                            s.usage.days = days;
                            s.read_usage(cx);
                            cx.notify();
                        }
                    }))
            }));
        let mut options = vec![None];
        options.extend(
            u.data
                .all
                .summary
                .available_purposes
                .iter()
                .copied()
                .map(Some),
        );
        if u.purpose_filter.is_some() && !options.contains(&u.purpose_filter) {
            options.push(u.purpose_filter);
        }
        let names: Vec<_> = options
            .iter()
            .map(|target| s.t(target.map_or("usage.filterAll", purpose)))
            .collect();
        let widths: Vec<_> = names.iter().map(measure).collect();
        let filter =
            if use_segments(&widths, free, pad) {
                let group = p.segments();
                group
                    .track()
                    .children(options.into_iter().zip(names).enumerate().map(
                        |(i, (target, name))| {
                            group
                                .item(("usage-filter", i), name, u.purpose_filter == target)
                                .px(dp(pad))
                                .on_press(Workspace::ws_click(ws, move |s, _, cx| {
                                    s.usage.purpose_filter = target;
                                    cx.notify();
                                }))
                        },
                    ))
                    .into_any_element()
            } else if names.len() > 1 {
                let max = if free >= 72. { free } else { self.width };
                let width = (widths.into_iter().fold(0., f32::max) + 48.)
                    .clamp(100., 200.)
                    .min(max);
                let selected = options
                    .iter()
                    .position(|v| *v == u.purpose_filter)
                    .unwrap_or(0);
                let label = names[selected].clone();
                let view = ws.downgrade();
                Menu {
                    id: "usage-purpose".into(),
                    name: format!("{} · {label}", s.t("ledger.purpose")).into(),
                    palette: p,
                    trigger: MenuTrigger::Custom(Box::new(move |open| {
                        p.control("usage-purpose-trigger")
                            .h(dp(CONTROL_H))
                            .w(dp(width))
                            .px(dp(space::CONTROL))
                            .rounded(radius::md())
                            .bg(p.ink.opacity(if p.dark { 0.075 } else { 0.055 }))
                            .when(open, |d| d.bg(p.hover))
                            .child(
                                p.truncated(label, type_size::SMALL, FontWeight::MEDIUM, p.ink)
                                    .flex_1(),
                            )
                            .child(crate::motion::chevron(
                                "usage-filter-arrow",
                                "chevDown",
                                12.,
                                p.secondary,
                                open,
                                0.5,
                            ))
                    })),
                    anchor: Menu::DEFAULT_ANCHOR,
                    search_placeholder: s.t("vocab.searchPlaceholder"),
                    empty_label: s.t("emptyStates.noOptionsAvailable"),
                    empty_query_label: s.t("emptyStates.noResults.optionsQuery"),
                    choices: names
                        .into_iter()
                        .enumerate()
                        .map(|(i, title)| Choice {
                            title,
                            checked: Some(i == selected),
                            disabled: false,
                            icon: None,
                            search_text: None,
                            divider: false,
                            danger: false,
                        })
                        .collect(),
                    select: Rc::new(move |i, _, cx| {
                        if let Some(&target) = options.get(i) {
                            let _ = view.update(cx, |s, cx| {
                                s.usage.purpose_filter = target;
                                cx.notify();
                            });
                        }
                    }),
                }
                .into_any_element()
            } else {
                div().into_any_element()
            };
        let filters = row()
            .flex_wrap()
            .flex_grow()
            .justify_end()
            .gap(dp(space::ITEM))
            .child(range)
            .child(filter);
        row()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap(dp(space::GROUP))
            .child(nav)
            .child(filters)
    }
}

impl Workspace {
    pub fn usage_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let u = &self.usage;
        let layout = UsageLayout::new(
            self.size,
            crate::window_manager::parse_ui_scale(&self.scale),
            self.prefs.stacked_row_layout,
        );
        let empty;
        let data = match u.purpose_filter {
            None => &u.data.all,
            Some(target) => match u.data.by_purpose.get(&target) {
                Some(slice) => slice,
                None => {
                    // Keep the active filter available even when the shorter range is empty.
                    empty = UsageSlice {
                        days: u.data.all.days.iter().map(|(day, _)| (*day, 0)).collect(),
                        ..Default::default()
                    };
                    &empty
                }
            },
        };
        let title = p
            .header(self.t("shell.footer.usage"))
            .when(u.tab == 1, |r| {
                let hint = self.t("usage.clear");
                let button = if layout.width < 460. || u.data.missed != 0 {
                    p.control("usage-clear")
                        .named(hint.clone())
                        .size(dp(33.))
                        .child(icon("trash", 15., p.red))
                        .hover_label(hint)
                } else {
                    p.button("usage-clear", hint)
                        .text_size(dp(type_size::SMALL))
                        .text_color(p.red)
                };
                r.child(button.on_press(self.click(cx, Self::clear_usage)))
            })
            .when(u.data.missed != 0, |r| {
                r.flex_wrap().child(p.numeric(
                    self.lang.count("ledger.incidents", u.data.missed),
                    12.,
                    p.red,
                ))
            });
        let header = col()
            .w_full()
            .gap(dp(space::CONTROL))
            .flex_none()
            .child(title)
            .child(UsageBar {
                ws: cx.entity(),
                width: layout.width,
            });
        let waiting = u.loading && u.data.all.days.is_empty();
        let body = if let Some(error) = &u.error {
            col().child(self.empty_failed(
                "usage-failed",
                EmptySize::Page,
                ErrorScope::Usage,
                error,
                u.loading,
                self.click(cx, |s, _, cx| s.read_usage(cx)),
            ))
        } else if u.tab == 0 {
            self.usage_dashboard(layout, data, waiting)
        } else if waiting {
            let rows = crate::skeleton::fill_rows((self.size.height - 172.).max(200.), 112., 3, 8);
            p.card()
                .overflow_hidden()
                .child(crate::skeleton::list_rows_sized(
                    "usage-tab-skel",
                    p,
                    rows,
                    112.,
                    0.,
                    false,
                ))
        } else if u.tab == 1 {
            let content = self.purpose_report(&data.summary, layout);
            if layout.stacked {
                content
            } else {
                col().child(OverlayScroll::new("usage-purposes", p, content))
            }
        } else {
            self.service_report(data, layout)
        };
        let page = col().w_full().gap(dp(space::CONTROL)).child(header);
        if layout.stacked {
            col().size_full().child(OverlayScroll::new(
                ("usage-stacked", u.tab),
                p,
                page.pr(dp(space::SECTION)).child(body.flex_none()),
            ))
        } else {
            page.h_full()
                .pr(dp(space::SECTION))
                .child(body.flex_1().min_h_0())
        }
    }

    fn usage_dashboard(&self, layout: UsageLayout, data: &UsageSlice, waiting: bool) -> Div {
        let p = self.p;
        let t = &data.summary.totals;
        let duration = data.duration.map_or_else(
            || Stat::new("—", "—"),
            |ms| Stat::new(recording_duration(ms, self.lang), format!("{ms} ms")),
        );
        let mut metrics = vec![
            ("ledger.asr", "mic", Stat::count(data.stages[0])),
            ("ledger.llm", "sparkle", Stat::count(data.stages[1])),
            ("ledger.omni", "layout", Stat::count(data.stages[2])),
        ];
        if self.usage.data.all.summary.totals.tts_reported_calls != 0 {
            let mut tts = Stat::reported(t.synthesized_characters, t.tts_reported_calls);
            if t.tts_reported_calls > 0 {
                tts.exact = self.lang.count("ledger.ttsUnit", t.synthesized_characters);
            }
            metrics.push(("ledger.tts", "play", tts));
        }
        metrics.extend([
            (
                "ledger.input",
                "download",
                Stat::reported(t.input_tokens, t.input_reported_calls),
            ),
            (
                "ledger.output",
                "upload",
                Stat::reported(t.output_tokens, t.output_reported_calls),
            ),
            ("ledger.duration", "clock", duration),
        ]);
        let columns = layout.columns(metrics.len());
        let grid =
            col()
                .w_full()
                .gap(dp(KPI_GAP))
                .flex_none()
                .children(metrics.chunks(columns).map(|chunk| {
                    let tile_width = (layout.width + KPI_GAP) / chunk.len() as f32 - KPI_GAP;
                    usage_stretched_row(KPI_GAP)
                        .flex_none()
                        .children(chunk.iter().map(|(key, glyph, value)| {
                            let tile = usage_metric_card_shell(p);
                            if waiting {
                                return tile
                                    .justify_center()
                                    .gap(dp(10.))
                                    .child(skeleton_line(p, 0.68, 10.))
                                    .child(skeleton_line(p, 0.42, 20.));
                            }
                            let title = self.t(key);
                            tile.child(
                                row()
                                    .gap(dp(6.))
                                    .items_start()
                                    .when(tile_width >= 180., |r| {
                                        r.child(icon(glyph, 13., p.secondary).mt(dp(1.)))
                                    })
                                    .child(
                                        paragraph(title.clone(), 12., p.secondary)
                                            .line_height(dp(15.))
                                            .flex_1()
                                            .line_clamp(2)
                                            .text_ellipsis()
                                            .hover_if_truncated(p, 12., FontWeight::NORMAL, title),
                                    ),
                            )
                            .child(value.clone().number(
                                *key,
                                p,
                                if tile_width < 132. { 17. } else { 19. },
                                p.ink,
                            ))
                        }))
                }));
        let (chart, cache) = if waiting {
            (
                p.card()
                    .gap(dp(space::CONTROL))
                    .child(skeleton_line(p, 0.45, 14.))
                    .child(crate::skeleton::chart_bars(
                        "usage-chart-skel",
                        p,
                        self.usage.days,
                    ))
                    .child(skeleton_line(p, 1., 10.)),
                p.card()
                    .justify_between()
                    .gap(dp(space::GROUP))
                    .when(layout.stacked, |d| d.h(dp(272.)))
                    .child(skeleton_line(p, 0.48, 14.))
                    .child(skeleton_line(p, 0.56, 34.))
                    .child(skeleton_line(p, 0.84, 14.))
                    .child(p.divider())
                    .child(skeleton_line(p, 0.75, 22.))
                    .child(skeleton_line(p, 1., 12.)),
            )
        } else {
            (
                self.usage_chart(layout, &data.days),
                self.cache_panel(layout, t),
            )
        };
        col()
            .w_full()
            .gap(dp(PANEL_GAP))
            .child(grid)
            .child(layout.split(chart, cache))
    }

    fn usage_chart(&self, layout: UsageLayout, days: &[(Date, usize)]) -> Div {
        let p = self.p;
        let total = days.iter().map(|(_, n)| n).sum::<usize>();
        let peak = days.iter().map(|(_, n)| *n).max().unwrap_or_default();
        let avg = total as f64 / days.len().max(1) as f64;
        let average = self.lang.fmt(
            "overview.period.dailyAverage",
            &[("value", self.lang.decimal(avg))],
        );
        let peak_text = self
            .lang
            .count("ledger.peak", format_compact_count(peak as u128));
        let week = days.len() == 7;
        let tight = layout.chart_width() < 320.;
        let show_counts = week && !tight;
        let show_dates = week && layout.chart_width() >= 316.;
        let gap = if week {
            8.
        } else if tight {
            2.
        } else {
            3.
        };
        let plot = div()
            .hover_group("usage-daily")
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap(dp(gap))
            .children(days.iter().enumerate().map(|(i, (day, count))| {
                let last = i + 1 == days.len();
                let color = if *count == 0 {
                    p.line
                } else if last {
                    p.blue
                } else if p.dark {
                    p.idle
                } else {
                    rgb(0xc4c4cc).into()
                };
                col()
                    .id(("usage-bar", i))
                    .flex_1()
                    .h_full()
                    .items_center()
                    .justify_end()
                    .gap(dp(space::INSET))
                    .rounded(radius::micro())
                    .hover(move |d| d.bg(p.hover.opacity(0.6)))
                    .when(show_counts, |d| {
                        d.child(
                            p.numeric(format_compact_count(*count as u128), 11., p.secondary)
                                .flex_none(),
                        )
                    })
                    .child(
                        div().flex().flex_1().min_h_0().w_full().items_end().child(
                            div()
                                .w_full()
                                .h(relative(*count as f32 / peak.max(1) as f32 * 0.94))
                                .min_h(dp(3.))
                                .rounded(dp(if week { 4. } else { 2. }))
                                .bg(color),
                        ),
                    )
                    .when(show_dates, |d| {
                        d.child(
                            p.numeric(day.strftime("%m/%d").to_string(), 10., p.muted)
                                .flex_none(),
                        )
                    })
                    .hover_label_in("usage-daily", Placement::Top, format!("{day} · {count}"))
            }));
        p.card()
            .gap(dp(space::CONTROL))
            .when(tight, |d| d.p(dp(12.)))
            .child(
                col()
                    .flex_none()
                    .gap(dp(4.))
                    .child(
                        row()
                            .justify_between()
                            .flex_wrap()
                            .gap(dp(4.))
                            .child(panel_title(self.lang, p, "ledger.daily"))
                            .child(
                                row()
                                    .rounded(radius::sm())
                                    .bg(p.subtle)
                                    .px(dp(8.))
                                    .py(dp(3.))
                                    .child(
                                        OdometerNumber::new(
                                            "usage-daily-peak",
                                            p,
                                            peak_text,
                                            11.,
                                            p.blue,
                                        )
                                        .font_weight(FontWeight::MEDIUM)
                                        .exact(peak.to_string()),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .gap(dp(10.))
                            .flex_wrap()
                            .child(Stat::count(total).number("usage-daily-total", p, 26., p.ink))
                            .child(
                                OdometerNumber::new(
                                    "usage-daily-average",
                                    p,
                                    average,
                                    12.,
                                    p.secondary,
                                )
                                .exact(format!("{total} / {}", days.len().max(1))),
                            ),
                    ),
            )
            .child(plot)
            .when(!show_dates, |d| {
                d.child(
                    row().justify_between().flex_none().children(
                        days.iter()
                            .enumerate()
                            .filter(|(i, _)| {
                                *i == 0
                                    || *i == days.len().saturating_sub(1) / 2
                                    || *i + 1 == days.len()
                            })
                            .map(|(_, (day, _))| {
                                p.numeric(day.strftime("%m/%d").to_string(), 11., p.muted)
                            }),
                    ),
                )
            })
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

    fn cache_tags(&self, t: &UsageMetrics, single: bool) -> Div {
        let p = self.p;
        let tags = cache_status_tags(t.cache_status());
        let titles: Vec<_> = tags
            .iter()
            .map(|(key, _)| self.t(key).to_string())
            .collect();
        let grouped = single && titles.len() > 1;
        row().flex_wrap().gap(dp(4.)).children(
            tags.iter()
                .take(if single { 1 } else { tags.len() })
                .map(|(key, tone)| {
                    let (bg, color) = cache_tag_colors(p, *tone);
                    p.badge(self.t(key))
                        .bg(bg)
                        .text_color(color)
                        .py(dp(2.))
                        .when(grouped, |d| d.hover_label(titles.join(" · ")))
                }),
        )
    }

    fn cache_note(&self, empty: bool, compact: bool) -> Div {
        let key = if empty {
            CACHE_EMPTY_NOTE_KEY
        } else {
            "usage.cacheDenominatorNote"
        };
        let full = self.t(key);
        let short = full.split(['(', '（']).next().unwrap_or(&full).trim_end();
        paragraph(short.to_owned(), type_size::CAPTION, self.p.muted)
            .line_height(dp(15.))
            .flex_none()
            .when(compact, |d| d.line_clamp(3).text_ellipsis())
            .when(full.as_str() != short, |d| d.hover_label(full.clone()))
    }

    fn cache_panel(&self, layout: UsageLayout, t: &UsageMetrics) -> Div {
        let p = self.p;
        let dense = layout.dense;
        let spacious = !layout.stacked && layout.width >= 860. && self.size.height >= 680.;
        let empty = t.eligible_calls == 0;
        let coverage = self.cache_coverage_label(t);
        let tokens = format_covered_tokens(t);
        let narrow = layout.cache_width() < 340.;
        let rate_size = if dense {
            30.
        } else if spacious {
            44.
        } else {
            36.
        };
        let hero = col()
            .w_full()
            .flex_none()
            .gap(dp(if spacious { 6. } else { 2. }))
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(dp(6.))
                    .child(panel_title(self.lang, p, "ledger.rate"))
                    .when(!cache_status_tags(t.cache_status()).is_empty(), |d| {
                        d.child(self.cache_tags(t, dense || narrow))
                    }),
            )
            .child(Stat::rate(t).number("usage-cache-rate", p, rate_size, rate_color(p, t)))
            .when_some(t.hit_rate_percent(), |d, rate| {
                d.child(
                    div()
                        .h(dp(6.))
                        .flex_none()
                        .my(dp(if dense { 3. } else { 6. }))
                        .w_full()
                        .rounded_full()
                        .bg(p.hairline())
                        .child(
                            div()
                                .h_full()
                                .w(relative(rate as f32 / 100.))
                                .rounded_full()
                                .bg(p.green),
                        ),
                )
            })
            .when(!empty, |d| {
                d.child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap_x(dp(space::ITEM))
                        .gap_y(dp(2.))
                        .when_some(tokens, |d, ratio| {
                            d.child(p.numeric(ratio, 11.5, p.secondary).flex_none())
                        })
                        .child(p.tabular(label(coverage, 11., p.muted)).flex_none()),
                )
            });
        let transfers = if spacious {
            col().w_full().gap(dp(space::SECTION))
        } else {
            usage_stretched_row(space::CONTROL)
        }
        .flex_none()
        .children(cache_transfers(t).into_iter().map(|(key, value, sample)| {
            if spacious {
                return col()
                    .gap(dp(space::INSET))
                    .child(
                        row()
                            .justify_between()
                            .child(label(self.t(key), 13., p.secondary))
                            .children(sample.map(|ratio| p.numeric(ratio, 12., p.muted))),
                    )
                    .child(value.number(key, p, 24., p.ink));
            }
            col()
                .flex_1()
                .gap(dp(space::INSET))
                .child(paragraph(self.t(key), 12., p.secondary).line_height(dp(15.)))
                .child(value.number(key, p, if dense { 16. } else { 19. }, p.ink))
                .when_some(sample, |d, ratio| d.child(p.numeric(ratio, 11., p.muted)))
        }));
        p.card()
            .gap(dp(if dense { 8. } else { 14. }))
            .when(dense, |d| d.p(dp(12.)))
            .child(hero)
            .child(p.divider())
            .child(
                col()
                    .justify_center()
                    .when_else(layout.stacked, |d| d.flex_none(), |d| d.flex_1())
                    .child(transfers),
            )
            .child(self.cache_note(empty, dense))
    }

    fn model_label(&self, model: &str) -> Div {
        let text = if model.is_empty() {
            self.t("ledger.unknown")
        } else {
            model.to_owned().into()
        };
        SemanticText::model(text).label(self.p, type_size::CONTROL, FontWeight::MEDIUM, self.p.ink)
    }

    fn purpose_report(&self, summary: &UsageSummary, layout: UsageLayout) -> Div {
        let p = self.p;
        if summary.by_purpose.is_empty() {
            return col().child(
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
        let columns = if layout.width >= 680. {
            5
        } else if layout.width >= 442. {
            3
        } else if layout.width >= 275. {
            2
        } else {
            1
        };
        col()
            .w_full()
            .gap(dp(space::CONTROL))
            .children(summary.by_purpose.iter().map(|((kind, model), t)| {
                let mut metrics = vec![
                    (
                        "ledger.input",
                        Stat::reported(t.input_tokens, t.input_reported_calls),
                        format_sample_ratio(t.input_reported_calls, t.calls),
                    ),
                    (
                        "ledger.output",
                        Stat::reported(t.output_tokens, t.output_reported_calls),
                        format_sample_ratio(t.output_reported_calls, t.calls),
                    ),
                ];
                metrics.extend(cache_transfers(t));
                metrics.push((
                    "ledger.rate",
                    Stat::rate(t),
                    format_cache_rate_detail(t, &self.cache_coverage_label(t)),
                ));
                let has_tags = !cache_status_tags(t.cache_status()).is_empty();
                p.card()
                    .id(SharedString::from(format!(
                        "usage-purpose-{}-{model}",
                        purpose(*kind)
                    )))
                    .flex_none()
                    .gap(dp(space::CONTROL))
                    .child(
                        row()
                            .gap(dp(8.))
                            .flex_wrap()
                            .child(
                                p.badge(self.t(purpose(*kind)))
                                    .bg(p.subtle)
                                    .text_color(p.blue),
                            )
                            .child(self.model_label(model).flex_1().min_w(dp(100.)))
                            .when(has_tags && layout.width >= 745., |d| {
                                d.child(self.cache_tags(t, false))
                            }),
                    )
                    .when(has_tags && layout.width < 745., |d| {
                        d.child(self.cache_tags(t, false))
                    })
                    .children(metrics.chunks(columns).map(|chunk| {
                        usage_stretched_row(space::ITEM)
                            .flex_none()
                            .children(chunk.iter().map(|(key, value, sample)| {
                                let color = if *key == "ledger.rate" {
                                    rate_color(p, t)
                                } else {
                                    p.ink
                                };
                                col()
                                    .flex_1()
                                    .child(
                                        paragraph(self.t(key), 12., p.secondary)
                                            .line_height(dp(16.))
                                            .min_h(dp(32.)),
                                    )
                                    .child(value.clone().number(*key, p, 17., color))
                                    .when_some(sample.as_ref(), |d, ratio| {
                                        d.child(
                                            p.tabular(paragraph(ratio.clone(), 11., p.muted))
                                                .font_family(p.fonts.numbers)
                                                .line_height(dp(15.)),
                                        )
                                    })
                            }))
                    }))
            }))
            .child(self.cache_note(false, false))
    }

    fn service_report(&self, data: &UsageSlice, layout: UsageLayout) -> Div {
        let p = self.p;
        let mut models: Vec<_> = data.summary.by_model.iter().collect();
        models.sort_by_key(|(_, t)| {
            std::cmp::Reverse((t.comparable_calls, t.eligible_calls, t.calls))
        });
        let mut calls: Vec<_> = data.calls.iter().collect();
        calls.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let total = data.calls.values().sum::<usize>();
        let panel = |key, id: &'static str, content: Div| {
            let card = p
                .card()
                .gap(dp(space::CONTROL))
                .child(panel_title(self.lang, p, key));
            if layout.stacked {
                card.w_full().flex_none().child(content)
            } else {
                card.flex_1()
                    .min_h_0()
                    .child(OverlayScroll::new(id, p, content).surface(p.card).flex_1())
            }
        };
        let has_models = !models.is_empty();
        let models = col()
            .gap(dp(space::CONTROL))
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
            .children(models.into_iter().enumerate().map(|(i, (key, t))| {
                col()
                    .id(SharedString::from(format!("usage-model-{key}")))
                    .flex_none()
                    .gap(dp(space::ITEM))
                    .when(i > 0, |d| d.child(p.divider().mb(dp(4.))))
                    .child(self.model_label(key))
                    .when(!cache_status_tags(t.cache_status()).is_empty(), |d| {
                        d.child(self.cache_tags(t, false))
                    })
                    .child(
                        row()
                            .flex_wrap()
                            .gap(dp(8.))
                            .child(label(self.t("ledger.rate"), 12., p.secondary))
                            .child(Stat::rate(t).number("ledger.rate", p, 18., rate_color(p, t))),
                    )
                    .when_some(
                        format_cache_rate_detail(t, &self.cache_coverage_label(t)),
                        |d, detail| {
                            d.child(
                                p.tabular(paragraph(detail, 11.5, p.muted))
                                    .font_family(p.fonts.numbers),
                            )
                        },
                    )
                    .child(usage_stretched_row(space::CONTROL).children(
                        cache_transfers(t).into_iter().map(|(key, value, sample)| {
                            col()
                                .flex_1()
                                .child(paragraph(self.t(key), 12., p.secondary))
                                .child(value.number(key, p, 16., p.ink))
                                .when_some(sample, |d, ratio| {
                                    d.child(p.numeric(ratio, 11., p.muted))
                                })
                        }),
                    ))
            }))
            .when(has_models, |d| d.child(self.cache_note(false, false)));
        let calls = col()
            .gap(dp(space::GROUP))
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
                    .flex_none()
                    .gap(dp(6.))
                    .child(
                        row()
                            .flex_wrap()
                            .justify_between()
                            .gap(dp(6.))
                            .child(p.badge(self.t(stage)).bg(p.subtle).text_color(p.blue))
                            .child(Stat::count(*n).number(
                                SharedString::from(format!("usage-calls-{stage}-{model}")),
                                p,
                                14.,
                                p.ink,
                            )),
                    )
                    .child(self.model_label(model))
                    .child(
                        div()
                            .h(dp(4.))
                            .w_full()
                            .rounded_full()
                            .bg(p.hairline())
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(p.blue)
                                    .w(relative(*n as f32 / total.max(1) as f32)),
                            ),
                    )
            }));
        let panels = if layout.stacked {
            col().w_full().gap(dp(PANEL_GAP))
        } else {
            usage_stretched_row(PANEL_GAP)
        };
        panels
            .min_h_0()
            .child(panel("ledger.cache", "usage-models", models))
            .child(panel("ledger.calls", "usage-calls", calls))
    }
}

fn skeleton_line(p: Palette, width: f32, height: f32) -> Div {
    div()
        .w(relative(width))
        .h(dp(height))
        .rounded(dp(4.))
        .flex_none()
        .bg(p.line.opacity(0.8))
}

fn panel_title(lang: Language, p: Palette, key: &'static str) -> Div {
    label(lang.t(key), 14., p.ink)
        .font_weight(FontWeight::SEMIBOLD)
        .flex_none()
}

fn rate_color(p: Palette, data: &UsageMetrics) -> Hsla {
    if matches!(data.cache_status(), CacheCoverageStatus::Hits { .. }) {
        p.green
    } else {
        p.ink
    }
}

fn cache_transfers(t: &UsageMetrics) -> [(&'static str, Stat, Option<String>); 2] {
    [
        (
            "ledger.reads",
            Stat::reported(t.cached_input_tokens, t.cache_read_reported_calls),
            format_sample_ratio(t.cache_read_reported_calls, t.eligible_calls),
        ),
        (
            "ledger.writes",
            Stat::reported(t.cache_write_input_tokens, t.cache_write_reported_calls),
            format_sample_ratio(t.cache_write_reported_calls, t.eligible_calls),
        ),
    ]
}
#[cfg(test)]
mod tests {
    use super::{
        CACHE_EMPTY_NOTE_KEY, CONTROL_H, CacheTagTone, Date, KPI_GAP, KPI_H, PANEL_GAP, Report,
        Stat, UsageLayout, build_usage_days, cache_status_tags, cache_transfers, first_day_ms,
        format_cache_rate_detail, format_compact_count, format_covered_tokens, format_hit_rate,
        format_reported_metric, format_sample_ratio, track_width, usage_day_index,
        usage_metric_card_shell, usage_stretched_row, use_segments,
    };
    use crate::{
        locale::{LANGUAGES, Language},
        widgets::Palette,
    };
    use gpui::{AlignItems, DefiniteLength, Display, FlexDirection, Length, Styled, px, size};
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
    fn long_recordings_fit_the_strip_in_all_locales() {
        use super::recording_duration;
        let lang = Language::new("en");
        assert_eq!(recording_duration(59_000, lang), "59.0s");
        assert_eq!(recording_duration(60_000, lang), "1.0m");
        for (code, _) in crate::locale::LANGUAGES {
            let lang = Language::new(code);
            assert_eq!(recording_duration(3_600_000, lang), "1:00:00");
            assert_eq!(recording_duration(150_031_001, lang), "41:40:31");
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
                assert!(!text.trim().is_empty(), "empty locale key {key} for {code}");
            }
            let rendered = lang.fmt(
                "usage.cacheCoverage",
                &[("covered", "3".into()), ("eligible", "5".into())],
            );
            assert!(
                rendered.contains('3') && rendered.contains('5'),
                "{code}: {rendered}"
            );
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
                ("usage.cacheStatusWithWrites", CacheTagTone::Neutral),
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
    fn compact_cards_align_with_the_skeleton_and_allow_narrow_columns() {
        let mut row_el = usage_stretched_row(KPI_GAP);
        let row_style = row_el.style();
        assert_eq!(row_style.display, Some(Display::Flex));
        assert_eq!(row_style.flex_direction, Some(FlexDirection::Row));
        assert_eq!(row_style.align_items, Some(AlignItems::Stretch));

        let mut card_el = usage_metric_card_shell(Palette::new(false));
        let card_style = card_el.style();
        assert_eq!(card_style.flex_grow, Some(1.));
        assert!(matches!(card_style.size.height,
            Some(Length::Definite(DefiniteLength::Absolute(len))) if len.to_pixels(px(16.)) == px(KPI_H)));
        assert!(
            card_style.min_size.height.is_none()
                || matches!(card_style.min_size.height,
            Some(Length::Definite(DefiniteLength::Absolute(len))) if len.to_pixels(px(16.)) == px(0.))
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

    #[test]
    fn desktop_dashboard_accounts_for_fixed_shell_and_default_zoom() {
        for (w, h) in [
            (880., 640.),
            (960., 680.),
            (1000., 700.),
            (1024., 720.),
            (1280., 800.),
        ] {
            for zoom in [0.9, 1., 1.1] {
                let layout = UsageLayout::new(size(w / zoom, h / zoom), zoom, false);
                assert!(!layout.stacked, "{w}×{h} at {zoom}");
                assert_eq!(layout.width, w / zoom - 226. - 48.);
                for n in [6usize, 7] {
                    let rows = n.div_ceil(layout.columns(n));
                    let strip = rows as f32 * KPI_H + (rows - 1) as f32 * KPI_GAP;
                    let panels = h / zoom - 38. - 24. - 33. - CONTROL_H - 3. * PANEL_GAP - strip;
                    assert!(panels >= 256., "{w}×{h} at {zoom} leaves {panels} dp");
                    assert!(layout.cache_width() >= 244.);
                    assert!(layout.chart_width() >= 270.);
                    assert!(
                        (layout.chart_width() + PANEL_GAP + layout.cache_width() - layout.width)
                            .abs()
                            < 0.01
                    );
                    if zoom == 1. && w == 1000. {
                        assert_eq!(panels, 383.);
                        assert!((layout.chart_width() - 428.4).abs() < 0.01);
                    }
                    if zoom == 1. && w == 1280. {
                        assert_eq!(panels, 563.);
                        assert!((layout.chart_width() - 596.4).abs() < 0.01);
                    }
                }
            }
        }
        for (w, h) in [(879., 720.), (1280., 639.), (740., 520.)] {
            for zoom in [0.9, 1., 1.1] {
                let layout = UsageLayout::new(size(w / zoom, h / zoom), zoom, false);
                assert!(layout.stacked);
                assert_eq!(layout.chart_width(), layout.width);
                assert_eq!(layout.cache_width(), layout.width);
            }
        }
        assert!(UsageLayout::new(size(1280., 800.), 1., true).stacked);
    }

    #[test]
    fn purpose_filter_measures_padding_and_all_options_before_choosing_segments() {
        let widths = [24.4, 39., 43.6];
        let track = track_width(&widths, 12.);
        assert_eq!(track, 196.);
        assert!(use_segments(&widths, track + 4., 12.));
        assert!(!use_segments(&widths, track + 3., 12.));
        assert!(!use_segments(&[20.; 5], 800., 12.));
        assert!(!use_segments(&[20., 150.], 800., 12.));
        assert!(!use_segments(&[20.], 800., 12.));
    }

    #[test]
    fn ledger_and_history_use_the_same_local_dates_across_dst() {
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let now = "2024-03-12T19:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .to_zoned_datetime(zone);
        assert_eq!(
            first_day_ms(&now, 7).unwrap(),
            "2024-03-06T05:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
        assert_eq!(
            first_day_ms(&now, 1).unwrap(),
            "2024-03-12T04:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
    }

    #[test]
    fn model_purpose_and_overview_share_the_ledger_rate_and_keep_full_counts() {
        let now = jiff::ZonedDateTime::now();
        let mut hit = sample_record(ServicePurpose::Question, ServiceKind::Llm);
        hit.occurred_at_ms = now.timestamp().as_millisecond();
        hit.cached_input_tokens = Some(12_345);
        hit.input_tokens = Some(15_000);
        hit.cache_write_input_tokens = Some(2_345);
        let mut legacy = hit.clone();
        legacy.input_accounting = None;
        legacy.cached_input_tokens = Some(1_000);
        legacy.cache_write_input_tokens = None;
        let mut other = hit.clone();
        other.purpose = ServicePurpose::Translation;
        other.cached_input_tokens = Some(0);
        let mut report = Report::default();
        report.all.days = build_usage_days(now.date(), 7);
        report.add_ledger(&now, vec![hit, legacy, other]);
        let selected = &report.by_purpose[&ServicePurpose::Question];
        assert_eq!(selected.days.last().unwrap().1, 2);
        assert_eq!(selected.stages, [0, 2, 0]);
        assert_eq!(selected.duration, None);
        let totals = &selected.summary.totals;
        assert_eq!(totals.comparable_calls, 1);
        assert_eq!(totals.eligible_calls, 2);
        assert_eq!(totals, selected.summary.by_model.values().next().unwrap());
        assert_eq!(totals, selected.summary.by_purpose.values().next().unwrap());
        assert_eq!(Stat::rate(totals).display, "82.3%");
        assert!(Stat::rate(totals).exact.contains("12345 / 15000"));
        let [(_, reads, read_sample), (_, writes, write_sample)] = cache_transfers(totals);
        assert_eq!(reads.exact, "13345");
        assert_eq!(reads.display, "13.3K");
        assert_eq!(read_sample.as_deref(), Some("2/2"));
        assert_eq!(writes.exact, "2345");
        assert_eq!(write_sample.as_deref(), Some("1/2"));
        assert_eq!(
            Stat::rate(
                &report.by_purpose[&ServicePurpose::Translation]
                    .summary
                    .totals
            )
            .display,
            "0.0%"
        );
        assert_eq!(Stat::rate(&UsageMetrics::default()).display, "—");
        assert_eq!(Stat::reported(0, 0).exact, "—");
        assert_eq!(Stat::reported(0, 1).exact, "0");
        assert_eq!(format_compact_count(1_200), "1.2K");
        assert_eq!(format_compact_count(980), "980");
        assert_eq!(format_compact_count(999_950), "1M");
        assert!(format_compact_count(u128::MAX).len() <= 7);
    }
}
