use super::Desktop;
use chrono::{Days, Local};
use gpui::{Context, Div, FontWeight, PromptButton, PromptLevel, div, prelude::*, px};
use openless_core::usage_ledger::{
    CacheInputAccounting, ServiceKind, ServiceOutcome, UsageLedger, UsageRecord,
};
use std::collections::BTreeMap;

#[derive(Default)]
struct Totals {
    calls: usize,
    succeeded: usize,
    failed: usize,
    input: Option<u64>,
    output: Option<u64>,
    cached: u64,
    comparable: u64,
}

impl Totals {
    fn append(&mut self, record: &UsageRecord) {
        self.calls += 1;
        self.succeeded += usize::from(record.outcome == ServiceOutcome::Succeeded);
        self.failed += usize::from(record.outcome == ServiceOutcome::Failed);
        if let Some(value) = record.input_tokens {
            *self.input.get_or_insert(0) += value;
        }
        if let Some(value) = record.output_tokens {
            *self.output.get_or_insert(0) += value;
        }
        if !matches!(record.kind, ServiceKind::Llm | ServiceKind::Multimodal) {
            return;
        }
        let (Some(input), Some(read)) = (record.input_tokens, record.cached_input_tokens) else {
            return;
        };
        let total = match (record.input_accounting, record.cache_write_input_tokens) {
            (Some(CacheInputAccounting::Inclusive), _) => input,
            (Some(CacheInputAccounting::ExcludesCache), Some(write)) => {
                input.saturating_add(read).saturating_add(write)
            }
            _ => return,
        };
        if read <= total {
            self.cached = self.cached.saturating_add(read);
            self.comparable = self.comparable.saturating_add(total);
        }
    }

    fn rate(&self) -> String {
        if self.comparable == 0 {
            return "—".into();
        }
        format!("{:.1}%", self.cached as f64 * 100. / self.comparable as f64)
    }
}

