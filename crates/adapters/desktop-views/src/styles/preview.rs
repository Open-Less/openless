//! Only the three static runtime helpers are shown. No active application,
//! cursor selection, history or private vocabulary is collected by this view.
use super::*;

#[derive(Default)]
pub(super) struct Runtime {
    ticket: u64,
    due: Option<MonotonicTick>,
    result: Option<StyleRuntimePreview>,
    failed: bool,
}
impl Desktop {
    pub(super) fn queue_preview(&mut self, immediate: bool) {
        self.styles.preview = Runtime::default();
        if self.styles.selection {
            return;
        }
        let now = self.env.uptime.0;
        self.styles.preview.ticket = self.new_id();
        self.styles.preview.due = Some(MonotonicTick(if immediate {
            now
        } else {
            now.saturating_add(220_000_000)
        }));
        if immediate {
            self.preview_if_due()
        }
    }
    pub(crate) fn preview_if_due(&mut self) {
        let current = &mut self.styles.preview;
        if !current.due.is_some_and(|time| time <= self.env.uptime) {
            return;
        }
        current.due = None;
        let ticket = current.ticket;
        let Some(pack) = &self.styles.draft else {
            return;
        };
        self.receipt_snapshot(
            SnapshotRequest::StyleRuntime {
                instruction: pack.document.instruction.clone(),
                output_language: pack.document.output_language.clone(),
                mode: pack.metadata.base_mode,
            },
            move |d, result| {
                let current = &mut d.styles.preview;
                if current.ticket == ticket {
                    if let Some(Projection::StyleRuntime(helpers)) = result {
                        current.result = Some(helpers.clone())
                    } else {
                        current.failed = true
                    }
                }
            },
        )
    }
    pub(super) fn runtime_helpers(&self, u: &Ui) -> Control {
        let mut rows = vec![
            u.col(vec![
                u.heading("style.pack.runtimeTitle"),
                u.hint("style.pack.runtimeDesc"),
            ])
            .gap(4.),
        ];
        let runtime = &self.styles.preview;
        if let Some(result) = &runtime.result {
            for (key, value) in [
                ("Context", &result.context),
                ("Hotword", &result.hotword),
                ("History", &result.history),
            ] {
                let text = |part: &str| u.t(&format!("style.pack.runtime{key}{part}"));
                let active = value.is_some();
                let body = value
                    .as_ref()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .unwrap_or_else(|| text("Empty"));
                let badge = u
                    .text(
                        u.t(if active {
                            "style.pack.runtimeActive"
                        } else {
                            "style.pack.runtimeInactive"
                        }),
                        11.5,
                        Weight::Medium,
                        if active { u.p.green } else { u.p.muted },
                    )
                    .pad(3., 7.)
                    .fill(u.p.surface)
                    .round(9.);
                rows.push(
                    u.col(vec![
                        u.row(vec![
                            u.text(text("Title"), 13., Weight::Medium, u.p.ink).grow(),
                            badge,
                        ]),
                        u.text(text("Desc"), 11.5, Weight::Regular, u.p.secondary),
                        u.text(
                            body,
                            12.,
                            Weight::Regular,
                            if active { u.p.text } else { u.p.secondary },
                        )
                        .typography(|s| s.selectable = true),
                    ])
                    .pad(12., 12.)
                    .gap(4.)
                    .fill(u.p.background)
                    .round(8.),
                )
            }
        } else if runtime.failed {
            rows.push(u.text(
                u.fmt(
                    "style.pack.runtimePreviewFailed",
                    &[("err", u.t("common.operationFailed"))],
                ),
                12.,
                Weight::Regular,
                u.p.red,
            ))
        } else {
            for _ in 0..3 {
                rows.push(u.loading().height(76.))
            }
        }
        rows.push(u.text(
            u.t("style.pack.runtimePreviewOmittedFrontApp"),
            11.5,
            Weight::Regular,
            u.p.secondary,
        ));
        u.card(rows).gap(12.)
    }
}
