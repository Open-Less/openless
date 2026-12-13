use chrono::{Datelike, Days, Local, NaiveDate};
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px, relative, rgb};
use openless_core::ActivityDay;

use super::{Desktop, Page};

impl Desktop {
    pub(super) fn dashboard(&self, window: &Window, cx: &Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let current = self.activity_on(today);
        let count = current.map_or(0, |day| day.count);
        let duration = current.map_or(0, |day| day.duration_ms) / 1000;
        let chars = current.map_or(0, |day| day.chars);
        let mut metrics = self.row().gap_3();
        for (key, value) in [
            ("overview.metricChars", chars.to_string()),
            (
                "overview.metricDuration",
                format!("{}:{:02}", duration / 60, duration % 60),
            ),
            (
                "overview.metricAvg",
                (chars / u64::from(count.max(1))).to_string(),
            ),
            ("overview.metricTotal", self.data.history.len().to_string()),
        ] {
            metrics = metrics.child(
                self.card()
                    .flex_1()
                    .gap_2()
                    .child(self.label(self.t(key)))
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    ),
            );
        }
        let narrow = window.viewport_size().width < px(930.);
        let mut recent = self.card().flex_1().child(
            self.row()
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("overview.recentTitle")),
                )
                .child(
                    self.link("all", "overview.recentAll", Page::History, cx)
                        .text_color(self.colors.accent),
                ),
        );
        if self.data.history.is_empty() {
            recent = recent.child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(self.record_button(false, cx)),
            );
        } else {
            for (index, entry) in self.data.history.iter().take(5).enumerate() {
                let id = entry.id.clone();
                let text = if entry.final_text.is_empty() {
                    &entry.raw_transcript
                } else {
                    &entry.final_text
                };
                let colors = self.colors;
                recent = recent.child(
                    self.row()
                        .id(("recent", index))
                        .cursor_pointer()
                        .rounded_md()
                        .p_1()
                        .hover(move |style| style.bg(colors.muted))
                        .child(div().flex_1().truncate().child(text.clone()))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.navigate(Page::History, window, cx);
                            view.selected = Some(id.clone());
                        })),
                );
            }
        }
        let lower = div()
            .flex()
            .gap_3()
            .when(narrow, |row| row.flex_col())
            .child(self.period_chart(today, cx))
            .child(recent);
        let mut screen = div().flex().flex_col().gap_3().child(metrics).child(lower);
        if self
            .backend
            .get_preferences()
            .show_overview_activity_heatmap
        {
            screen = screen.child(self.heatmap(today));
        }
        screen
    }

    fn activity_on(&self, date: NaiveDate) -> Option<&ActivityDay> {
        let date = date.to_string();
        self.data.activity.iter().find(|day| day.date == date)
    }

    fn period_chart(&self, today: NaiveDate, cx: &Context<Self>) -> Div {
        let colors = self.colors;
        let mut tabs = self.row().gap_1();
        for (i, key) in ["count", "chars", "duration"].iter().enumerate() {
            tabs = tabs.child(
                self.button(
                    ("metric", i),
                    self.t(&format!("overview.metricName.{key}")),
                    cx,
                    move |view, _, cx| {
                        view.metric = i;
                        cx.notify();
                    },
                )
                .when(self.metric == i, |tab| tab.bg(colors.muted)),
            );
        }
        let period = self.t(if self.period == 7 {
            "overview.period.last7Days"
        } else {
            "overview.period.last30Days"
        });
        tabs =
            tabs.child(div().flex_1())
                .child(self.button("period", period, cx, |view, _, cx| {
                    view.period = if view.period == 7 { 30 } else { 7 };
                    cx.notify();
                }));
        let values = (0..self.period)
            .rev()
            .map(|n| {
                let date = today - Days::new(n as u64);
                let value = self.activity_on(date).map_or(0, |day| match self.metric {
                    1 => day.chars,
                    2 => day.duration_ms / 1000,
                    _ => u64::from(day.count),
                });
                (date, value)
            })
            .collect::<Vec<_>>();
        let high = values
            .iter()
            .map(|(_, value)| *value)
            .max()
            .unwrap_or(0)
            .max(1);
        let mut graph = div().flex().items_end().gap_1().h(px(154.));
        for (date, value) in values {
            let height = (value as f32 / high as f32 * 120.).max(2.);
            graph = graph.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .when(self.period == 7, |column| {
                        column.child(self.label(value.to_string()))
                    })
                    .child(
                        div()
                            .w(relative(0.65))
                            .bg(if value > 0 {
                                colors.accent
                            } else {
                                colors.line
                            })
                            .rounded(px(4.))
                            .h(px(height)),
                    )
                    .when(self.period == 7, |column| {
                        column.child(self.label(format!("{}/{}", date.month(), date.day())))
                    }),
            );
        }
        self.card().flex_1().child(tabs).child(graph)
    }

    fn heatmap(&self, today: NaiveDate) -> Div {
        let year = today.year();
        let first = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
        let start = first - Days::new(first.weekday().num_days_from_sunday().into());
        let mut grid = div().flex().gap(px(3.));
        for week in 0..54 {
            let mut column = div().flex().flex_col().flex_1().gap(px(3.));
            if (start + Days::new(week * 7)).year() > year {
                break;
            }
            for day in 0..7 {
                let date = start + Days::new(week * 7 + day);
                let count = self.activity_on(date).map_or(0, |day| day.count);
                let color = match count {
                    0 => self.colors.muted,
                    1..=3 => rgb(0xbfdbfe).into(),
                    4..=10 => rgb(0x93c5fd).into(),
                    11..=30 => rgb(0x60a5fa).into(),
                    _ => self.colors.accent,
                };
                column = column.child(
                    div()
                        .w_full()
                        .h(px(10.))
                        .rounded(px(2.))
                        .when(date.year() == year && date <= today, |cell| cell.bg(color)),
                );
            }
            grid = grid.child(column);
        }
        self.card()
            .child(
                self.row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t("overview.activityTitle")),
                    )
                    .child(self.label(year.to_string())),
            )
            .child(grid)
    }
}
