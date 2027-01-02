use super::*;
use lifecycle::{LifecycleCommand, Permission, PermissionStatus};
use openless_desktop_ui_kit::Column;

pub(super) fn compact(value: u64) -> String {
    if value < 1000 {
        return value.to_string();
    }
    let units = ["K", "M", "B", "T"];
    let mut scaled = value as f64 / 1000.;
    for unit in units {
        if scaled < 999.95 {
            let number = format!("{scaled:.1}");
            return format!("{}{unit}", number.trim_end_matches(".0"));
        }
        scaled /= 1000.;
    }
    format!("{value:.1e}")
}

fn duration(u: &Ui, ms: u64) -> String {
    if ms == 0 {
        return "—".into();
    }
    let (key, divisor) = if ms < 60_000 {
        ("common.durationSeconds", 1_000.)
    } else {
        ("common.durationMinutes", 60_000.)
    };
    u.fmt(
        key,
        &[("value", u.env.resources.decimal(ms as f64 / divisor))],
    )
}
pub(crate) fn elapsed(u: &Ui, ms: u64) -> String {
    if ms < 60_000 {
        duration(u, ms)
    } else {
        format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
    }
}
fn metric(day: &ActivityBucket, index: usize) -> u64 {
    match index {
        0 => day.dictation_count,
        1 => day.word_count,
        _ => day.duration.as_millis() as u64,
    }
}
impl Desktop {
    pub(crate) fn record_style(&self, u: &Ui, item: &DictationRecord) -> String {
        let pack = item.pipeline.style_name.clone();
        match item.source {
            RecordSource::SelectionVoiceEdit => u.t("history.selectionVoiceEdit"),
            RecordSource::VoiceEdit => u.t("history.voiceEdit"),
            RecordSource::SelectionPolish => pack.map_or_else(
                || u.t("history.selectionPolish"),
                |name| u.fmt("history.selectionPolishStyle", &[("style", name)]),
            ),
            _ => pack.unwrap_or_else(|| u.t("style.modes.raw.name")),
        }
    }
    fn overview_header(&self, u: &Ui) -> Control {
        let (_, recognition, polish) = self.metrics.archive.unwrap_or_default();
        let mut actions = Vec::new();
        for &(permission, status) in &self.permissions {
            if !matches!(
                permission,
                Permission::Microphone | Permission::DocumentAccess
            ) || matches!(
                status,
                PermissionStatus::Granted | PermissionStatus::NotRequired
            ) {
                continue;
            }
            let key = crate::guide::permission_label(u, permission);
            let glyph = if permission == Permission::Microphone {
                "mic"
            } else {
                "shield"
            };
            actions.push(
                u.icon(("grant", key), key, glyph, move |d| {
                    d.lifecycle(LifecycleCommand::RequestPermission(permission))
                })
                .size(32., 32.)
                .style(|l| l.tint = Some(u.p.red))
                .tooltip(if permission == Permission::DocumentAccess {
                    [u.t(key), u.t(crate::guide::access_hint(u))].join("\n")
                } else {
                    u.t(key)
                }),
            );
        }
        let status = |key: &'static str, icon: &str, ready: bool| {
            let color = if ready { u.p.green } else { u.p.muted };
            let dot = u
                .row(vec![])
                .size(7., 7.)
                .fill(color)
                .round(4.)
                .style(|l| l.position = Some([Some(5.), Some(5.), None, None]));
            let role = match icon {
                "mic" => providers::ProviderRole::Asr,
                "sparkle" => providers::ProviderRole::Omni,
                _ => providers::ProviderRole::LanguageModel,
            };
            let permission = if matches!(icon, "mic" | "sparkle") {
                Permission::Microphone
            } else {
                Permission::DocumentAccess
            };
            let health = self
                .permissions
                .iter()
                .find(|(target, _)| *target == permission)
                .map(|(_, s)| {
                    let status = match s {
                        PermissionStatus::Granted => "settings.permissions.granted",
                        PermissionStatus::NotRequired => "settings.permissions.notApplicable",
                        PermissionStatus::PromptRequired => "settings.permissions.grant",
                        PermissionStatus::Denied | PermissionStatus::Restricted => {
                            "settings.permissions.denied"
                        }
                    };
                    [
                        u.t(crate::guide::permission_label(u, permission)),
                        u.t(status),
                    ]
                    .join(" · ")
                });
            let mut glyph = u.glyph(icon, 16., color);
            if let Some(info) = &health {
                glyph = glyph.named(info.clone());
            }
            let hint = std::iter::once(u.t(key))
                .chain(health)
                .chain(
                    (permission == Permission::DocumentAccess)
                        .then(|| u.t(crate::guide::access_hint(u))),
                )
                .collect::<Vec<_>>()
                .join("\n");
            u.tap(
                ("status", key),
                u.t(key),
                Kind::ActionGroup(Axis::Row, vec![glyph, dot]),
                move |d| d.open_service_role(role),
            )
            .align(Align::Center)
            .justify(Justify::Center)
            .size(32., 32.)
            .round(8.)
            .tooltip(hint)
        };
        if self
            .providers
            .as_ref()
            .is_some_and(|s| s.configuration.pipeline == providers::Pipeline::Multimodal)
        {
            actions.push(status("overview.serviceHint.omni", "sparkle", recognition));
        } else {
            actions.extend([
                status("overview.serviceHint.asr", "mic", recognition),
                status("overview.serviceHint.llm", "text", polish),
            ]);
        }
        u.row(vec![
            u.title("overview.title").grow(),
            u.row(actions)
                .gap(4.)
                .pad(3., 3.)
                .round(12.)
                .fill(u.p.card)
                .style(|l| l.border = true),
        ])
        .height(40.)
    }
    fn overview_tiles(&self, u: &Ui, stacked: bool) -> Control {
        let Some(today) = self.metrics.days.last() else {
            return u.loading().height(116.);
        };
        let count = today.dictation_count;
        let ms = today.duration.as_millis() as u64;
        let avg = ms.checked_div(count).unwrap_or_default();
        let archive = self.metrics.archive.map(|a| a.0);
        let data = [
            (
                "hash",
                "overview.metricChars",
                compact(today.word_count),
                today.word_count.to_string(),
                u.count("overview.metricSegments", compact(count)),
            ),
            (
                "mic",
                "overview.metricDuration",
                elapsed(u, ms),
                u.count("common.durationMillis", ms),
                if ms > 0 {
                    u.count("overview.activityCount", count)
                } else {
                    u.t("overview.metricNoData")
                },
            ),
            (
                "clock",
                "overview.metricAvg",
                elapsed(u, avg),
                u.count("common.durationMillis", avg),
                u.t(if count > 0 {
                    "overview.metricAvgTrend"
                } else {
                    "overview.metricNoData"
                }),
            ),
            (
                "bolt",
                "overview.metricTotal",
                archive
                    .map(compact)
                    .unwrap_or_else(|| u.t("overview.metricNoData")),
                archive.map(|n| n.to_string()).unwrap_or_default(),
                u.t("overview.localArchive"),
            ),
        ];
        let short = u.env.height < 661.;
        let available = u.env.width - 274.;
        let columns = if available < 300. {
            1
        } else if stacked {
            2
        } else {
            4
        };
        let gap = if stacked { 8. } else { 12. };
        let small = (available + gap) / columns as f32 - gap < 164.;
        let tile = |(icon, key, reading, exact, below): &(&str, &str, String, String, String)| {
            let label = u
                .text(
                    u.t(key),
                    if small { 12. } else { 13. },
                    Weight::Regular,
                    u.p.secondary,
                )
                .lines(2)
                .line(if small { 15.84 } else { 17.16 })
                .grow();
            let title = u
                .row(vec![u.glyph(icon, 13., u.p.secondary), label])
                .gap(6.);
            let value = u
                .reading(
                    key,
                    reading,
                    if small { 20. } else { 22. },
                    Weight::Semibold,
                    u.p.ink,
                )
                .tooltip(exact.clone());
            let sub = u
                .text(
                    below,
                    if short { 11. } else { 12. },
                    Weight::Regular,
                    u.p.muted,
                )
                .line(if short { 14. } else { 17. })
                .lines(2);
            u.card(vec![
                u.col(vec![title, value]).gap(if short { 4. } else { 8. }),
                sub,
            ])
            .justify(Justify::Between)
            .grow()
            .gap(0.)
            .style(|l| {
                l.min_height = Some(if short { 92. } else { 116. });
                if short {
                    l.padding = [8., 12., 8., 12.]
                }
            })
        };
        u.col(
            data.chunks(columns)
                .map(|row| {
                    u.row(row.iter().map(tile).collect())
                        .gap(gap)
                        .align(Align::Stretch)
                })
                .collect(),
        )
        .gap(gap)
    }
    fn trend(&self, u: &Ui, short: bool) -> Control {
        let m = &self.metrics;
        let slice = &m.days[m.days.len().saturating_sub(m.period())..];
        let values: Vec<_> = slice.iter().map(|day| metric(day, m.metric)).collect();
        let peak = values.iter().copied().max().unwrap_or(0);
        let format = |value: u64| {
            if m.metric != 2 || value == 0 {
                return compact(value);
            }
            let seconds = value.saturating_add(500) / 1000;
            match seconds {
                0..60 => u.count("common.durationSeconds", seconds),
                60..3600 => u.fmt(
                    "overview.period.minutes",
                    &[("value", (seconds / 60).to_string())],
                ),
                _ => u.fmt(
                    "overview.period.hoursMinutes",
                    &[
                        ("hours", (seconds / 3600).to_string()),
                        ("minutes", (seconds / 60 % 60).to_string()),
                    ],
                ),
            }
        };
        let metric_keys = [
            "overview.metricName.count",
            "overview.metricName.chars",
            "overview.metricName.duration",
        ];
        let metrics = u.segments(
            metric_keys
                .into_iter()
                .enumerate()
                .map(|(i, key)| u.segment(key, i == m.metric, move |d| d.metrics.metric = i))
                .collect(),
        );
        let mut content = vec![
            u.row(vec![self.period_picker(u), metrics])
                .gap(4.)
                .justify(Justify::Between)
                .wrap(),
        ];
        if let Some(report) = &m.report {
            let total = metric(&report.activity, m.metric);
            let avg = total.checked_div(slice.len() as u64).unwrap_or_default();
            let readings = vec![
                u.reading(
                    "overview.period.total",
                    format(total),
                    if short { 21. } else { 26. },
                    Weight::Semibold,
                    u.p.ink,
                )
                .tooltip(total.to_string()),
                u.reading(
                    "overview.period.dailyAverage",
                    u.fmt("overview.period.dailyAverage", &[("value", format(avg))]),
                    12.,
                    Weight::Regular,
                    u.p.muted,
                )
                .tooltip(format!("{} / {}", total, slice.len())),
            ];
            content.push(if short {
                u.row(readings).wrap()
            } else {
                u.col(readings).gap(0.)
            })
        }
        if peak == 0 {
            content.push(
                u.col(vec![
                    u.hint("emptyStates.firstUse.overviewActivityTitle"),
                    u.button(
                        "emptyStates.firstUse.viewShortcuts",
                        Button::Ghost,
                        Self::open_shortcuts,
                    ),
                ])
                .justify(Justify::Center)
                .align(Align::Center)
                .grow(),
            );
        } else {
            let columns = slice
                .iter()
                .zip(values)
                .enumerate()
                .map(|(index, (day, value))| {
                    let date = day.time.start_inclusive;
                    let axis = if !m.month {
                        u.env.resources.timestamp(date, DateFormat::Weekday)
                    } else if matches!(index, 0 | 14 | 29) {
                        u.env.resources.month_day(date)
                    } else {
                        String::new()
                    };
                    let caption = format(value);
                    let hint = [
                        u.env.resources.timestamp(date, DateFormat::Day),
                        u.t(metric_keys[m.metric]),
                        caption.clone(),
                    ]
                    .join(" · ");
                    Column {
                        fraction: value as f32 / peak as f32,
                        caption,
                        axis,
                        hint,
                    }
                })
                .collect();
            content.push(
                u.passive(
                    u.t(metric_keys[m.metric]),
                    Kind::ColumnChart {
                        columns,
                        compact: short,
                    },
                )
                .grow(),
            );
        }
        let card = u.card(content);
        if short {
            card.gap(5.).pad(9., 9.)
        } else {
            card.gap(10.)
        }
    }
    fn recent_panel(&self, u: &Ui) -> Control {
        let mut list = Vec::new();
        for item in &self.history.records {
            let (id, source) = (item.id, item.source);
            let value = if item.final_text.is_empty() {
                item.original_text.clone()
            } else {
                item.final_text.clone()
            };
            let stamp = u.history_stamp(item.captured_at);
            let detail = [
                stamp,
                duration(u, item.duration.as_millis() as u64),
                self.record_style(u, item),
            ]
            .join(" · ");
            let preview = u
                .text(&value, 13., Weight::Regular, u.p.ink)
                .line(18.)
                .lines(2);
            let meta = u
                .text(detail, 11., Weight::Regular, u.p.muted)
                .lines(1)
                .typography(|t| t.tabular = true);
            let action = u
                .tap(
                    ("recent", id),
                    &value,
                    Kind::ActionGroup(Axis::Column, vec![preview, meta]),
                    move |d| d.open_record(id, source),
                )
                .gap(3.)
                .grow()
                .justify(Justify::Center);
            let available = !value.is_empty();
            let copy = u
                .icon(("copy", id), "common.copy", "copy", move |d| {
                    d.effects.push(Effect::Copy(value.clone()))
                })
                .size(26., 26.)
                .active_if(available)
                .tooltip(u.t("common.copy"));
            if !list.is_empty() {
                list.push(u.divider())
            }
            list.push(
                u.row(vec![action, copy])
                    .gap(6.)
                    .pad(0., 2.)
                    .height(74.)
                    .style(|l| l.hover = Some(u.p.hover)),
            );
        }
        let rows = if list.is_empty() {
            u.col(vec![u.hint("emptyStates.firstUse.recentTitle")])
                .align(Align::Center)
                .justify(Justify::Center)
                .grow()
        } else {
            u.col(list).gap(0.).pad(0., 12.).scroll("recent")
        };
        u.card(vec![
            u.row(vec![
                u.heading("overview.recentTitle").grow(),
                u.button("overview.recentAll", Button::Ghost, |d| {
                    d.go(Route::History)
                })
                .height(30.),
            ])
            .height(51.)
            .pad(0., 16.),
            u.divider(),
            rows,
        ])
        .pad(0., 0.)
        .gap(0.)
        .style(|l| l.clip = true)
    }
    pub(crate) fn overview(&self, u: &Ui) -> Control {
        let stacked = u.env.width < 860.
            || u.env.height < 576.
            || self
                .preferences()
                .is_some_and(|p| p.settings.desktop.stacked_row_layout);
        let short = !stacked && u.env.height < 760.;
        let chart = self.trend(u, short);
        let recent = self.recent_panel(u);
        let panels = if stacked {
            u.col(vec![chart.height(300.), recent.height(236.)]).gap(8.)
        } else {
            let ratio = if short {
                0.575
            } else if u.env.width < 1229. {
                0.48
            } else {
                0.407
            };
            u.row(vec![
                chart.style(|l| l.width_fraction = Some(ratio)),
                recent.grow(),
            ])
            .gap(12.)
            .align(Align::Stretch)
            .grow()
        };
        let mut views = vec![
            self.overview_header(u),
            self.overview_tiles(u, stacked),
            panels,
        ];
        if self
            .preferences()
            .is_some_and(|s| s.settings.desktop.overview_heatmap)
        {
            views.push(self.calendar(u, stacked))
        }
        let body = u.col(views).gap(8.);
        if stacked {
            body.scroll("overview")
        } else {
            body
        }
    }
}
