use super::overview::compact;
use super::*;
use openless_desktop_ui_kit::TextAlign;

impl Desktop {
    pub(super) fn calendar(&self, u: &Ui, stacked: bool) -> Control {
        let short = u.env.height < 661.;
        let wide = !short && !stacked && u.env.width >= 1229.;
        let card_h = if wide {
            256.
        } else if stacked {
            242.
        } else if short {
            155.
        } else {
            212.
        };
        let pad = if short { 12. } else { 16. };
        let matrix_width = (u.env.width - 274. - 2. * pad - if wide { 182. } else { 0. }).max(1.);
        let year = u.env.resources.calendar_year(u.env.now);
        let start = year
            .as_ref()
            .map_or(self.metrics.days.len().saturating_sub(365), |y| {
                self.metrics
                    .days
                    .partition_point(|d| d.time.start_inclusive < y.first_day)
            });
        let days = &self.metrics.days[start..];
        let peak = days.iter().map(|d| d.dictation_count).max().unwrap_or(0);
        let total = days.iter().map(|d| d.dictation_count).sum::<u64>();
        let active = days.iter().filter(|d| d.dictation_count > 0).count();
        let average = total as f64 / days.len().max(1) as f64;
        let average = if total > 0 && average < 0.05 {
            format!("<{}", u.env.resources.decimal(0.1))
        } else {
            u.env.resources.decimal(average)
        };
        let title_size = if wide { 16. } else { 14. };
        let title = u.row(vec![
            u.reading(
                "overview.activityCount",
                u.count("overview.activityCount", compact(total)),
                title_size,
                Weight::Medium,
                u.p.ink,
            )
            .tooltip(total.to_string()),
            u.text(
                year.as_ref().map(|y| y.title.clone()).unwrap_or_default(),
                title_size,
                Weight::Regular,
                u.p.muted,
            ),
        ]);
        let mut stats = vec![u.text(
            u.t("overview.activityYearTitle"),
            if wide { 16. } else { 12. },
            Weight::Medium,
            u.p.ink,
        )];
        for (key, value, exact) in [
            (
                "overview.activityActiveDays",
                active.to_string(),
                active.to_string(),
            ),
            ("overview.activityPeakDay", compact(peak), peak.to_string()),
            (
                "overview.activityDailyAverage",
                average,
                format!("{total} / {}", days.len()),
            ),
        ] {
            let value = u
                .reading(
                    key,
                    value,
                    if wide { 20. } else { 14. },
                    Weight::Semibold,
                    u.p.ink,
                )
                .tooltip(exact);
            let label = u.text(
                u.t(key),
                if wide { 13. } else { 11. },
                Weight::Regular,
                u.p.muted,
            );
            stats.push(if wide {
                u.col(vec![value, label]).gap(0.)
            } else {
                u.col(vec![value.lines(1), label.lines(1).tooltip(u.t(key))])
                    .gap(0.)
                    .grow()
            });
        }
        let title = title.height(24.);
        let mut left = vec![title];
        let mut side = vec![];
        if wide {
            side.push(u.col(vec![]).fill(u.p.line).width(1.));
            side.push(u.col(stats).width(149.).gap(0.).justify(Justify::Between));
        } else {
            // A bounded two-line heading leaves all seven calendar rows room to draw.
            // Reserve the count and year on the left unless they have their own row.
            let width = if stacked {
                matrix_width
            } else {
                (matrix_width - 192.).min(390.)
            };
            let group = u.row(stats).gap(15.).size(width, 38.);
            if stacked {
                left.push(group)
            } else {
                left = vec![u.row(vec![left.remove(0).grow(), group]).height(38.)]
            }
        }
        let months = if let Some(year) = &year {
            year.months.to_vec()
        } else {
            let mut names = Vec::new();
            for day in days {
                let name = u
                    .env
                    .resources
                    .timestamp(day.time.start_inclusive, DateFormat::Month);
                if names.last() != Some(&name) && names.len() < 12 {
                    names.push(name)
                }
            }
            names
        };
        let labels = u
            .row(
                months
                    .into_iter()
                    .map(|name| {
                        u.text(name, 10., Weight::Regular, u.p.muted)
                            .typography(|s| {
                                s.align = TextAlign::Center;
                                s.tabular = true
                            })
                            .grow()
                    })
                    .collect(),
            )
            .gap(0.)
            .height(16.);
        let first = year.as_ref().map_or(0, |y| y.first_weekday);
        let length = year.as_ref().map_or(days.len(), |y| y.day_count);
        let weeks = (first + length).div_ceil(7);
        let empty = if u.theme == Theme::Dark {
            0x313136
        } else {
            u.p.line
        };
        let grid = (0..weeks)
            .map(|week| {
                let cells = (0..7)
                    .map(|row| {
                        let slot = week * 7 + row;
                        let day = slot.checked_sub(first).and_then(|index| days.get(index));
                        let count = day.map_or(0, |d| d.dictation_count);
                        let level =
                            (u128::from(count) * 4).div_ceil(u128::from(peak.max(1))) as usize;
                        let description = day
                            .map(|d| {
                                [
                                    u.env
                                        .resources
                                        .timestamp(d.time.start_inclusive, DateFormat::Day),
                                    u.count("overview.activityCount", count),
                                ]
                                .join(" · ")
                            })
                            .unwrap_or_default();
                        Control::new(
                            identity(("day", slot)),
                            description,
                            Kind::CalendarDay {
                                group: identity("heatmap"),
                                index: slot,
                            },
                        )
                        .grow()
                        .fill(if level == 0 { empty } else { u.p.blue })
                        .style(|l| l.fill_opacity = [1., 0.3, 0.52, 0.76, 1.][level])
                        .active_if(day.is_some())
                    })
                    .collect();
                u.col(cells).gap(0.).grow()
            })
            .collect();
        let matrix = u.row(grid).align(Align::Stretch).gap(0.).grow();
        left.push(u.col(vec![labels, matrix]).gap(0.).pad(0., 18.).grow());
        let mut columns = vec![
            u.col(left)
                .gap(0.)
                .width(matrix_width)
                .style(|l| l.padding[2] = if short { 39. } else { 67. }),
        ];
        columns.extend(side);
        columns.push(self.ranking(u, wide, short, card_h));
        u.row(columns)
            .height(card_h)
            .align(Align::Stretch)
            .gap(16.)
            .pad(pad, pad)
            .round(28.)
            .fill(u.p.card)
    }
    fn ranking(&self, u: &Ui, wide: bool, short: bool, card_h: f32) -> Control {
        let open = self.metrics.ranking;
        let mut rankings: Vec<_> = self
            .metrics
            .year
            .iter()
            .flat_map(|r| r.applications.iter())
            .collect();
        rankings.sort_by_key(|(_, b)| std::cmp::Reverse(b.dictation_count));
        let closed = if short { 34. } else { 52. };
        let mut label = vec![
            u.text(
                u.t("overview.activityAppsLabel"),
                14.,
                Weight::Regular,
                u.p.ink,
            )
            .lines(1)
            .grow(),
        ];
        if !open {
            let size = if short { 22. } else { 26. };
            label.push(
                u.row(
                    rankings
                        .iter()
                        .take(3)
                        .map(|(app, _)| u.app_icon(app, size))
                        .collect(),
                )
                .gap(4.),
            )
        }
        let arrow = if short { 24. } else { 28. };
        label.push(
            u.col(vec![u.glyph(
                if open { "up" } else { "chevDown" },
                15.,
                u.p.muted,
            )])
            .align(Align::Center)
            .justify(Justify::Center)
            .fill(u.p.surface)
            .size(arrow, arrow)
            .round(arrow / 2.),
        );
        let toggle = u
            .tap(
                "app-ranking",
                u.t("overview.activityAppsLabel"),
                Kind::ActionGroup(Axis::Row, label),
                move |d| d.metrics.ranking = !open,
            )
            .height(closed)
            .pad(0., 16.)
            .gap(12.)
            .align(Align::Center)
            .style(|l| l.hover = Some(u.p.surface));
        let mut panel = vec![u.divider(), toggle];
        if open {
            let mut items = Vec::new();
            if rankings.is_empty() {
                items.push(u.hint("emptyStates.firstUse.overviewActivityTitle"))
            }
            for (i, (name, activity)) in rankings.into_iter().enumerate() {
                items.push(
                    u.row(vec![
                        u.text((i + 1).to_string(), 12., Weight::Regular, u.p.muted)
                            .width(14.),
                        u.app_icon(name, 20.),
                        u.text(name, 13., Weight::Regular, u.p.text).grow().lines(1),
                        u.number(
                            compact(activity.dictation_count),
                            13.,
                            Weight::Regular,
                            u.p.secondary,
                        )
                        .tooltip(activity.dictation_count.to_string()),
                    ])
                    .height(34.)
                    .gap(8.)
                    .pad(0., 8.),
                );
            }
            panel.push(u.col(items).gap(0.).pad(0., 8.).scroll("app-rankings"))
        }
        u.col(panel)
            .height(if open { card_h - 24. } else { closed })
            .gap(0.)
            .fill(u.p.card)
            .style(|l| {
                l.clip = true;
                l.position = Some([
                    None,
                    Some(if wide { 197. } else { 12. }),
                    Some(12.),
                    Some(12.),
                ]);
            })
    }
}
