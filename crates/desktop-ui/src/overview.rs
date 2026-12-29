mod calendar;
use crate::{
    locale::Language,
    shell::{Page, SIDEBAR_WIDTH_DP, Workspace},
    ui::{OdometerNumber, OverlayScroll, space},
    widgets::*,
};
use gpui::{prelude::*, *};
use jiff::{Span, ZonedDateTime, civil::Date};
use openless_core::{DictationSession, OpenLessBackend, shared_types::PipelineMode};
use std::{collections::HashMap, sync::Arc, time::Instant};

const RECENT_ROW_HEIGHT: f32 = 75.;

fn recent_preview(text: &str) -> String {
    let trimmed = text.trim();
    let first = trimmed.lines().next().unwrap_or_default().trim_end();
    let mut preview: String = first.chars().take(180).collect();
    if preview.len() < trimmed.len() {
        preview.push('…');
    }
    preview
}

pub(crate) fn format_compact_count(n: u128) -> String {
    if n >= 1000 {
        if n >= 999_950_000_000_000 {
            return format!("{:.1e}", n as f64);
        }
        let (factor, unit) = if n >= 999_950_000_000 {
            (1e12, "T")
        } else if n >= 999_950_000 {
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

pub fn local_time(record: &DictationSession) -> Option<ZonedDateTime> {
    openless_core::timestamps::local_timestamp(&record.created_at)
}

fn build_recent_buckets(today: Date, activity: &HashMap<Date, [u64; 3]>) -> Vec<(Date, [u64; 3])> {
    (0..30i64)
        .rev()
        .filter_map(|offset| today.checked_sub(Span::new().days(offset)).ok())
        .map(|date| (date, activity.get(&date).copied().unwrap_or_default()))
        .collect()
}

fn seconds_until_next_local_day(now: &ZonedDateTime) -> u64 {
    let midnight = now
        .date()
        .tomorrow()
        .and_then(|day| day.to_zoned_datetime(now.time_zone().clone()));
    match midnight {
        Ok(then) => u64::try_from(now.duration_until(&then).as_secs()).unwrap_or(0),
        Err(_) => {
            let elapsed = now.start_of_day().map_or(0, |start| {
                u64::try_from(start.duration_until(now).as_secs()).unwrap_or(0)
            });
            86_400u64.saturating_sub(elapsed)
        }
    }
}

#[derive(Default)]
pub struct Overview {
    chars: u64,
    segments: u64,
    duration: u64,
    buckets: Vec<(Date, [u64; 3])>,
    year: i16,
    active: usize,
    peak: u32,
    total: u64,
    days: u64,
    heat: Arc<Vec<(Date, u32)>>,
    apps: Vec<(String, u32)>,
    failed: bool,
    ranking_failed: bool,
    icon_key: Vec<String>,
    icons: HashMap<String, Arc<Image>>,
    pub(crate) calendar_view: Option<Entity<calendar::CalendarHeatmap>>,
    upper_view: Option<Entity<OverviewUpperView>>,
    upper_key: u64,
    reset_calendar: bool,
    expanded: bool,
    expand_anim: crate::motion::Scalar,
    month: bool,
    metric: usize,
    anim: Option<Instant>,
    previous: Vec<f32>,
}

struct OverviewUpperView {
    workspace: WeakEntity<Workspace>,
}

impl Render for OverviewUpperView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div();
        };
        ws.read(cx).render_overview_upper(&ws, window, cx)
    }
}
impl Overview {
    pub fn load(core: &OpenLessBackend, records: &[DictationSession]) -> Self {
        let today = ZonedDateTime::now().date();
        let year = today.year();
        let mut data = Self {
            year,
            ..Default::default()
        };
        for record in records
            .iter()
            .filter(|r| local_time(r).is_some_and(|t| t.date() == today))
        {
            data.chars += record.final_text.chars().count() as u64;
            data.segments += 1;
            data.duration += record.duration_ms.unwrap_or(0);
        }
        let entries = core.list_activity();
        data.failed = entries.is_err();
        let activity: HashMap<_, _> = entries
            .unwrap_or_default()
            .into_iter()
            .filter_map(|a| {
                openless_core::timestamps::parse_day(&a.date)
                    .map(|date| (date, [a.count as u64, a.chars, a.duration_ms]))
            })
            .collect();
        data.buckets = build_recent_buckets(today, &activity);
        data.populate_year_heatmap(year, &activity);
        let ranking = core.list_activity_apps(year as u32);
        data.ranking_failed = ranking.is_err();
        data.apps = ranking.unwrap_or_default();
        data.apps
            .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        data.apps.truncate(5);
        data
    }
    fn populate_year_heatmap(&mut self, year: i16, activity: &HashMap<Date, [u64; 3]>) {
        self.days = 0;
        self.active = 0;
        self.peak = 0;
        self.total = 0;
        let (Ok(first), Ok(last)) = (Date::new(year, 1, 1), Date::new(year, 12, 31)) else {
            return;
        };
        self.days = u64::try_from(first.days_in_year()).unwrap_or(0);
        let lead = i64::from(first.weekday().to_sunday_zero_offset());
        let Ok(mut day) = first.checked_sub(Span::new().days(lead)) else {
            return;
        };
        let mut heat = Vec::with_capacity(378);
        while day <= last || !heat.len().is_multiple_of(7) {
            let count = if day.year() == year {
                activity.get(&day).map_or(0, |a| a[0] as u32)
            } else {
                0
            };
            self.active += usize::from(count > 0);
            self.peak = self.peak.max(count);
            self.total += u64::from(count);
            heat.push((day, count));
            let Ok(next) = day.tomorrow() else {
                break;
            };
            day = next;
        }
        if !self.failed {
            self.heat = Arc::new(heat);
        }
    }
    pub fn update(&mut self, mut new: Self) {
        new.icon_key = std::mem::take(&mut self.icon_key);
        new.icons = std::mem::take(&mut self.icons);
        new.calendar_view = self.calendar_view.take();
        new.upper_view = self.upper_view.take();
        new.upper_key = self.upper_key;
        new.reset_calendar = new.failed || self.year != new.year;
        if new.failed && self.year == new.year && !self.heat.is_empty() {
            new.heat = self.heat.clone();
            new.buckets = self.buckets.clone();
            new.active = self.active;
            new.peak = self.peak;
            new.total = self.total;
        }
        if new.ranking_failed && self.year == new.year {
            new.apps = std::mem::take(&mut self.apps)
        }
        new.month = self.month;
        new.metric = self.metric;
        new.expanded = self.expanded;
        new.expand_anim = std::mem::take(&mut self.expand_anim);
        if self.buckets != new.buckets && !self.buckets.is_empty() {
            new.previous = self.bars();
            new.anim = Some(Instant::now());
        }
        *self = new;
    }
    fn points(&self) -> &[(Date, [u64; 3])] {
        let n = if self.month { 30 } else { 7 };
        &self.buckets[self.buckets.len().saturating_sub(n)..]
    }
    fn bars(&self) -> Vec<f32> {
        let max = self
            .points()
            .iter()
            .map(|(_, v)| v[self.metric])
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let ease = if crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
            1.
        } else {
            let dur_ms = crate::motion::config().scale_ms(crate::motion::DURATION_SM_MS);
            self.anim.map_or(1., |t| {
                let raw = (t.elapsed().as_secs_f32() * 1000. / dur_ms).clamp(0., 1.);
                crate::motion::EASE_IN_OUT.at(raw)
            })
        };
        self.points()
            .iter()
            .enumerate()
            .map(|(i, (_, v))| {
                let target = 0.88 * v[self.metric] as f32 / max;
                let from = self
                    .previous
                    .len()
                    .checked_sub(self.points().len() - i)
                    .map_or(0., |j| self.previous[j]);
                from + (target - from) * ease
            })
            .collect()
    }
    fn change(&mut self, month: bool, metric: usize) {
        if month == self.month && metric == self.metric {
            return;
        }
        self.previous = self.bars();
        self.month = month;
        self.metric = metric;
        self.anim = Some(Instant::now());
    }
    fn number(&self, n: u64, l: Language) -> SharedString {
        if self.metric != 2 || n == 0 {
            return format_compact_count(n.into()).into();
        }
        let secs = n.saturating_add(500) / 1000;
        if secs < 60 {
            return l.fmt("common.durationSeconds", &[("value", secs.to_string())]);
        }
        let mins = secs / 60;
        if mins < 60 {
            return l.fmt("overview.period.minutes", &[("value", mins.to_string())]);
        }
        l.fmt(
            "overview.period.hoursMinutes",
            &[
                ("hours", (mins / 60).to_string()),
                ("minutes", (mins % 60).to_string()),
            ],
        )
    }

    fn exact(&self, n: u64) -> String {
        if self.metric == 2 {
            format!("{n} ms")
        } else {
            n.to_string()
        }
    }
}

