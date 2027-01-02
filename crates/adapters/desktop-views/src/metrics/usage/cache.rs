use super::*;

fn status_rows(u: &Ui, stats: &Usage, compact_view: bool) -> Vec<Control> {
    let mut labels = stats
        .cache_status()
        .into_iter()
        .map(|status| {
            let (key, tone) = match status {
                CacheStatus::NoEligible => ("usage.cacheStatusNoEligible", Tone::Neutral),
                CacheStatus::Unreported => ("usage.cacheStatusUnreported", Tone::Neutral),
                CacheStatus::WriteOnly => ("usage.cacheStatusWriteOnly", Tone::Accent),
                CacheStatus::Uncomparable => ("usage.cacheStatusUncomparable", Tone::Neutral),
                CacheStatus::ZeroHits => ("usage.cacheStatusZeroHits", Tone::Neutral),
                CacheStatus::Partial => ("usage.cacheStatusPartial", Tone::Neutral),
                CacheStatus::WithWrites => ("usage.cacheStatusWithWrites", Tone::Neutral),
            };
            (u.t(key), tone)
        })
        .collect::<Vec<_>>();
    let caption = labels
        .iter()
        .map(|(s, _)| s.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    if compact_view {
        labels.truncate(1)
    }
    labels
        .into_iter()
        .map(|(text, tone)| u.passive(text, Kind::Tag(tone)).tooltip(caption.clone()))
        .collect()
}
fn percent(u: &Ui, stats: &Usage) -> String {
    let Some(rate) = stats.cache_hit_percent() else {
        return "—".to_owned();
    };
    let value = if rate > 0. && rate < 0.1 {
        format!("<{}", u.env.resources.decimal(0.1))
    } else if rate >= 99.95 && stats.cache_sample_hits < stats.cache_sample_input {
        format!(">{}", u.env.resources.decimal(99.9))
    } else {
        u.env.resources.decimal(rate)
    };
    u.count("desktop.percent", value)
}
fn coverage(u: &Ui, stats: &Usage) -> Control {
    let mut labels = vec![];
    if stats.cache_sample_input > 0 {
        labels.push(u.number(
            format!(
                "{} / {}",
                compact(stats.cache_sample_hits),
                compact(stats.cache_sample_input)
            ),
            11.5,
            Weight::Regular,
            u.p.secondary,
        ));
    }
    if stats.cache_eligible_calls > 0 {
        labels.push(u.number(
            u.fmt(
                "usage.cacheCoverage",
                &[
                    ("covered", stats.cache_sample_calls.to_string()),
                    ("eligible", stats.cache_eligible_calls.to_string()),
                ],
            ),
            11.,
            Weight::Regular,
            u.p.muted,
        ));
    }
    u.row(labels).gap(8.).wrap().justify(Justify::Between)
}
fn transfers(u: &Ui, stats: &Usage, vertical: bool, size: f32) -> Control {
    let mut rows = vec![];
    for (key, value, samples) in [
        (
            "ledger.reads",
            stats.cached_input_tokens,
            stats.cache_read_calls,
        ),
        (
            "ledger.writes",
            stats.cache_write_tokens,
            stats.cache_write_calls,
        ),
    ] {
        let value = value.filter(|_| samples > 0);
        let mut caption = vec![
            u.text(
                u.t(key),
                if vertical { 13. } else { 12. },
                Weight::Regular,
                u.p.secondary,
            )
            .line(15.),
        ];
        if stats.cache_eligible_calls > 0 {
            caption.push(u.number(
                format!("{samples} / {}", stats.cache_eligible_calls),
                11.,
                Weight::Regular,
                u.p.muted,
            ));
        }
        let text = value.map_or_else(|| "—".to_owned(), compact);
        let mut row = u
            .col(vec![
                u.row(caption).gap(6.).wrap().justify(Justify::Between),
                u.number(text, size, Weight::Semibold, u.p.ink),
            ])
            .gap(4.);
        if let Some(measured) = value {
            row = row.named(u.count(key, measured))
        }
        rows.push(if vertical { row } else { row.grow() });
    }
    if vertical {
        u.col(rows).gap(20.)
    } else {
        u.row(rows).gap(12.).align(Align::Stretch)
    }
}
fn note(u: &Ui, empty: bool) -> Control {
    let full = u.t(if empty {
        "desktop.usageCacheEmptyNote"
    } else {
        "usage.cacheDenominatorNote"
    });
    let headline = full.split(['(', '（']).next().unwrap_or_default().trim();
    u.text(headline, 12., Weight::Regular, u.p.muted)
        .line(15.)
        .tooltip(full)
}
pub(super) fn overview(u: &Ui, stats: &Usage, stacked: bool, available: f32) -> Control {
    let dense = !stacked && (u.env.height < 650. || available < 616.);
    let spacious = !stacked && available >= 860. && u.env.height >= 680.;
    let width = if stacked {
        available
    } else {
        ((available - 12.) * 0.4).max(244.)
    };
    let mut head = vec![u.heading("ledger.rate").grow()];
    head.extend(status_rows(u, stats, dense || width < 340.));
    let mut hero = vec![
        u.row(head).wrap().gap(6.),
        u.reading(
            "ledger.rate",
            percent(u, stats),
            if dense {
                30.
            } else if spacious {
                44.
            } else {
                36.
            },
            Weight::Semibold,
            if stats.cache_hit_percent().is_some() {
                u.p.green
            } else {
                u.p.muted
            },
        ),
    ];
    if let Some(rate) = stats.cache_hit_percent() {
        let bar = u
            .col(vec![])
            .fill(u.p.green)
            .height(6.)
            .round(3.)
            .style(|l| l.width_fraction = Some((rate as f32 / 100.).clamp(0., 1.)));
        hero.push(
            u.row(vec![bar])
                .height(6.)
                .round(3.)
                .fill(u.p.line)
                .style(|l| l.clip = true),
        );
    }
    if stats.cache_eligible_calls > 0 {
        hero.push(coverage(u, stats))
    }
    let tx = transfers(
        u,
        stats,
        spacious,
        if dense {
            16.
        } else if spacious {
            24.
        } else {
            19.
        },
    );
    let card = u
        .card(vec![
            u.col(hero).gap(if spacious { 6. } else { 2. }),
            u.divider(),
            tx,
            note(u, stats.cache_eligible_calls == 0),
        ])
        .gap(if dense { 8. } else { 14. });
    if stacked { card } else { card.width(width) }
}
pub(super) fn model(u: &Ui, name: &str, stats: &Usage) -> Control {
    let mut rows = vec![
        u.text(
            if name.is_empty() {
                u.t("ledger.unknown")
            } else {
                name.to_owned()
            },
            13.,
            Weight::Medium,
            u.p.ink,
        )
        .lines(1)
        .tooltip(name),
    ];
    let tags = status_rows(u, stats, false);
    if !tags.is_empty() {
        rows.push(u.row(tags).gap(4.).wrap())
    }
    rows.push(u.row(vec![
        u.hint("ledger.rate"),
        u.number(percent(u, stats), 18., Weight::Medium, u.p.ink),
    ]));
    if stats.cache_eligible_calls > 0 {
        rows.push(coverage(u, stats))
    }
    rows.push(transfers(u, stats, false, 16.));
    u.col(rows).gap(8.)
}
