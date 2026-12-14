use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone};
use super::{Desktop, Page};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use gpui::{
    Animation, AnimationExt, ClipboardItem, Context, Div, FontWeight, Stateful, Window, div,
    prelude::*, px, relative, rgb, uniform_list,
};
use gpui_component::scroll::ScrollableElement;
use gpui_component::tooltip::Tooltip;
use openless_core::{DictationSession, PolishMode};

impl Desktop {
    pub(super) fn language(&self) -> String {
        let locale = if self.settings.locale == "system" {
            sys_locale::get_locale().unwrap_or_default()
        } else {
            self.settings.locale.clone()
        };
        locale
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    fn number(&self, value: u64) -> String {
        let digits = value.to_string();
        let delimiter = match self.language().as_str() {
            "de" | "es" => '.',
            "fr" => '\u{202f}',
            _ => ',',
        };
        let mut result = String::new();
        for (i, digit) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                result.push(delimiter);
            }
            result.push(digit);
        }
        result
    }

    fn decimal(&self, value: f64) -> String {
        let value = format!("{value:.1}");
        match self.language().as_str() {
            "fr" | "es" | "de" => value.replace('.', ","),
            _ => value,
        }
    }

    pub(super) fn duration(&self, millis: f64) -> String {
        if millis <= 0. {
            return "—".into();
        }
        let seconds = millis / 1000.;
        if seconds < 60. {
            return self
                .t("common.durationSeconds")
                .replace("{{value}}", &self.decimal(seconds));
        }
        let seconds = seconds as u64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }

    fn metric_value(&self, value: u64) -> String {
        if self.metric != 2 || value == 0 {
            return self.number(value);
        }
        let seconds = (value + 500) / 1000;
        let minutes = seconds / 60;
        if seconds < 60 {
            self.t("common.durationSeconds")
                .replace("{{value}}", &self.number(seconds))
        } else if minutes < 60 {
            self.t("overview.period.minutes")
                .replace("{{value}}", &self.number(minutes))
        } else {
            self.t("overview.period.hoursMinutes")
                .replace("{{hours}}", &self.number(minutes / 60))
                .replace("{{minutes}}", &self.number(minutes % 60))
        }
    }

    pub(super) fn day_label(&self, date: NaiveDate) -> String {
        match self.language().as_str() {
            "zh" | "ja" => date.format("%Y年%-m月%-d日").to_string(),
            "ko" => date.format("%Y. %-m. %-d.").to_string(),
            "de" => date.format("%d.%m.%Y").to_string(),
            "fr" | "es" => date.format("%d/%m/%Y").to_string(),
            _ => date.format("%b %-d, %Y").to_string(),
        }
    }

    pub(super) fn session_time(&self, session: &DictationSession) -> String {
        DateTime::parse_from_rfc3339(&session.created_at)
            .map(|date| date.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|_| "—".into())
    }

    pub(super) fn mode_label(&self, mode: PolishMode) -> String {
        self.t(match mode {
            PolishMode::Raw => "style.modes.raw.name",
            PolishMode::Light => "style.modes.light.name",
            PolishMode::Structured => "style.modes.structured.name",
            PolishMode::Formal => "style.modes.formal.name",
        })
    }

    pub(super) fn copy_record(
        &self,
        entry: &DictationSession,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let copied = self.copied_row.as_ref() == Some(&entry.id);
        let text = if entry.final_text.trim().is_empty() {
            entry.raw_transcript.clone()
        } else {
            entry.final_text.clone()
        };
        let id = entry.id.clone();
        self.icon_button(
            "copy",
            if copied { "check" } else { "copy" },
            self.t(if copied {
                "common.copied"
            } else {
                "common.copy"
            }),
            cx,
            move |view, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                view.copied_row = Some(id.clone());
                cx.notify();
                let id = id.clone();
                cx.spawn(async move |view, cx| {
                    gpui::Timer::after(std::time::Duration::from_millis(1500)).await;
                    let _ = view.update(cx, |view, cx| {
                        if view.copied_row.as_ref() == Some(&id) {
                            view.copied_row = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            },
        )
    }

    pub(super) fn dashboard(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let today = Local::now().date_naive();
        let width = f32::from(window.viewport_size().width) / s;
        let content = width - if width < 720. { 60. } else { 226. } - 48.;
        let height = f32::from(window.viewport_size().height) / s
            - if cfg!(target_os = "macos") { 62. } else { 32. };
        let narrow = content < 480.;
        let compact = height < 600. || (content < 956. && height <= 740.);
        let side_stats = content >= 956. && height >= 600.;
        let mut lower = div()
            .flex()
            .flex_1()
            .min_h(px(if compact { 165. } else { 248. } * s))
            .gap(px(16. * s));
        if narrow {
            lower = lower.flex_col().min_h(px(520. * s));
        }
        let columns = if compact { 7. } else { 5. };
        let chart = self
            .period_chart(today, compact, cx)
            .when(!narrow, |chart| {
                chart.w(px(((content + 16.) * columns / 12. - 16.) * s))
            })
            .when(narrow, |chart| chart.flex_1());
        let recent_width = if narrow {
            content
        } else {
            (content + 16.) * (12. - columns) / 12. - 16.
        };
        lower = lower.child(chart).child(self.recent(recent_width * s, cx));
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .id("overview-scroll")
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .pb(px(24. * s))
                    .gap(px(8. * s))
                    .child(self.today_metrics(narrow, compact))
                    .child(lower)
                    .when(
                        self.backend
                            .get_preferences()
                            .show_overview_activity_heatmap,
                        |column| column.child(self.heatmap(today, content, side_stats, compact, cx)),
                    ),
            )
            .vertical_scrollbar(&self.page_scroll)
    }

    fn today_metrics(&self, narrow: bool, compact: bool) -> Div {
        let s = self.scale();
        let (count, chars, millis) = self.data.today;
        let items = [
            (
                "hash",
                "overview.metricChars",
                self.number(chars as u64),
                self.t("overview.metricSegments")
                    .replace("{{count}}", &count.to_string()),
            ),
            (
                "mic",
                "overview.metricDuration",
                self.duration(millis as f64),
                String::new(),
            ),
            (
                "clock",
                "overview.metricAvg",
                self.duration(millis as f64 / count.max(1) as f64),
                self.t(if count == 0 {
                    "overview.metricNoData"
                } else {
                    "overview.metricAvgTrend"
                }),
            ),
            (
                "bolt",
                "overview.metricTotal",
                self.number(self.data.history.len() as u64),
                self.t("overview.metricTotalTrend"),
            ),
        ];
        let mut rows = div().flex().flex_col().gap(px(8. * s)).flex_shrink_0();
        for group in items.chunks(if narrow { 2 } else { 4 }) {
            let mut row = self.row().gap(px(16. * s));
            for &(icon, label, ref value, ref trend) in group {
                row = row.child(
                    self.card()
                        .flex_1()
                        .h(px(if compact { 104. } else { 114. } * s))
                        .when(compact, |card| card.py(px(9. * s)).px(px(12. * s)))
                        .gap_0()
                        .justify_between()
                        .child(
                            self.row()
                                .gap(px(6. * s))
                                .text_color(self.colors.subtle)
                                .text_size(px(if compact { 13. } else { 14. } * s))
                                .line_height(px(if compact { 17. } else { 20. } * s))
                                .child(
                                    crate::assets::icon(icon)
                                        .size(px(14. * s))
                                        .flex_shrink_0(),
                                )
                                .child(div().flex_1().min_w_0().line_clamp(2).child(self.t(label))),
                        )
                        .child(
                            div()
                                .text_size(px(if compact { 22. } else { 24. } * s))
                                .line_height(px(if compact { 25. } else { 28. } * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .child(value.clone()),
                        )
                        .child(
                            self.label(trend.clone())
                                .text_size(px(11.5 * s))
                                .line_height(px(15. * s))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(self.colors.ink_4),
                        ),
                );
            }
            rows = rows.child(row);
        }
        rows
    }

    fn segments(&self, period: bool, compact: bool, cx: &Context<Self>) -> Div {
        let options: &[(usize, &str)] = if period {
            &[
                (7, "overview.period.last7Days"),
                (30, "overview.period.last30Days"),
            ]
        } else {
            &[
                (0, "overview.metricName.count"),
                (1, "overview.metricName.chars"),
                (2, "overview.metricName.duration"),
            ]
        };
        let mut group = self.segmented_track().flex_nowrap();
        for &(value, key) in options {
            let active = value == if period { self.period } else { self.metric };
            group = group.child(self.segmented_option(
                key,
                self.t(key),
                None,
                active,
                compact,
                cx,
                move |view, _, cx| {
                    if period {
                        view.period = value;
                    } else {
                        view.metric = value;
                    }
                    cx.notify();
                },
            ));
        }
        group
    }

    fn period_chart(&self, today: NaiveDate, compact: bool, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let dense = self.period > 7;
        let buckets: Vec<_> = (0..self.period)
            .rev()
            .map(|offset| {
                let day = today - Duration::days(offset as i64);
                let value = self
                    .data
                    .activity
                    .get(&day)
                    .map_or(0, |stats| match self.metric {
                        0 => u64::from(stats.count),
                        1 => stats.chars,
                        _ => stats.duration_ms,
                    });
                (day, value)
            })
            .collect();
        let total = buckets.iter().map(|(_, n)| n).sum::<u64>();
        let high = buckets.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1);
        let average = (total as f64 / self.period as f64).round() as u64;
        let mut plot = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(if dense { 2. } else { 8. } * s));
        let mut dates = self
            .row()
            .justify_between()
            .mt(px(if compact { 4. } else { 8. } * s))
            .text_size(px(10. * s))
            .line_height(px(15. * s))
            .text_color(self.colors.faint);
        let weekdays = match self.language().as_str() {
            "zh" => ["日", "一", "二", "三", "四", "五", "六"],
            "ja" => ["日", "月", "火", "水", "木", "金", "土"],
            "ko" => ["일", "월", "화", "수", "목", "금", "토"],
            "fr" => ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
            "es" => ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
            "de" => ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
            _ => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        };
        for (i, (day, value)) in buckets.into_iter().enumerate() {
            let ratio = value as f32 / high as f32;
            let label = self.metric_value(value);
            let hint = format!("{} · {}", self.day_label(day), label);
            let color = if day == today {
                self.colors.accent
            } else {
                self.colors.bar
            };
            let base_bar = div()
                .w_full()
                .min_h(px(2. * s))
                .rounded(px(if dense { 2. } else { 4. } * s))
                .bg(color);
            let bar: gpui::AnyElement = if value == 0 {
                base_bar.h_full().into_any_element()
            } else {
                let transition = Animation::new(std::time::Duration::from_millis(180))
                    .with_easing(gpui::ease_out_quint());
                base_bar
                    .with_animation(
                        ("bar", i + self.period * 10 + self.metric * 1000),
                        transition,
                        move |bar, t| bar.h(relative(t)),
                    )
                    .into_any_element()
            };
            let mut spacer = div().flex_1().min_h_0();
            spacer.style().flex_grow = Some(1. - ratio);
            let mut track = div()
                .flex()
                .flex_col()
                .justify_end()
                .flex_1()
                .min_h(px(2. * s));
            track.style().flex_grow = Some(ratio);
            plot = plot.child(
                div()
                    .id(("bucket", i))
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .hover(|style| style.opacity(0.78))
                    .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                    .child(spacer)
                    .when(!dense, |col| {
                        col.child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_center()
                                .text_color(if day == today {
                                    color
                                } else {
                                    self.colors.faint
                                })
                                .text_size(px(10. * s))
                                .line_height(px(15. * s))
                                .mb(px(4. * s))
                                .child(label),
                        )
                    })
                    .child(track.child(bar)),
            );
            if !dense {
                dates = dates.child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_center()
                        .child(weekdays[day.weekday().num_days_from_sunday() as usize]),
                );
            } else if [0, (self.period - 1) / 2, self.period - 1].contains(&i) {
                dates = dates.child(day.format("%-m/%-d").to_string());
            }
        }
        self.card()
            .when(compact, |c| c.p(px(8. * s)).gap(px(4. * s)))
            .min_h_0()
            .overflow_hidden()
            .child(
                self.row()
                    .justify_between()
                    .flex_wrap()
                    .when(compact, |r| r.gap(px(4. * s)))
                    .child(self.segments(true, compact, cx))
                    .child(self.segments(false, compact, cx)),
            )
            .child(
                div()
                    .when(compact, |row| row.flex().items_center().gap(px(10. * s)))
                    .child(
                        div()
                            .text_size(px(if compact { 22. } else { 26. } * s))
                            .line_height(px(28.6 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.metric_value(total)),
                    )
                    .child(
                        self.label(
                            self.t("overview.period.dailyAverage")
                                .replace("{{value}}", &self.metric_value(average)),
                        )
                        .mt(px(5. * s))
                        .line_height(px(18. * s))
                        .text_color(self.colors.faint),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(plot)
                    .child(dates),
            )
    }

    fn recent(&self, width: f32, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let header = self
            .row()
            .justify_between()
            .px(px(16. * s))
            .h(px(51. * s))
            .flex_shrink_0()
            .text_color(self.colors.secondary)
            .text_size(px(14.5 * s))
            .font_weight(FontWeight::MEDIUM)
            .border_b_1()
            .border_color(self.colors.line)
            .child(self.t("overview.recentTitle"))
            .child(self.link("recent-all", "overview.recentAll", Page::History, cx));
        let panel = self
            .card()
            .p_0()
            .gap_0()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(header);
        if self.data.history.is_empty() {
            if self.loading {
                return panel.child(self.label(self.t("common.loading")).p_4());
            }
            let action = self.ol_button(
                "first-use-shortcuts",
                self.t("emptyStates.firstUse.viewShortcuts"),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                |view, window, cx| {
                    view.section = "shortcuts";
                    view.detail = None;
                    view.navigate(Page::Settings, window, cx);
                },
            );
            return panel.child(
                div()
                    .w_full()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8. * s))
                    .px(px(16. * s))
                    .py(px(10. * s))
                    .child(
                        div()
                            .size(px(32. * s))
                            .rounded(px(10. * s))
                            .bg(self.colors.blue_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                crate::assets::icon("mic")
                                    .size(px(15. * s))
                                    .text_color(self.colors.blue),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(14. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(self.colors.ink_2)
                            .text_center()
                            .child(self.t("emptyStates.firstUse.recentTitle")),
                    )
                    .child(action),
            );
        }
        panel.child(
            uniform_list(
                "recent",
                self.data.history.len(),
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            view.data.history.get(i).map(|entry| {
                                let time = view.session_time(entry);
                                let duration =
                                    view.duration(entry.duration_ms.unwrap_or_default() as f64);
                                div()
                                    .id(("recent-row", i))
                                    .w(px(width))
                                    .overflow_hidden()
                                    .flex()
                                    .gap(px(12. * s))
                                    .h(px(74.5 * s))
                                    .px(px(16. * s))
                                    .py(px(12. * s))
                                    .border_b(px(0.5))
                                    .border_color(view.colors.line_soft)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_start()
                                            .min_w(px(60. * s))
                                            .flex_shrink_0()
                                            .gap(px(4. * s))
                                            .child(
                                                view.label(time)
                                                    .font_family("monospace")
                                                    .text_size(px(12.5 * s)),
                                            )
                                            .child(view.pill(
                                                view.mode_label(entry.mode),
                                                PillTone::Default,
                                                PillSize::Sm,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .line_clamp(2)
                                            .overflow_hidden()
                                            .text_color(view.colors.secondary)
                                            .text_size(px(14. * s))
                                            .line_height(px(21.7 * s))
                                            .child({
                                                let body = if entry.final_text.trim().is_empty() {
                                                    entry.raw_transcript.as_str()
                                                } else {
                                                    entry.final_text.as_str()
                                                };
                                                body.replace(['\r', '\n'], " ")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .flex_shrink_0()
                                            .gap(px(6. * s))
                                            .child(
                                                view.label(duration)
                                                    .text_color(view.colors.faint)
                                                    .font_family("monospace"),
                                            )
                                            .child(view.copy_record(entry, cx)),
                                    )
                            })
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0()
            .w_full(),
        )
    }

    fn heatmap(
        &self,
        today: NaiveDate,
        width: f32,
        side_stats: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let s = self.scale();
        let year = today.year();
        let first = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
        let last = NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
        let start = first - Duration::days(first.weekday().num_days_from_sunday() as i64);
        let weeks = ((last - start).num_days() / 7 + 1) as usize;
        let mut total = 0u64;
        let mut peak = 0;
        let mut active = 0;
        for (_, day) in self.data.activity.range(first..=last) {
            total += u64::from(day.count);
            active += u64::from(day.count > 0);
            peak = peak.max(day.count);
        }
        let aside = if side_stats { 168. } else { 0. };
        let step = ((width - aside - 44.) / weeks as f32).clamp(4., 14.);
        let size = step * 11. / 14.;
        let mut grid = div().flex().justify_center().gap(px((step - size) * s));
        let language = self.language();
        for week in 0..weeks {
            let sunday = start + Duration::weeks(week as i64);
            let month = sunday + Duration::days(6);
            let mut column = div().flex().flex_col().gap(px((step - size) * s));
            let month_text = if month.day() <= 7 && month.year() == year {
                match language.as_str() {
                    "zh" | "ja" => format!("{}月", month.month()),
                    "ko" => format!("{}월", month.month()),
                    _ => month.format("%b").to_string(),
                }
            } else {
                String::new()
            };
            column = column.child(
                div().relative().h(px(16. * s)).w(px(size * s)).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .whitespace_nowrap()
                        .text_size(px(10. * s))
                        .text_color(self.colors.faint)
                        .child(month_text),
                ),
            );
            for weekday in 0..7 {
                let index = week * 7 + weekday;
                let date = sunday + Duration::days(weekday as i64);
                let count = self
                    .data
                    .activity
                    .get(&date)
                    .filter(|_| date.year() == year)
                    .map_or(0, |day| day.count);
                let level = (u64::from(count) * 4).div_ceil(u64::from(peak.max(1))) as usize;
                let hint = format!(
                    "{} · {}",
                    self.day_label(date),
                    self.t("overview.activityCount")
                        .replace("{{count}}", &count.to_string())
                );
                column = column.child(
                    div()
                        .id(("day", index))
                        .size(px(size * s))
                        .rounded(px(2.6 * s))
                        .bg(rgb(self.colors.heat[level]))
                        .when(date.year() == year, |cell| {
                            cell.hover(|style| style.opacity(0.68))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(hint.clone()).build(window, cx)
                                })
                        }),
                );
            }
            grid = grid.child(column);
        }
        let mut summary = div()
            .flex()
            .when(side_stats, |r| r.flex_col().w(px(aside * s)))
            .when(!side_stats, |r| r.items_center().max_w(relative(0.72)))
            .flex_shrink_0()
            .border_l_1()
            .border_color(self.colors.line)
            .pl(px(18. * s))
            .gap(px(12. * s))
            .child(
                div()
                    .text_size(px(if side_stats { 16. } else { 12. } * s))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.t("overview.activityYearTitle")),
            );
        let mut stats = div()
            .flex()
            .when(side_stats, |r| r.flex_col().flex_1())
            .gap(px(12. * s))
            .justify_between();
        for (key, value) in [
            ("overview.activityActiveDays", self.number(active)),
            ("overview.activityPeakDay", self.number(peak.into())),
            (
                "overview.activityDailyAverage",
                self.decimal(total as f64 / last.ordinal() as f64),
            ),
        ] {
            stats = stats.child(
                div()
                    .child(
                        div()
                            .text_size(px(if side_stats { 22. } else { 18. } * s))
                            .line_height(px(if side_stats { 27. } else { 22. } * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                    .child(
                        self.label(self.t(key))
                            .text_size(px(if side_stats { 13. } else { 11. } * s))
                            .whitespace_nowrap(),
                    ),
            );
        }
        summary = summary.child(stats);
        let title = format!(
            "{} · {year}",
            self.t("overview.activityCount")
                .replace("{{count}}", &total.to_string())
        );
        let heading = div()
            .pl(px(4. * s))
            .text_size(px(17. * s))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .flex_shrink_0()
            .child(title);
        let mut left = div().flex().flex_1().min_w_0().flex_col().justify_between();
        let mut panel = self
            .card()
            .border_1()
            .border_color(self.colors.line)
            .flex_row()
            .flex_shrink_0()
            .h(px(if side_stats {
                256.
            } else if compact {
                216.
            } else {
                238.
            } * s))
            .pl(px(12. * s));
        if side_stats {
            if !self.show_apps {
                left = left.child(heading).child(grid);
            }
            panel = panel
                .child(left.child(self.app_ranking(compact, cx)))
                .child(summary);
        } else {
            if !self.show_apps {
                left = left
                    .child(
                        self.row()
                            .justify_between()
                            .gap(px(8. * s))
                            .child(heading.text_size(px(14. * s)))
                            .child(summary),
                    )
                    .child(grid);
            }
            panel = panel
                .pt(px(12. * s))
                .pb(px(10. * s))
                .child(left.child(self.app_ranking(compact, cx)));
        }
        panel
    }

    fn app_icon(&self, name: &str) -> gpui::AnyElement {
        if let Some(path) = self.data.app_icons.get(name) {
            return gpui::img(path.clone())
                .size(px(22. * self.scale()))
                .into_any_element();
        }
        div()
            .text_center()
            .child(name.chars().take(1).collect::<String>())
            .into_any_element()
    }

    fn app_ranking(&self, compact: bool, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let colors = self.colors;
        let mut toggle = self
            .row()
            .id("toggle-apps")
            .tab_index(0)
            .cursor_pointer()
            .h(px(if compact { 44. } else { 52. } * s))
            .px(px(16. * s))
            .flex_shrink_0()
            .rounded(px(16. * s))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.line)
            .hover(move |style| style.bg(colors.active))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(14. * s))
                    .child(self.t("overview.activityAppsLabel")),
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.show_apps ^= true;
                cx.notify();
            }));
        if !self.show_apps {
            let mut icons = self.row().gap_0();
            for (i, (name, _)) in self.data.apps.iter().take(3).enumerate() {
                let hint = name.clone();
                icons = icons.child(
                    div()
                        .id(("app-initial", i))
                        .size(px(23. * s))
                        .rounded(px(8. * s))
                        .border_1()
                        .border_color(colors.card)
                        .bg(colors.active)
                        .text_center()
                        .line_height(px(23. * s))
                        .text_size(px(12. * s))
                        .overflow_hidden()
                        .child(self.app_icon(name))
                        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx)),
                );
            }
            toggle = toggle.child(icons);
        }
        toggle =
            toggle.child(
                div()
                    .rounded_full()
                    .size(px(24. * s))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(colors.line_strong)
                    .text_color(colors.ink_3)
                    .child(crate::assets::icon("chevDown").size(px(14. * s)).rotate(
                        gpui::radians(if self.show_apps {
                            std::f32::consts::PI
                        } else {
                            0.
                        }),
                    )),
            );
        let mut panel = div()
            .flex()
            .flex_col()
            .rounded(px(16. * s))
            .bg(colors.surface.opacity(0.54))
            .child(toggle);
        if self.show_apps {
            let mut rows = div()
                .flex()
                .flex_col()
                .flex_1()
                .px(px(16. * s))
                .justify_around();
            if self.data.apps.is_empty() {
                rows = rows.child(self.label(self.t(if self.data.apps_failed {
                    "overview.activityAppsError"
                } else {
                    "overview.metricNoData"
                })));
            }
            let max = self.data.apps.first().map_or(1, |(_, n)| (*n).max(1));
            for (name, n) in &self.data.apps {
                rows = rows.child(
                    self.row()
                        .child(self.app_icon(name))
                        .child(
                            div()
                                .w(relative(0.33))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(6. * s))
                                .rounded_full()
                                .bg(colors.active)
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(colors.accent)
                                        .w(relative(*n as f32 / max as f32)),
                                ),
                        )
                        .child(
                            self.label(self.number((*n).into()))
                                .w(px(52. * s))
                                .text_right(),
                        ),
                );
            }
            panel = panel.flex_1().child(rows.with_animation(
                "rankings",
                Animation::new(std::time::Duration::from_millis(180)),
                |rows, t| rows.opacity(t),
            ));
        }
        panel
    }
}