impl Workspace {
    pub(crate) fn check_date(&mut self, cx: &mut Context<Self>) {
        if self
            .overview
            .buckets
            .last()
            .is_some_and(|(day, _)| *day != ZonedDateTime::now().date())
        {
            self.refresh(crate::shell::Refresh::History, cx);
        }
    }
    pub(crate) fn watch_date(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            loop {
                let seconds = seconds_until_next_local_day(&ZonedDateTime::now());
                Timer::after(std::time::Duration::from_secs(seconds.saturating_add(1))).await;
                if view.update(cx, |s, cx| s.check_date(cx)).is_err() {
                    break;
                }
            }
        })
        .detach()
    }
    pub(crate) fn load_rank_icons(&mut self, cx: &mut Context<Self>) {
        let mut key = self
            .overview
            .apps
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        key.sort_unstable();
        if self.overview.icon_key == key {
            return;
        }
        self.overview.icons.retain(|name, _| key.contains(name));
        self.overview.icon_key = key.clone();
        if key.is_empty() {
            return;
        }
        let identifiers = if cfg!(target_os = "macos") {
            self.records
                .iter()
                .filter_map(|r| {
                    let name = r.app_name.as_ref()?;
                    key.contains(name).then(|| {
                        r.app_bundle_id
                            .as_ref()
                            .map(|id| (name.clone(), id.clone()))
                    })?
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            vec![]
        };
        let request = self
            .desktop
            .platform
            .ranking_icons(key.clone(), identifiers);
        self.work(
            cx,
            async move {
                Ok(request
                    .await
                    .into_iter()
                    .filter_map(|(name, url)| Some((name, crate::styles::png_data(&url)?)))
                    .collect())
            },
            move |s, result, _| {
                if key == s.overview.icon_key
                    && let Ok(icons) = result
                {
                    s.overview.icons = icons
                }
            },
        )
    }

    fn overview_upper_cache_key(&self) -> (u64, bool) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        let o = &self.overview;
        o.chars.hash(&mut h);
        o.segments.hash(&mut h);
        o.duration.hash(&mut h);
        o.month.hash(&mut h);
        o.metric.hash(&mut h);
        o.failed.hash(&mut h);
        o.buckets.hash(&mut h);
        self.history.snapshot_generation.hash(&mut h);
        self.copied.hash(&mut h);
        self.loading.hash(&mut h);
        self.ready.hash(&mut h);
        self.history_unavailable.hash(&mut h);
        (self.services.pipeline_mode == PipelineMode::Multimodal).hash(&mut h);
        self.services.recognition_ready().hash(&mut h);
        self.services.polish_ready().hash(&mut h);
        self.prefs.stacked_row_layout.hash(&mut h);
        self.lang.code.hash(&mut h);
        self.p.dark.hash(&mut h);
        self.p.fonts.ui.hash(&mut h);
        self.p.fonts.numbers.hash(&mut h);
        self.p.scrollbar_visibility.hash(&mut h);
        self.size.width.to_bits().hash(&mut h);
        self.size.height.to_bits().hash(&mut h);
        let bar_dur_ms = crate::motion::config().scale_ms(crate::motion::DURATION_SM_MS);
        let animating = !crate::capsule::reduced_motion()
            && !crate::capsule::transitions_disabled()
            && o.anim
                .is_some_and(|a| (a.elapsed().as_secs_f32() * 1000.) < bar_dur_ms);
        (h.finish(), animating)
    }

    fn stack_overview(&self) -> bool {
        self.prefs.stacked_row_layout || self.size.width < 860. || self.size.height < 576.
    }

    pub fn overview_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let compact = self.size.height < 661.;
        let narrow = self.size.width < 1229.;
        let stacked = self.stack_overview();
        if stacked {
            let ws = cx.entity();
            let upper = self.render_overview_upper(&ws, w, cx);
            let content = col()
                .w_full()
                .gap(dp(8.))
                .child(upper)
                .when(self.prefs.show_overview_activity_heatmap, |d| {
                    d.child(self.heatmap(compact, narrow, w, cx))
                });
            return col().size_full().child(OverlayScroll::new(
                "overview-scroll",
                self.p,
                col().child(content.flex_none()),
            ));
        }
        let weak = cx.weak_entity();
        let upper_view = self
            .overview
            .upper_view
            .get_or_insert_with(|| cx.new(|_| OverviewUpperView { workspace: weak }))
            .clone();
        let (key, animating) = self.overview_upper_cache_key();
        if key != self.overview.upper_key || animating || crate::access::is_active() {
            self.overview.upper_key = key;
            w.mark_view_dirty_now(upper_view.entity_id());
        }
        let mut upper_style = StyleRefinement {
            flex_grow: Some(1.),
            flex_shrink: Some(1.),
            ..Default::default()
        };
        upper_style.size.width = Some(relative(1.).into());
        upper_style.min_size.height = Some(px(0.).into());
        col()
            .w_full()
            .h_full()
            .gap(dp(8.))
            .child(AnyView::from(upper_view).cached(upper_style))
            .when(self.prefs.show_overview_activity_heatmap, |d| {
                d.child(self.heatmap(compact, narrow, w, cx))
            })
    }

    fn render_overview_upper(&self, ws: &Entity<Workspace>, w: &Window, _cx: &App) -> Div {
        let p = self.p;
        let o = &self.overview;
        let compact = self.size.height < 661.;
        let narrow = self.size.width < 1229.;
        let l = self.lang;
        let avg = o.duration.checked_div(o.segments).unwrap_or_default();
        let metrics = [
            (
                "hash",
                "overview.metricChars",
                SharedString::from(format_compact_count(o.chars.into())),
                o.chars.to_string(),
                l.count(
                    "overview.metricSegments",
                    format_compact_count(o.segments.into()),
                ),
            ),
            (
                "mic",
                "overview.metricDuration",
                l.elapsed_time(o.duration),
                format!("{} ms", o.duration),
                if o.duration > 0 {
                    l.count("overview.activityCount", o.segments)
                } else {
                    self.t("overview.metricNoData")
                },
            ),
            (
                "clock",
                "overview.metricAvg",
                l.elapsed_time(avg),
                format!("{avg} ms"),
                self.t(if o.segments > 0 {
                    "overview.metricAvgTrend"
                } else {
                    "overview.metricNoData"
                }),
            ),
            (
                "bolt",
                "overview.metricTotal",
                format_compact_count(self.records.len() as u128).into(),
                self.records.len().to_string(),
                self.t("overview.metricTotalTrend"),
            ),
        ];
        let status = |key: &'static str, glyph: &str, configured: bool| {
            let color = if configured { p.green } else { p.muted };
            let title = self.t(match key {
                "omni" => "overview.serviceHint.omni",
                "asr" => "overview.serviceHint.asr",
                _ => "overview.serviceHint.llm",
            });
            p.control(key)
                .named(title.clone())
                .size(dp(32.))
                .relative()
                .child(icon(glyph, 16., color))
                .child(
                    div()
                        .absolute()
                        .right(dp(5.))
                        .top(dp(5.))
                        .size(dp(7.))
                        .rounded_full()
                        .bg(color),
                )
                .hover_label_in("overview-services", Placement::Bottom, title)
                .on_press(Self::ws_click(ws, move |s, _, cx| {
                    s.open_settings("services", key, cx)
                }))
        };
        let stacked = self.stack_overview();
        let pane_width = self.size.width - SIDEBAR_WIDTH_DP - 2. * space::SECTION;
        let tile_columns = if pane_width < 300. {
            1
        } else if stacked {
            2
        } else {
            4
        };
        let tile_gap = if stacked { space::ITEM } else { space::CONTROL };
        let tile_width = (pane_width + tile_gap) / tile_columns as f32 - tile_gap;
        let compact_labels = tile_width < 164.;
        let label_size = if compact_labels { 12. } else { 13. };
        let tile_inner = tile_width - if compact { 24. } else { 32. };
        let wrap_titles = metrics.iter().any(|(_, key, _, _, _)| {
            p.text_width(w, self.t(key), label_size, FontWeight::NORMAL) > tile_inner - 19.
        });
        let services = row()
            .hover_group("overview-services")
            .gap(dp(8.))
            .when_else(
                self.services.pipeline_mode == PipelineMode::Multimodal,
                |d| d.child(status("omni", "sparkle", self.services.recognition_ready())),
                |d| {
                    d.child(status("asr", "mic", self.services.recognition_ready()))
                        .child(status("llm", "text", self.services.polish_ready()))
                },
            );
        col()
            .w_full()
            .when(!stacked, |d| d.h_full())
            .gap(dp(8.))
            .child(
                p.header(self.t("overview.title"))
                    .mb(dp(2.))
                    .child(services),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(tile_columns)
                    .w_full()
                    .min_w_0()
                    .gap(dp(tile_gap))
                    .flex_shrink_0()
                    .children(metrics.into_iter().map(|(glyph, key, value, exact, sub)| {
                        p.card()
                            .w_full()
                            .min_h(dp(if compact { 92. } else { 116. }))
                            .justify_between()
                            .when(compact, |d| d.py(dp(8.)).px(dp(12.)))
                            .child(
                                col()
                                    .w_full()
                                    .min_w_0()
                                    .child(
                                        row()
                                            .gap(dp(6.))
                                            .mb(dp(if compact { 4. } else { 8. }))
                                            .when(wrap_titles, |d| {
                                                d.min_h(dp(label_size * 2.64)).items_start()
                                            })
                                            .child(icon(glyph, 13., p.secondary).mt(dp(1.5)))
                                            .child(
                                                paragraph(self.t(key), label_size, p.secondary)
                                                    .flex_1()
                                                    .line_height(dp(label_size * 1.32))
                                                    .line_clamp(2)
                                                    .text_ellipsis(),
                                            ),
                                    )
                                    .child(
                                        OdometerNumber::new(
                                            key,
                                            p,
                                            value,
                                            if compact_labels { 20. } else { 22. },
                                            p.ink,
                                        )
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .exact(exact),
                                    ),
                            )
                            .child(if key == "overview.metricChars" {
                                OdometerNumber::new(
                                    "overview-segments",
                                    p,
                                    sub,
                                    if compact { 11. } else { 12. },
                                    p.muted,
                                )
                                .exact(o.segments.to_string())
                                .into_any_element()
                            } else {
                                paragraph(sub, if compact { 11. } else { 12. }, p.muted)
                                    .line_height(dp(if compact { 14. } else { 17. }))
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .into_any_element()
                            })
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(dp(tile_gap))
                    .when_else(
                        stacked,
                        |d| d.flex_col().flex_none(),
                        |d| d.flex_1().min_h_0(),
                    )
                    .child(
                        self.period(ws, !stacked && self.size.height < 760., narrow, w)
                            .when(stacked, |d| d.w_full().h(dp(300.)).flex_none()),
                    )
                    .child(self.recent(ws, w.rem_size()).when(stacked, |d| {
                        d.w_full().h(dp(236.)).flex_basis(dp(236.)).flex_none()
                    })),
            )
    }
    fn period(&self, ws: &Entity<Workspace>, compact: bool, narrow: bool, w: &Window) -> Div {
        let p = self.p;
        let o = &self.overview;
        let dense = o.month;
        let l = self.lang;
        let total = o.points().iter().map(|(_, v)| v[o.metric]).sum::<u64>();
        let n = o.points().len().max(1) as u64;
        let average = o.number(total.saturating_add(n / 2) / n, l);
        let segments = p.segments();
        let buttons = segments
            .track()
            .children([false, true].into_iter().map(|month| {
                let key = if month {
                    "overview.period.last30Days"
                } else {
                    "overview.period.last7Days"
                };
                segments
                    .item(key, self.t(key), dense == month)
                    .when(narrow, |d| d.px(dp(6.)))
                    .on_press(Self::ws_click(ws, move |s, _, cx| {
                        s.overview.change(month, s.overview.metric);
                        cx.notify();
                    }))
            }));
        let segments = p.segments();
        let metrics = segments.track().children(
            [
                "overview.metricName.count",
                "overview.metricName.chars",
                "overview.metricName.duration",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, key)| {
                segments
                    .item(key, self.t(key), o.metric == i)
                    .when(narrow, |d| d.px(dp(6.)))
                    .on_press(Self::ws_click(ws, move |s, _, cx| {
                        s.overview.change(s.overview.month, i);
                        cx.notify();
                    }))
            }),
        );
        let bar_dur_ms = crate::motion::config().scale_ms(crate::motion::DURATION_SM_MS);
        if !crate::capsule::reduced_motion()
            && !crate::capsule::transitions_disabled()
            && o.anim
                .is_some_and(|a| (a.elapsed().as_secs_f32() * 1000.) < bar_dur_ms)
        {
            w.request_animation_frame();
        }
        let bars = o.bars();
        let points = o.points();
        let dates = row()
            .w_full()
            .h(dp(18.))
            .flex_none()
            .justify_between()
            .when(!dense, |d| d.gap(dp(8.)))
            .mt(dp(if compact { 1. } else { 6. }))
            .children(points.iter().enumerate().filter_map(|(i, (date, _))| {
                if dense && !matches!(i, 0 | 14 | 29) {
                    return None;
                }
                let s = if dense {
                    date.strftime("%m/%d").to_string().into()
                } else {
                    const WEEK_KEYS: [&str; 7] = [
                        "overview.weekDays.0",
                        "overview.weekDays.1",
                        "overview.weekDays.2",
                        "overview.weekDays.3",
                        "overview.weekDays.4",
                        "overview.weekDays.5",
                        "overview.weekDays.6",
                    ];
                    l.t(WEEK_KEYS[date.weekday().to_sunday_zero_offset() as usize])
                };
                Some(
                    p.numeric(s, 10., p.muted)
                        .when(!dense, |d| d.flex_1().justify_center()),
                )
            }));
        p.card()
            .w(relative(if compact {
                0.575
            } else if narrow {
                0.48
            } else {
                0.407
            }))
            .flex_shrink_0()
            .when(compact, |d| d.p(dp(9.)))
            .gap(dp(if compact { 5. } else { 10. }))
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .gap(dp(4.))
                    .child(buttons)
                    .child(metrics),
            )
            .child(
                div()
                    .flex()
                    .when_else(
                        compact,
                        |d| d.items_center().flex_wrap().gap(dp(8.)),
                        |d| d.flex_col(),
                    )
                    .child(
                        OdometerNumber::new(
                            "overview-period-total",
                            p,
                            o.number(total, l),
                            if compact { 21. } else { 26. },
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD)
                        .exact(o.exact(total)),
                    )
                    .child(
                        OdometerNumber::new(
                            "overview-period-average",
                            p,
                            l.fmt(
                                "overview.period.dailyAverage",
                                &[("value", average.to_string())],
                            ),
                            12.,
                            p.muted,
                        )
                        .exact(format!("{} / {n}", o.exact(total))),
                    ),
            )
            .child(if o.buckets.is_empty() && (self.loading || !self.ready) {
                crate::skeleton::chart_bars("overview-period-skel", p, if o.month { 15 } else { 7 })
                    .into_any_element()
            } else if o.failed && total == 0 {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(
                        self.empty_state(
                            "overview-period-failed",
                            EmptySize::Card,
                            EmptyKind::Failed,
                            self.t("emptyStates.failed.overviewPeriodTitle"),
                        )
                        .icon("circle-alert")
                        .primary(
                            EmptyAction::new(
                                "retry-period",
                                self.t("emptyStates.tryAgain"),
                                Self::ws_click(ws, |s, _, cx| {
                                    s.refresh(crate::shell::Refresh::History, cx)
                                }),
                            )
                            .retry(self.loading),
                        ),
                    )
                    .into_any_element()
            } else if total == 0 && self.records.is_empty() && self.ready {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(
                        self.empty_state(
                            "overview-period-empty",
                            EmptySize::Card,
                            EmptyKind::FirstUse,
                            self.t("emptyStates.firstUse.overviewActivityTitle"),
                        )
                        .icon("chart-bar")
                        .primary(EmptyAction::new(
                            "period-shortcuts",
                            self.t("emptyStates.firstUse.viewShortcuts"),
                            Self::ws_click(ws, |s, _, cx| s.open_settings("shortcuts", "", cx)),
                        )),
                    )
                    .into_any_element()
            } else {
                div()
                    .hover_group("overview-period")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(dp(if dense { 2. } else { 8. }))
                    .children(points.iter().zip(bars).enumerate().map(
                        |(i, ((date, values), height))| {
                            let value = values[o.metric];
                            let last = i + 1 == points.len();
                            let color = if last { p.blue } else { p.muted };
                            let caption = o.number(value, l);
                            let desc = SharedString::from(format!("{date} · {}", o.exact(value)));
                            col()
                                .id(("bar", i))
                                .flex_1()
                                .h_full()
                                .overflow_hidden()
                                .justify_end()
                                .items_center()
                                .gap(dp(4.))
                                .rounded(dp(4.))
                                .when(value != 0, |d| d.hover(move |s| s.bg(p.hover.opacity(0.6))))
                                .when(!dense && !compact, |d| {
                                    d.child(
                                        row()
                                            .h(dp(14.))
                                            .flex_shrink_0()
                                            .justify_center()
                                            .max_w_full()
                                            .overflow_hidden()
                                            .child(
                                                p.numeric(caption, 9.5, color)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .max_w_full(),
                                            ),
                                    )
                                })
                                .child(
                                    div().flex().flex_1().w_full().min_h_0().items_end().child(
                                        div()
                                            .w_full()
                                            .h(relative(height))
                                            .min_h(dp(2.))
                                            .rounded(dp(if dense { 2. } else { 4. }))
                                            .bg(color.opacity(if value == 0 {
                                                0.15
                                            } else if last {
                                                1.
                                            } else {
                                                0.85
                                            })),
                                    ),
                                )
                                .hover_label_in("overview-period", Placement::Top, desc)
                        },
                    ))
                    .into_any_element()
            })
            .when(
                !(o.buckets.is_empty() && (self.loading || !self.ready))
                    && !(o.failed && total == 0)
                    && !(total == 0 && self.records.is_empty() && self.ready),
                |d| d.child(dates),
            )
    }

    fn recent(&self, ws: &Entity<Workspace>, rem: Pixels) -> Div {
        let p = self.p;
        let ws_list = ws.clone();
        p.card()
            .flex_1()
            .p_0()
            .overflow_hidden()
            .child(
                row()
                    .flex_shrink_0()
                    .h(dp(51.))
                    .px(dp(16.))
                    .border_b_1()
                    .border_color(p.hairline())
                    .justify_between()
                    .child(
                        label(self.t("overview.recentTitle"), 13., p.text)
                            .font_weight(FontWeight::MEDIUM)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        p.control("all")
                            .h(dp(30.))
                            .px(dp(4.))
                            .text_size(dp(12.))
                            .named(self.t("overview.recentAll"))
                            .child(self.t("overview.recentAll"))
                            .on_press(Self::ws_click(ws, |s, _, cx| s.go(Page::History, cx))),
                    ),
            )
            .when_else(
                self.records.is_empty(),
                |d| {
                    let body = if self.history_unavailable {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .p(dp(14.))
                            .child(
                                self.empty_state(
                                    "overview-recent-failed",
                                    EmptySize::Card,
                                    EmptyKind::Failed,
                                    self.t("emptyStates.failed.overviewRecentTitle"),
                                )
                                .icon("circle-alert")
                                .primary(
                                    EmptyAction::new(
                                        "retry-recent",
                                        self.t("emptyStates.tryAgain"),
                                        Self::ws_click(ws, |s, _, cx| {
                                            s.refresh(crate::shell::Refresh::History, cx)
                                        }),
                                    )
                                    .retry(self.loading),
                                ),
                            )
                            .into_any_element()
                    } else if self.loading || !self.ready {
                        let skel_rows = crate::skeleton::fill_rows(
                            (self.size.height * 0.42).max(225.),
                            RECENT_ROW_HEIGHT,
                            3,
                            10,
                        );
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(crate::skeleton::list_rows_sized(
                                "overview-recent-skel",
                                p,
                                skel_rows,
                                RECENT_ROW_HEIGHT,
                                0.,
                                false,
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .p(dp(14.))
                            .child(
                                self.empty_state(
                                    "overview-recent-empty",
                                    EmptySize::Card,
                                    EmptyKind::FirstUse,
                                    self.t("emptyStates.firstUse.recentTitle"),
                                )
                                .icon("mic")
                                .primary(EmptyAction::new(
                                    "shortcuts",
                                    self.t("emptyStates.firstUse.viewShortcuts"),
                                    Self::ws_click(ws, |s, _, cx| {
                                        s.open_settings("shortcuts", "", cx)
                                    }),
                                )),
                            )
                            .into_any_element()
                    };
                    d.child(body)
                },
                |d| {
                    d.child(
                        OverlayScroll::uniform(
                            "overview-recent-scroll",
                            p,
                            uniform_list(
                                "recent",
                                self.records.len(),
                                move |range: std::ops::Range<usize>, _, cx| {
                                    let s = ws_list.read(cx);
                                    range.map(|i| s.recent_row(&ws_list, i)).collect::<Vec<_>>()
                                },
                            )
                            .with_item_height(dp(RECENT_ROW_HEIGHT).to_pixels(rem)),
                            self.recent_scroll.clone(),
                        )
                        .surface(p.card)
                        .flex_1()
                        .min_h_0(),
                    )
                },
            )
    }
    fn recent_row(&self, ws: &Entity<Workspace>, i: usize) -> Stateful<Div> {
        let r = &self.records[i];
        let id = r.id.clone();
        let copy = id.clone();
        let copied = self.copied.as_deref() == Some(id.as_str());
        let p = self.p;
        let metadata = format!(
            "{} · {} · {}",
            self.history_stamp(r),
            self.lang.duration(r.duration_ms.unwrap_or_default()),
            self.history_style(r),
        );
        let preview = recent_preview(&r.final_text);
        let copy_button = p
            .copy_icon(
                ("copy", i),
                "copy",
                copied,
                self.t(if copied {
                    "common.copied"
                } else {
                    "common.copy"
                }),
            )
            .size(dp(26.))
            .when_else(
                preview.is_empty(),
                |d| d.opacity(0.35).cursor_default(),
                |d| d.on_press(Self::ws_click(ws, move |s, _, cx| s.copy_record(&copy, cx))),
            );
        col()
            .id(("record", i))
            .w_full()
            .h(dp(RECENT_ROW_HEIGHT))
            .justify_center()
            .gap(dp(3.))
            .px(dp(14.))
            .border_b_1()
            .border_color(p.hairline())
            .hover(move |s| s.bg(p.hover.opacity(0.65)))
            .active(move |s| s.bg(p.pressed_bg()))
            .cursor_pointer()
            .child(
                row()
                    .w_full()
                    .gap(dp(6.))
                    .items_start()
                    .child(
                        p.body(preview, 13., p.text)
                            .flex_1()
                            .min_w_0()
                            .line_height(dp(18.))
                            .line_clamp(2)
                            .text_ellipsis(),
                    )
                    .child(copy_button),
            )
            .child(p.tabular(p.truncated(metadata, 11., FontWeight::NORMAL, p.muted)))
            .on_press(Self::ws_click(ws, move |s, _, cx| {
                s.open_recent(&id, cx);
            }))
    }

    fn heatmap(
        &mut self,
        compact: bool,
        narrow: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let cfg = crate::motion::config();
        let target = f32::from(u8::from(self.overview.expanded));
        let duration = if self.overview.expanded {
            cfg.accordion_duration_ms
        } else {
            cfg.accordion_collapse_ms()
        };
        let progress =
            self.overview
                .expand_anim
                .value(target, duration, crate::motion::EASE_IN_OUT, w);
        let o = &self.overview;
        let l = self.lang;
        let p = self.p;
        let stacked = self.stack_overview();
        let large = !compact && !narrow && !stacked;
        let card_h: f32 = if large {
            256.
        } else if stacked {
            242.
        } else if compact {
            155.
        } else {
            212.
        };
        let closed_h: f32 = if compact { 34. } else { 52. };
        let expanded_h = (card_h - 24.).max(closed_h + 64.);
        let panel_h = closed_h + (expanded_h - closed_h) * progress;
        let preview_alpha = (1. - progress * 2.2).clamp(0., 1.);
        let list_alpha = ((progress - 0.12) / 0.88).clamp(0., 1.);
        let year = if o.year == 0 {
            ZonedDateTime::now().year()
        } else {
            o.year
        };
        let title_size = if large { 16. } else { 14. };
        let title = row()
            .gap(dp(space::ITEM))
            .child(
                OdometerNumber::new(
                    "overview-year-total",
                    p,
                    l.count(
                        "overview.activityCount",
                        format_compact_count(o.total.into()),
                    ),
                    title_size,
                    p.ink,
                )
                .font_weight(FontWeight::MEDIUM)
                .exact(o.total.to_string()),
            )
            .child(p.numeric(year.to_string(), title_size, p.muted));
        let stats = div()
            .flex()
            .when_else(
                large,
                |d| {
                    d.flex_col()
                        .w(dp(168.))
                        .pl(dp(18.))
                        .border_l_1()
                        .border_color(p.hairline())
                        .ml(dp(14.))
                        .justify_between()
                },
                |d| {
                    d.flex_row()
                        .gap(dp(15.))
                        .items_center()
                        .when(stacked, |d| d.w_full().justify_between())
                },
            )
            .child(
                label(
                    self.t("overview.activityYearTitle"),
                    if large { 16. } else { 12. },
                    p.ink,
                )
                .font_weight(FontWeight::MEDIUM),
            )
            .children(
                [
                    (
                        "overview.activityActiveDays",
                        l.number(o.active),
                        o.active.to_string(),
                    ),
                    (
                        "overview.activityPeakDay",
                        format_compact_count(o.peak.into()),
                        o.peak.to_string(),
                    ),
                    (
                        "overview.activityDailyAverage",
                        l.decimal(o.total as f64 / o.days.max(1) as f64),
                        format!("{} / {}", o.total, o.days.max(1)),
                    ),
                ]
                .into_iter()
                .map(|(key, value, raw)| {
                    col()
                        .child(
                            OdometerNumber::new(
                                key,
                                p,
                                value,
                                if large { 22. } else { 16. },
                                p.ink,
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .exact(raw),
                        )
                        .child(label(l.t(key), if large { 13. } else { 11. }, p.muted))
                }),
            );
        let heading = row()
            .justify_between()
            .gap(dp(8.))
            .when(stacked, |d| d.flex_col().items_start())
            .mb(dp(if large { 14. } else { 6. }))
            .child(title);
        let (heading, side) = if large {
            (heading, Some(stats))
        } else {
            (heading.child(stats), None)
        };
        let top_apps: Vec<_> = o.apps.iter().take(3).collect();
        let avatar_size = if compact { 22. } else { 26. };
        let avatar_step = avatar_size + 4.;
        let reserved_stack_w = avatar_size + 2. * avatar_step;
        let stack_w = if top_apps.is_empty() {
            0.
        } else {
            avatar_size + (top_apps.len().saturating_sub(1) as f32) * avatar_step
        };
        let preview = div()
            .relative()
            .flex_shrink_0()
            .w(dp(stack_w))
            .h(dp(avatar_size))
            .children(top_apps.iter().enumerate().map(|(idx, (app, _))| {
                let mut badge = div()
                    .absolute()
                    .top_0()
                    .left(dp(idx as f32 * avatar_step))
                    .size(dp(avatar_size))
                    .rounded_full()
                    .border_2()
                    .border_color(p.bg)
                    .bg(p.surface)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center();
                if let Some(image) = o.icons.get(app) {
                    badge = badge.child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .rounded_full(),
                    );
                } else {
                    let ch = app
                        .trim()
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "?".to_string());
                    badge = badge.child(
                        label(ch, if compact { 9.5 } else { 10.5 }, p.secondary)
                            .font_weight(FontWeight::SEMIBOLD),
                    );
                }
                badge
            }));
        let mut app_list = col()
            .absolute()
            .bottom(dp(12.))
            .left(dp(12.))
            .right(dp(if large { 197. } else { 12. }))
            .h(dp(panel_h))
            .bg(p.card)
            .border_t_1()
            .border_color(p.hairline())
            .overflow_hidden()
            .child(
                row()
                    .id("app-ranking")
                    .cursor_pointer()
                    .h(dp(closed_h))
                    .px(dp(16.))
                    .gap(dp(12.))
                    .flex_shrink_0()
                    .hover(move |d| d.bg(p.surface.opacity(0.65)))
                    .active(move |d| d.bg(p.pressed_bg()))
                    .child(
                        label(l.t("overview.activityAppsLabel"), 14., p.ink)
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .overflow_hidden(),
                    )
                    .child(
                        row()
                            .flex_shrink_0()
                            .justify_end()
                            .w(dp(reserved_stack_w))
                            .h(dp(avatar_size))
                            .when(preview_alpha > 0.01 && !top_apps.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .w(dp(stack_w))
                                        .h(dp(avatar_size))
                                        .child(crate::motion::project(
                                            preview,
                                            1.,
                                            point(
                                                px(0.),
                                                dp(-3. * progress).to_pixels(w.rem_size()),
                                            ),
                                            preview_alpha,
                                            false,
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(dp(if compact { 24. } else { 28. }))
                            .rounded_full()
                            .bg(p.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("chevDown", 15., p.muted).with_transformation(
                                Transformation::rotate(percentage(progress * 0.5)),
                            )),
                    )
                    .on_press(self.click(cx, |s, _, cx| {
                        s.overview.expanded = !s.overview.expanded;
                        cx.notify();
                    })),
            );
        if progress > 0.01 {
            let list = col()
                .w_full()
                .px(dp(8.))
                .pb(dp(8.))
                .when(o.apps.is_empty(), |d| {
                    let row_empty = if o.ranking_failed {
                        self.empty_state(
                            "overview-apps-failed",
                            EmptySize::Row,
                            EmptyKind::Failed,
                            l.t("emptyStates.failed.overviewAppsTitle"),
                        )
                        .primary(
                            EmptyAction::new(
                                "retry-apps",
                                self.t("emptyStates.tryAgain"),
                                self.click(cx, |s, _, cx| {
                                    s.refresh(crate::shell::Refresh::History, cx)
                                }),
                            )
                            .retry(self.loading),
                        )
                    } else {
                        self.empty_state(
                            "overview-apps-empty",
                            EmptySize::Row,
                            EmptyKind::FirstUse,
                            l.t("emptyStates.firstUse.overviewActivityTitle"),
                        )
                    };
                    d.child(div().flex_none().px(dp(4.)).py(dp(4.)).child(row_empty))
                })
                .children(o.apps.iter().enumerate().map(|(i, (name, count))| {
                    row()
                        .gap(dp(8.))
                        .h(dp(34.))
                        .px(dp(8.))
                        .rounded(radius::inner(radius::LG, 8.))
                        .flex_shrink_0()
                        .hover(move |d| d.bg(p.surface))
                        .child(
                            p.numeric((i + 1).to_string(), 12., p.muted)
                                .w(dp(14.))
                                .text_center(),
                        )
                        .child(if let Some(icon_img) = o.icons.get(name) {
                            img(icon_img.clone())
                                .size(dp(20.))
                                .flex_shrink_0()
                                .object_fit(ObjectFit::Contain)
                                .rounded(radius::micro())
                                .into_any_element()
                        } else {
                            let initial: SharedString = name
                                .chars()
                                .next()
                                .map(|c| c.to_uppercase().to_string())
                                .unwrap_or_default()
                                .into();
                            row()
                                .size(dp(20.))
                                .flex_shrink_0()
                                .justify_center()
                                .rounded(radius::micro())
                                .bg(p.surface)
                                .child(
                                    label(initial, 10., p.muted).font_weight(FontWeight::SEMIBOLD),
                                )
                                .into_any_element()
                        })
                        .child(
                            p.truncated(name.clone(), 13., FontWeight::NORMAL, p.text)
                                .flex_1(),
                        )
                        .child(
                            OdometerNumber::new(
                                SharedString::from(format!("overview-app-{name}")),
                                p,
                                format_compact_count((*count).into()),
                                13.,
                                p.secondary,
                            )
                            .exact(count.to_string()),
                        )
                }));
            app_list = app_list.child(crate::motion::project(
                OverlayScroll::new("ranking", p, list)
                    .surface(p.card)
                    .flex_1(),
                1.,
                point(px(0.), dp(8. * (1. - list_alpha)).to_pixels(w.rem_size())),
                list_alpha,
                false,
            ));
        }
        div()
            .flex()
            .flex_row()
            .min_w_0()
            .relative()
            .flex_shrink_0()
            .p(dp(if compact { 12. } else { 16. }))
            .rounded(radius::card())
            .h(dp(card_h))
            .bg(p.card)
            .child(
                col()
                    .flex_1()
                    .child(heading)
                    .pb(dp(if compact { 39. } else { 67. }))
                    .child(self.calendar(w, cx)),
            )
            .children(side)
            .child(app_list)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Date, HashMap, Language, Overview, build_recent_buckets, seconds_until_next_local_day,
    };
    use jiff::{Timestamp, tz::TimeZone};

    #[test]
    fn recent_previews_skip_blank_lines_and_signal_omitted_text() {
        assert_eq!(super::recent_preview("  \n  Hello  "), "Hello");
        assert_eq!(
            super::recent_preview("  明天下午三点\n讨论计划"),
            "明天下午三点…"
        );
        assert_eq!(
            super::recent_preview(&"字".repeat(181)),
            format!("{}…", "字".repeat(180))
        );
    }

    #[test]
    fn counters_keep_exact_values_when_the_unit_changes() {
        let lang = Language::new("en");
        let mut overview = Overview::default();
        assert_eq!(overview.number(980, lang), "980");
        assert_eq!(overview.number(1_234, lang), "1.2K");
        assert_eq!(overview.exact(1_234), "1234");
        overview.metric = 2;
        assert_eq!(overview.number(59_000, lang), "59s");
        assert_eq!(overview.number(60_100, lang), "1 min");
        assert_eq!(overview.exact(60_100), "60100 ms");
    }

    #[test]
    fn recent_buckets_cross_year_and_leap_day() {
        let mut activity = HashMap::new();
        let leap = Date::new(2024, 2, 29).unwrap();
        let end = Date::new(2024, 3, 10).unwrap();
        activity.insert(leap, [4, 40, 4000]);
        activity.insert(end, [2, 20, 2000]);
        let buckets = build_recent_buckets(end, &activity);
        assert_eq!(buckets.len(), 30);
        assert_eq!(buckets.first().unwrap().0, Date::new(2024, 2, 10).unwrap());
        assert_eq!(buckets.last().unwrap(), &(end, [2, 20, 2000]));
        assert!(buckets.contains(&(leap, [4, 40, 4000])));

        let new_year = Date::new(2026, 1, 10).unwrap();
        let crossed = build_recent_buckets(new_year, &HashMap::new());
        assert_eq!(crossed.first().unwrap().0, Date::new(2025, 12, 12).unwrap());
        assert_eq!(crossed.last().unwrap().0, new_year);
    }

    #[test]
    fn year_heatmap_aligns_sunday_to_saturday_and_excludes_padding() {
        let mut activity = HashMap::new();
        activity.insert(Date::new(2023, 12, 31).unwrap(), [99, 0, 0]);
        activity.insert(Date::new(2024, 2, 29).unwrap(), [5, 0, 0]);
        activity.insert(Date::new(2024, 12, 31).unwrap(), [3, 0, 0]);
        activity.insert(Date::new(2025, 1, 1).unwrap(), [88, 0, 0]);
        let mut overview = Overview::default();
        overview.populate_year_heatmap(2024, &activity);
        assert_eq!(overview.days, 366);
        assert_eq!(overview.active, 2);
        assert_eq!(overview.peak, 5);
        assert_eq!(overview.total, 8);
        assert_eq!(overview.heat.len(), 371);
        assert_eq!(
            overview.heat.first().unwrap(),
            &(Date::new(2023, 12, 31).unwrap(), 0)
        );
        assert_eq!(
            overview.heat.last().unwrap(),
            &(Date::new(2025, 1, 4).unwrap(), 0)
        );
        for (i, (day, _)) in overview.heat.iter().enumerate() {
            assert_eq!(day.weekday().to_sunday_zero_offset() as usize, i % 7);
        }

        let mut leap_2028 = Overview::default();
        leap_2028.populate_year_heatmap(2028, &HashMap::new());
        assert_eq!(leap_2028.days, 366);
        assert_eq!(leap_2028.heat.len(), 378);
        assert_eq!(
            leap_2028.heat.first().unwrap().0,
            Date::new(2027, 12, 26).unwrap()
        );
        assert_eq!(
            leap_2028.heat.last().unwrap().0,
            Date::new(2029, 1, 6).unwrap()
        );

        let mut failed = Overview {
            failed: true,
            ..Default::default()
        };
        failed.populate_year_heatmap(2024, &activity);
        assert_eq!(failed.days, 366);
        assert!(failed.heat.is_empty());
    }

    #[test]
    fn seconds_until_next_local_day_tracks_actual_midnight_across_dst() {
        let ny = TimeZone::get("America/New_York").expect("ny tz");
        let spring = "2024-03-10T05:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(ny.clone());
        assert_eq!(seconds_until_next_local_day(&spring), 22 * 3600 + 1800);

        let fall_first = "2024-11-03T04:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(ny.clone());
        assert_eq!(seconds_until_next_local_day(&fall_first), 24 * 3600 + 1800);

        let fall_second = "2024-11-03T06:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(ny);
        assert_eq!(seconds_until_next_local_day(&fall_second), 22 * 3600 + 1800);

        let havana = TimeZone::get("America/Havana").expect("havana tz");
        let midnight_gap = "2024-03-10T04:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(havana.clone());
        assert_eq!(seconds_until_next_local_day(&midnight_gap), 1800);

        let midnight_fold = "2024-11-03T03:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(havana);
        assert_eq!(seconds_until_next_local_day(&midnight_fold), 1800);

        let near_midnight = "2026-06-15T23:59:59.9Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(TimeZone::UTC);
        assert_eq!(seconds_until_next_local_day(&near_midnight), 0);
    }
}