impl Desktop {
    pub(super) fn usage(&self, cx: &Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let first = today - Days::new((self.usage_days - 1) as u64);
        let mut days = vec![0_usize; self.usage_days as usize];
        let mut counts = [0usize; 3];
        let now = Local::now();
        let cutoff = now - chrono::Duration::days(self.usage_days);
        let mut recorded = Some(0_u64);
        for item in &self.data.history {
            let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(&item.created_at) else {
                continue;
            };
            let at = timestamp.with_timezone(&Local);
            if at < cutoff || at > now {
                continue;
            }
            let date = at.date_naive();
            if date >= first {
                days[(date - first).num_days() as usize] += 1;
            }
            let multi = item.pipeline_mode.as_deref() == Some("multimodal");
            if !multi && item.asr_provider.as_ref().is_some_and(|s| !s.is_empty()) {
                counts[0] += 1;
            }
            if item.llm_provider.as_ref().is_some_and(|s| !s.is_empty()) {
                counts[if multi { 2 } else { 1 }] += 1;
            }
            recorded = recorded
                .zip(item.duration_ms)
                .map(|(a, b)| a.saturating_add(b));
        }
        let mut groups = BTreeMap::<String, Totals>::new();
        let mut totals = Totals::default();
        for item in &self.data.usage {
            let Some(at) = chrono::DateTime::from_timestamp_millis(item.occurred_at_ms) else {
                continue;
            };
            if at < cutoff || at > now {
                continue;
            }
            totals.append(item);
            let service = item
                .service
                .as_ref()
                .or(item.provider.as_ref())
                .or(item.channel.as_ref())
                .cloned()
                .unwrap_or_else(|| self.t("desktopUsage.service.unknown"));
            let name = match self.usage_tab {
                1 => {
                    let key = serde_json::to_value(item.purpose).unwrap_or_default();
                    self.t(&format!(
                        "desktopUsage.purposes.{}",
                        key.as_str().unwrap_or("other")
                    ))
                }
                2 => [Some(service), item.channel.clone(), item.protocol.clone()]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                _ => item
                    .model
                    .clone()
                    .filter(|v| !v.is_empty())
                    .unwrap_or(service),
            };
            groups.entry(name).or_default().append(item);
        }
        let mut toolbar = self.row();
        for (i, key) in ["overview", "purpose", "services"].into_iter().enumerate() {
            toolbar = toolbar.child(
                self.button(
                    ("usage-tab", i),
                    self.t(&format!("desktopUsage.tabs.{key}")),
                    cx,
                    move |view, _, cx| {
                        view.usage_tab = i;
                        cx.notify();
                    },
                )
                .when(self.usage_tab == i, |button| button.bg(self.colors.active)),
            );
        }
        toolbar = toolbar.child(div().flex_1());
        for days in [7, 30] {
            toolbar = toolbar.child(
                self.button(
                    ("usage-period", days as usize),
                    self.t(&format!("desktopUsage.periods.last{days}Days")),
                    cx,
                    move |view, _, cx| {
                        view.usage_days = days;
                        cx.notify();
                    },
                )
                .when(self.usage_days == days, |button| {
                    button.bg(self.colors.active)
                }),
            );
        }
        if self.usage_tab == 1 {
            toolbar = toolbar.child(self.icon_button(
                "clear-usage",
                "trash",
                self.t("usage.clear"),
                cx,
                |view, window, cx| {
                    let confirmation = window.prompt(
                        PromptLevel::Warning,
                        &view.t("usage.clear"),
                        Some(&view.t("usage.clearScope")),
                        &[
                            PromptButton::ok(view.t("common.delete")),
                            PromptButton::cancel(view.t("common.cancel")),
                        ],
                        cx,
                    );
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        if confirmation.await? == 0 {
                            if let Some(recorder) = &backend.services().usage_recorder {
                                recorder.clear()?;
                            } else {
                                UsageLedger::at_data_dir(&backend.config().data_dir)?.clear()?;
                            }
                        }
                        Ok(())
                    });
                },
            ));
        }
        let number = |n: Option<u64>| n.map(|v| v.to_string()).unwrap_or_else(|| "—".into());
        let mut cards = self.row().gap_3();
        for (key, value) in [
            (
                "duration",
                recorded
                    .map(|v| self.duration(v as f64))
                    .unwrap_or_else(|| "—".to_string()),
            ),
            ("reportedInput", number(totals.input)),
            ("reportedOutput", number(totals.output)),
            ("rate", totals.rate()),
        ] {
            cards = cards.child(
                self.card()
                    .flex_1()
                    .child(self.label(self.t(&format!("desktopUsage.{key}"))))
                    .child(
                        div()
                            .text_size(px(22. * self.scale()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    ),
            );
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.label(self.t("desktopUsage.description")))
            .child(toolbar);
        if self.usage_tab == 0 {
            let mut categories = self.row().gap_3();
            for (i, (label, icon)) in [
                ("asrRecords", "mic"),
                ("processing", "sparkle"),
                ("omniRecords", "layout"),
                ("ttsUsage", "play"),
            ]
            .into_iter()
            .enumerate()
            {
                categories = categories.child(
                    self.card()
                        .flex_1()
                        .child(
                            self.row()
                                .child(crate::assets::icon(icon))
                                .child(self.label(self.t(&format!("desktopUsage.{label}")))),
                        )
                        .child(
                            div()
                                .text_size(px(22. * self.scale()))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(
                                    counts
                                        .get(i)
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "—".to_string()),
                                ),
                        ),
                );
            }
            body = body.child(categories);
        }
        body = body.child(cards);
        if self.usage_tab == 0 {
            let peak = days.iter().max().copied().unwrap_or_default().max(1);
            let mut graph = div().flex().gap_2().items_end();
            for (i, count) in days.iter().enumerate() {
                let day = first + Days::new(i as u64);
                graph = graph.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .when(*count > 0, |col| col.child(self.label(count.to_string())))
                        .child(
                            div()
                                .w_full()
                                .h(px((120. * *count as f32 / peak as f32).max(2.)))
                                .rounded(px(4.))
                                .bg(if day == today {
                                    self.colors.accent
                                } else {
                                    self.colors.bar
                                }),
                        )
                        .child(
                            self.label(
                                day.format(if self.usage_days == 7 { "%m/%d" } else { "%d" })
                                    .to_string(),
                            ),
                        ),
                );
            }
            body = body.child(self.card().child(self.t("desktopUsage.daily")).child(graph));
        }
        let mut table = self.card();
        let mut header = self
            .row()
            .child(div().flex_1().child(self.t(if self.usage_tab == 0 {
                "desktopUsage.models"
            } else {
                "desktopUsage.calls"
            })));
        for key in ["succeeded", "failed", "input", "output", "rate"] {
            header = header.child(
                self.label(self.t(&format!("desktopUsage.{key}")))
                    .w(px(94.)),
            );
        }
        table = table.child(header);
        let mut rows: Vec<_> = groups.into_iter().collect();
        rows.sort_by_key(|(_, total)| std::cmp::Reverse(total.calls));
        for (name, total) in rows {
            let mut row = self
                .row()
                .border_t_1()
                .border_color(self.colors.line)
                .pt_3()
                .child(div().flex_1().truncate().child(name));
            for value in [
                total.succeeded.to_string(),
                total.failed.to_string(),
                number(total.input),
                number(total.output),
                total.rate(),
            ] {
                row = row.child(div().w(px(94.)).truncate().child(value));
            }
            table = table.child(row);
        }
        if totals.calls == 0 {
            table = table.child(self.label(self.t("overview.metricNoData")));
        }
        body.child(table)
    }
}
