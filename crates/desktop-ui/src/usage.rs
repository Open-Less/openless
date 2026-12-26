use crate::{overview::local_time, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use jiff::{Span, ZonedDateTime, civil::Date};
use openless_core::{
    HistorySource,
    usage_ledger::{CacheInputAccounting, ServiceKind, ServicePurpose, UsageRecord},
};
use std::collections::BTreeMap;

pub struct Usage {
    tab: usize,
    days: usize,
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
            loading: false,
            again: false,
            data: Report::default(),
            error: None,
        }
    }
}

#[derive(Default)]
struct Totals {
    calls: usize,
    counts: [usize; 5],
    sum: [u128; 5],
    cached: u128,
    comparable: u128,
    samples: usize,
}
impl Totals {
    fn add(&mut self, r: &UsageRecord) {
        self.calls += 1;
        for (i, n) in [
            r.input_tokens,
            r.output_tokens,
            r.cached_input_tokens,
            r.cache_write_input_tokens,
            r.synthesized_characters,
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(n) = n {
                self.counts[i] += 1;
                self.sum[i] += n as u128;
            }
        }
        if matches!(r.kind, ServiceKind::Llm | ServiceKind::Multimodal)
            && let (Some(input), Some(cached)) = (r.input_tokens, r.cached_input_tokens)
        {
            let full = match r.input_accounting {
                Some(CacheInputAccounting::Inclusive) => input as u128,
                Some(CacheInputAccounting::ExcludesCache)
                    if r.cache_write_input_tokens.is_some() =>
                {
                    input as u128
                        + cached as u128
                        + r.cache_write_input_tokens.unwrap_or_default() as u128
                }
                _ => return,
            };
            if full > 0 && cached as u128 <= full {
                self.cached += cached as u128;
                self.comparable += full;
                self.samples += 1;
            }
        }
    }
    fn metric(&self, i: usize) -> String {
        if self.counts[i] == 0 {
            return "—".into();
        }
        let n = self.sum[i];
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
    fn percent(&self) -> String {
        if self.comparable == 0 {
            "—".into()
        } else {
            format!("{:.1}%", self.cached as f64 * 100. / self.comparable as f64)
        }
    }
}
#[derive(Default)]
struct Report {
    loaded_days: usize,
    stages: [usize; 3],
    duration: Option<u64>,
    totals: Totals,
    missed: u64,
    days: Vec<(Date, usize)>,
    models: BTreeMap<String, Totals>,
    purpose: BTreeMap<(&'static str, String), Totals>,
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
            for r in records
                .iter()
                .filter(|r| (from..=to).contains(&r.occurred_at_ms))
            {
                data.totals.add(r);
                let key = [
                    r.service.as_deref().or(r.provider.as_deref()),
                    r.channel.as_deref(),
                    r.model.as_deref(),
                    r.protocol.as_deref(),
                ]
                .into_iter()
                .flatten()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                data.models.entry(key.clone()).or_default().add(r);
                data.purpose
                    .entry((purpose(r.purpose), key))
                    .or_default()
                    .add(r);
            }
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
            segments
                .item(
                    ("days", n),
                    self.t(&format!("overview.period.last{n}Days")),
                    u.days == n,
                )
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
        if u.loading && d.days.is_empty() && d.purpose.is_empty() {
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
                        96.,
                        14.,
                        14.,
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
            return page.child(self.service_report());
        }
        let mut content = col()
            .id(("usage", u.tab))
            .gap(dp(12.))
            .overflow_y_scroll()
            .flex_1();
        if u.tab == 1 {
            if d.purpose.is_empty() {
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
            for ((purpose, model), data) in &d.purpose {
                content = content.child(
                    p.card()
                        .gap(dp(13.))
                        .flex_shrink_0()
                        .child(
                            row()
                                .gap(dp(10.))
                                .child(p.badge(self.t(purpose)).bg(p.subtle).text_color(p.blue))
                                .child(
                                    p.truncated(model.clone(), 13., FontWeight::NORMAL, p.ink)
                                        .flex_1(),
                                ),
                        )
                        .child(
                            div()
                                .grid()
                                .grid_cols(if compact { 3 } else { 5 })
                                .w_full()
                                .gap(dp(8.))
                                .children(
                                    [
                                        "ledger.input",
                                        "ledger.output",
                                        "ledger.reads",
                                        "ledger.writes",
                                        "ledger.rate",
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, key)| {
                                        let (value, count) = if i == 4 {
                                            (data.percent(), data.samples)
                                        } else {
                                            (data.metric(i), data.counts[i])
                                        };
                                        col()
                                            .flex_1()
                                            .child(paragraph(self.t(key), 12., p.muted))
                                            .child(
                                                p.numeric(value, 17., p.ink)
                                                    .font_weight(FontWeight::SEMIBOLD),
                                            )
                                            .child(p.numeric(
                                                format!("{count}/{}", data.calls),
                                                11.,
                                                p.muted,
                                            ))
                                    }),
                                ),
                        ),
                );
            }
            return page.child(content);
        }
        let metrics = [
            ("asr", "mic", d.stages[0].to_string()),
            ("llm", "sparkle", d.stages[1].to_string()),
            ("omni", "layout", d.stages[2].to_string()),
            ("tts", "play", d.totals.metric(4)),
            ("input", "download", d.totals.metric(0)),
            ("output", "upload", d.totals.metric(1)),
            ("rate", "bolt", d.totals.percent()),
            (
                "duration",
                "clock",
                d.duration
                    .map_or_else(|| "—".to_owned(), |ms| self.lang.duration(ms).to_string()),
            ),
        ];
        content = content.child(
            div()
                .grid()
                .grid_cols(if compact { 2 } else { 4 })
                .w_full()
                .gap(dp(14.))
                .flex_shrink_0()
                .children(metrics.iter().map(|(key, glyph, value)| {
                    p.card()
                        .w_full()
                        .h_full()
                        .min_h(dp(96.))
                        .justify_between()
                        .gap(dp(9.))
                        .child(
                            row()
                                .gap(dp(7.))
                                .items_start()
                                .child(icon(glyph, 14., p.secondary).mt(dp(2.)))
                                .child(
                                    paragraph(self.t(&format!("ledger.{key}")), 12., p.secondary)
                                        .flex_1()
                                        .line_clamp(2)
                                        .text_ellipsis(),
                                ),
                        )
                        .child(
                            row()
                                .justify_between()
                                .gap(dp(6.))
                                .min_w_0()
                                .child(
                                    p.numeric(value.clone(), 22., p.ink)
                                        .min_w_0()
                                        .overflow_hidden()
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .when(*key == "rate", |d1| {
                                    d1.child(
                                        p.numeric_badge(
                                            format!("{}/{}", d.totals.samples, d.totals.calls),
                                            38.,
                                        ),
                                    )
                                }),
                        )
                })),
        );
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
                    .child(p.numeric_badge(self.lang.count("ledger.peak", peak), 78.)),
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
    fn service_report(&self) -> Div {
        let d = &self.usage.data;
        let p = self.p;
        let mut models = d.models.iter().collect::<Vec<_>>();
        models.sort_by_key(|(_, t)| std::cmp::Reverse((t.samples, t.calls)));
        let mut calls = d.calls.iter().collect::<Vec<_>>();
        calls.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let total = d.calls.values().sum::<usize>();
        let panel = |key: &'static str| {
            p.card()
                .flex_1()
                .gap(dp(14.))
                .child(label(self.t(key), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
        };
        let left = panel("ledger.cache").child(
            col()
                .id("models")
                .overflow_y_scroll()
                .gap(dp(10.))
                .when(models.is_empty(), |d| {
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
                    col()
                        .gap(dp(4.))
                        .p(dp(12.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.bg)
                        .flex_shrink_0()
                        .child(paragraph(
                            if key.is_empty() {
                                self.t("ledger.unknown")
                            } else {
                                key.clone().into()
                            },
                            13.,
                            p.text,
                        ))
                        .child(
                            row()
                                .justify_between()
                                .child(p.numeric(t.percent(), 17., p.ink))
                                .child(p.numeric(
                                    format!("{}/{}", t.samples, t.calls),
                                    12.,
                                    p.muted,
                                )),
                        )
                })),
        );
        let right = panel("ledger.calls").child(
            col()
                .id("calls")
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
                                .justify_between()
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
        div()
            .flex()
            .gap(dp(16.))
            .min_h_0()
            .flex_1()
            .child(left)
            .child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::{Date, build_usage_days, usage_day_index};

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
}
