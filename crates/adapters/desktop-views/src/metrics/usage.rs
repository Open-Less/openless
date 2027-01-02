mod cache;
use super::overview::compact;
use super::*;
use openless_desktop_ui_kit::Column;
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(super) enum Tab {
    #[default]
    Overview,
    Purpose,
    Services,
}

fn purpose_key(p: UsagePurpose) -> &'static str {
    match p {
        UsagePurpose::Recognition => "ledger.dictation",
        UsagePurpose::Polish => "ledger.processing",
        UsagePurpose::Ask => "ledger.question",
        UsagePurpose::Selection => "ledger.selection",
        UsagePurpose::Translation => "nav.translation",
        UsagePurpose::Speech => "ledger.tts",
        UsagePurpose::VoiceEdit => "history.voiceEdit",
        UsagePurpose::CloudNote => "ledger.cloudNote",
        UsagePurpose::QuickNote => "nav.quickNote",
        UsagePurpose::Other => "ledger.other",
    }
}

impl Desktop {
    pub(crate) fn usage(&self, u: &Ui) -> Control {
        let m = &self.metrics;
        let tabs = u.segments(
            [
                (Tab::Overview, "nav.overview"),
                (Tab::Purpose, "ledger.purpose"),
                (Tab::Services, "ledger.services"),
            ]
            .into_iter()
            .map(|(value, key)| {
                u.tap(
                    ("usage-tab", value),
                    u.t(key),
                    Kind::Segment {
                        active: m.tab == value,
                        compact: u.env.width < 1060.,
                    },
                    move |d| d.metrics.tab = value,
                )
            })
            .collect(),
        );
        let filter = u
            .picker(
                "usage.filterAll",
                std::iter::once((None, u.t("usage.filterAll")))
                    .chain(m.purposes.iter().map(|&p| (Some(p), u.t(purpose_key(p)))))
                    .collect(),
                &m.purpose,
                |d, v| {
                    d.metrics.purpose = v;
                    d.metrics.provider = None;
                    d.read_metrics()
                },
            )
            .width(166.)
            .style(|l| l.hide_label = true);
        let clear = u
            .icon("clear-usage", "usage.clear", "trash", |d| {
                d.confirm("usage.clear", "usage.clearScope", |d| {
                    d.command(Command::History(HistoryCommand::ClearUsage))
                })
            })
            .size(33., 33.)
            .tooltip(u.t("usage.clear"));
        let head = u.row(vec![u.title("shell.footer.usage").grow(), clear]);
        let actions = u
            .row(vec![tabs, self.period_picker(u), filter])
            .gap(8.)
            .wrap();
        let Some(report) = &m.report else {
            return u.col(vec![head, actions, u.loading()]);
        };
        let mut body = Vec::new();
        match m.tab {
            Tab::Overview => body.extend(self.usage_overview(u, report)),
            Tab::Purpose => {
                body.push(u.heading("ledger.purpose"));
                for (&purpose, usage) in &report.by_purpose {
                    body.push(usage_summary(u, &u.t(purpose_key(purpose)), usage));
                }
            }
            Tab::Services => {
                let options = std::iter::once((None, u.t("usage.filterAll")))
                    .chain(
                        report
                            .providers
                            .keys()
                            .map(|name| (Some(name.clone()), name.clone())),
                    )
                    .collect();
                let mut models = vec![u.heading("ledger.cache")];
                for (name, model) in &report.by_model {
                    if models.len() > 1 {
                        models.push(u.divider())
                    }
                    models.push(cache::model(u, name, model));
                }
                if models.len() == 1 {
                    models.push(u.hint("emptyStates.firstUse.usageCacheTitle"))
                }
                let mut calls = vec![u.heading("ledger.calls")];
                calls.push(u.picker("ledger.services", options, &m.provider, |d, v| {
                    d.metrics.provider = v
                }));
                for (name, usage) in &report.providers {
                    if m.provider.as_ref().is_some_and(|v| v != name) {
                        continue;
                    }
                    calls.push(usage_summary(u, name, usage));
                    if let Some(roles) = report.service_roles.get(name) {
                        let mut bars = vec![];
                        let mut labels = vec![];
                        for (role, part) in roles {
                            let (key, color) = match role {
                                UsageRole::Asr => ("overview.asrKind", u.p.blue),
                                UsageRole::LanguageModel => ("overview.llmKind", u.p.green),
                                UsageRole::Omni => ("overview.omniKind", u.p.secondary),
                                UsageRole::Tts => ("ledger.tts", u.p.muted),
                            };
                            bars.push(u.col(vec![]).height(4.).fill(color).style(|l| {
                                l.width_fraction =
                                    Some(part.requests as f32 / usage.requests.max(1) as f32)
                            }));
                            labels.push(u.text(
                                format!("{}  {}", u.t(key), compact(part.requests)),
                                12.,
                                Weight::Medium,
                                color,
                            ));
                        }
                        calls.push(
                            u.col(vec![u.row(bars).gap(0.), u.row(labels).wrap()])
                                .gap(8.)
                                .pad(0., 16.),
                        )
                    }
                }
                let models = u.card(models);
                let calls = u.card(calls);
                if self.usage_stacked(u) {
                    body.extend([models, calls])
                } else {
                    body.push(
                        u.row(vec![models.grow(), calls.grow()])
                            .align(Align::Stretch)
                            .gap(12.),
                    )
                }
            }
        }
        if m.tab != Tab::Overview {
            if report.providers.is_empty() {
                body.push(u.hint("emptyStates.firstUse.usageServicesTitle"))
            }
            for entry in &m.entries {
                if m.purpose.is_some_and(|p| p != entry.purpose)
                    || (m.tab == Tab::Services
                        && m.provider.as_ref().is_some_and(|v| v != &entry.service))
                {
                    continue;
                }
                let mut line = vec![
                    u.text(
                        u.history_stamp(entry.occurred_at),
                        12.,
                        Weight::Regular,
                        u.p.muted,
                    ),
                    u.label(purpose_key(entry.purpose)),
                    u.text(&entry.service, 13., Weight::Medium, u.p.ink),
                ];
                if let Some(model) = &entry.model {
                    line.push(u.text(model, 12., Weight::Regular, u.p.secondary))
                }
                for (key, count) in [
                    ("ledger.reads", entry.cached_input_tokens),
                    ("ledger.writes", entry.cache_write_tokens),
                    ("ledger.input", entry.input_tokens),
                    ("ledger.output", entry.output_tokens),
                ] {
                    if let Some(n) = count {
                        line.push(u.text(u.count(key, n), 12., Weight::Regular, u.p.muted))
                    }
                }
                body.push(u.row(line).gap(12.).wrap().pad(8., 12.));
            }
            if let Some(next) = m.next.clone() {
                body.push(u.button("nav.more", Button::Ghost, move |d| {
                    d.read_usage(Some(next.clone()))
                }))
            }
        }
        u.col(vec![
            head,
            actions,
            u.col(body).gap(12.).scroll(("usage", m.tab)),
        ])
        .gap(12.)
    }
    fn usage_stacked(&self, u: &Ui) -> bool {
        u.env.width < 880.
            || u.env.height < 640.
            || self
                .preferences()
                .is_some_and(|p| p.settings.desktop.stacked_row_layout)
    }
    fn usage_overview(&self, u: &Ui, report: &Report) -> Vec<Control> {
        let counts = |role| {
            report
                .by_role
                .get(&role)
                .map_or_else(|| "—".into(), |v| compact(v.requests))
        };
        let sums = |get: fn(&Usage) -> u64| report.providers.values().map(get).sum::<u64>();
        let mut metrics = vec![
            ("ledger.asr", "mic", counts(UsageRole::Asr)),
            ("ledger.llm", "sparkle", counts(UsageRole::LanguageModel)),
            ("ledger.omni", "layout", counts(UsageRole::Omni)),
        ];
        if let Some(n) = report
            .by_role
            .get(&UsageRole::Tts)
            .and_then(|v| v.speech_chars)
        {
            metrics.push(("ledger.tts", "play", compact(n)));
        }
        metrics.extend([
            (
                "ledger.input",
                "download",
                compact(sums(|p| p.input_tokens)),
            ),
            (
                "ledger.output",
                "upload",
                compact(sums(|p| p.output_tokens)),
            ),
            (
                "ledger.duration",
                "clock",
                elapsed(u, report.activity.duration.as_millis() as u64),
            ),
        ]);
        let available = u.env.width - 274.;
        let stacked = self.usage_stacked(u);
        let n = if available >= 860. {
            metrics.len()
        } else if available >= 520. {
            metrics.len().div_ceil(2)
        } else if available >= 300. {
            2
        } else {
            1
        };
        let mut body = vec![];
        for chunk in metrics.chunks(n) {
            body.push(
                u.row(
                    chunk
                        .iter()
                        .map(|(key, icon, value)| {
                            u.card(vec![
                                u.row(vec![
                                    u.glyph(icon, 13., u.p.secondary),
                                    u.text(u.t(key), 12., Weight::Regular, u.p.secondary)
                                        .line(15.)
                                        .grow()
                                        .lines(1),
                                ])
                                .gap(6.),
                                u.reading(key, value, 20., Weight::Semibold, u.p.ink),
                            ])
                            .height(72.)
                            .pad(8., 12.)
                            .gap(6.)
                            .grow()
                        })
                        .collect(),
                )
                .gap(10.),
            )
        }
        let calls: Vec<_> = self
            .metrics
            .daily
            .iter()
            .map(|day| {
                day.providers
                    .values()
                    .map(|usage| usage.requests)
                    .sum::<u64>()
            })
            .collect();
        let peak = calls.iter().max().copied().unwrap_or_default();
        let total = calls.iter().sum::<u64>();
        let average = total.checked_div(calls.len() as u64).unwrap_or_default();
        let columns = self
            .metrics
            .daily
            .iter()
            .zip(calls)
            .map(|(day, value)| {
                let time = day.activity.time.start_inclusive;
                let date = u.env.resources.month_day(time);
                Column {
                    caption: compact(value),
                    fraction: value as f32 / peak.max(1) as f32,
                    axis: if self.metrics.month {
                        String::new()
                    } else {
                        date.clone()
                    },
                    hint: format!("{date} · {}", value),
                }
            })
            .collect();
        let graph = u
            .card(vec![
                u.row(vec![
                    u.heading("ledger.daily").grow(),
                    u.text(u.count("ledger.peak", peak), 12., Weight::Medium, u.p.blue),
                ]),
                u.row(vec![
                    u.reading(
                        "ledger.daily",
                        compact(total),
                        26.,
                        Weight::Semibold,
                        u.p.ink,
                    ),
                    u.text(
                        u.fmt(
                            "overview.period.dailyAverage",
                            &[("value", compact(average))],
                        ),
                        12.,
                        Weight::Regular,
                        u.p.muted,
                    ),
                ]),
                u.passive(
                    u.t("ledger.daily"),
                    Kind::UsageChart {
                        columns,
                        tight: available < 640. && !stacked,
                    },
                )
                .grow(),
            ])
            .gap(10.);
        let cache = cache::overview(u, &report.cache_total(), stacked, available);
        if stacked {
            body.extend([graph.height(252.), cache])
        } else {
            body.push(
                u.row(vec![graph.grow(), cache])
                    .gap(12.)
                    .align(Align::Stretch)
                    .style(|l| l.min_height = Some(320.)),
            )
        }
        body
    }
}
fn usage_summary(u: &Ui, label: &str, usage: &Usage) -> Control {
    let mut values = vec![];
    for (key, count) in [
        ("ledger.calls", usage.requests),
        ("ledger.input", usage.input_tokens),
        ("ledger.output", usage.output_tokens),
    ] {
        values.push(
            u.col(vec![
                u.hint(key),
                u.number(compact(count), 17., Weight::Medium, u.p.ink)
                    .tooltip(count.to_string()),
            ])
            .grow()
            .gap(5.),
        )
    }
    u.card(vec![
        u.text(label, 15., Weight::Semibold, u.p.ink),
        u.row(values).align(Align::Stretch),
    ])
}
