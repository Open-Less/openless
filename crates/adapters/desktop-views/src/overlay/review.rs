use super::*;

#[derive(Default)]
pub(super) struct Review {
    draft: Option<String>,
    owner: Option<(SessionId, TargetReceipt, Revision)>,
    pending: Option<u64>,
}

fn final_text(p: &SelectionPreview) -> String {
    p.changes
        .iter()
        .filter_map(|c| match c {
            Change::Inserted(s) | Change::Unchanged(s) => Some(s.as_str()),
            Change::Removed(_) => None,
        })
        .collect()
}
impl Review {
    pub(super) fn observe(&mut self, state: &AssistState) {
        let AssistState::Reviewing { session, preview } = state else {
            *self = Self::default();
            return;
        };
        let owner = (*session, preview.target, preview.revision);
        if self.owner == Some(owner) {
            return;
        }
        let committed = self.pending.is_some()
            && self
                .owner
                .is_some_and(|(id, target, _)| id == *session && target == preview.target)
            && self
                .draft
                .as_ref()
                .is_some_and(|text| *text == final_text(preview));
        if !committed {
            *self = Self::default()
        }
        self.owner = Some(owner);
    }
}
impl Desktop {
    fn submit_review(&mut self) {
        if self.overlay.review.pending.is_some() {
            return;
        }
        let Some((session, target, revision)) = self.overlay.review.owner else {
            return;
        };
        let Some(text) = self.overlay.review.draft.clone() else {
            return self.command(Command::Assist(AssistCommand::Apply { session, revision }));
        };
        if text.trim().is_empty() {
            return;
        }
        let request = self.new_id();
        self.overlay.review.pending = Some(request);
        self.start_tracked(
            Command::Assist(AssistCommand::EditPreview {
                session,
                revision,
                text: text.clone(),
            }),
            move |d| {
                if d.overlay.review.pending == Some(request) {
                    d.overlay.review.pending = None
                }
            },
            |_, _| {},
            move |d, _, outcome| {
                if d.overlay.review.pending != Some(request) {
                    return;
                }
                if let Err(error) = outcome {
                    d.overlay.review.pending = None;
                    d.operation_error(error);
                    return;
                }
                d.receipt_snapshot(SnapshotRequest::Assist, move |d, snapshot| {
                    if d.overlay.review.pending != Some(request) {
                        return;
                    }
                    d.overlay.review.pending = None;
                    let Some(Projection::Assist(
                        state @ AssistState::Reviewing {
                            session: owner,
                            preview,
                        },
                    )) = snapshot
                    else {
                        return;
                    };
                    if *owner != session
                        || preview.target != target
                        || preview.revision == revision
                        || final_text(preview) != text
                    {
                        d.error("desktop.interfaceConflict");
                        return;
                    }
                    d.show_assist(state.clone());
                    d.command(Command::Assist(AssistCommand::Apply {
                        session,
                        revision: preview.revision,
                    }));
                })
            },
        )
    }
    pub(super) fn review_panel(
        &self,
        u: &Ui,
        session: SessionId,
        preview: &SelectionPreview,
    ) -> Control {
        let revision = preview.revision;
        let state = &self.overlay.review;
        let pending = state.pending.is_some();
        let initial = final_text(preview);
        let value = state.draft.clone().unwrap_or_else(|| initial.clone());
        let ready = !pending && !value.trim().is_empty();
        let source = preview
            .changes
            .iter()
            .filter_map(|c| match c {
                Change::Unchanged(s) | Change::Removed(s) => Some(s.as_str()),
                Change::Inserted(_) => None,
            })
            .collect::<String>();
        let result = u
            .live(
                ("selection", session, revision),
                u.t("selectionPolishPreview.resultLabel"),
                Kind::DiffEditor {
                    value,
                    changes: if state.draft.is_none() {
                        preview.changes.clone()
                    } else {
                        vec![]
                    },
                    rows: 7,
                },
                move |d, event| {
                    if let Intent::Edit(_, text) = event {
                        d.overlay.review.draft = (text != initial).then_some(text);
                    }
                },
            )
            .active_if(!pending)
            .style(|l| l.hide_label = true)
            .grow();
        let versions = [
            (
                false,
                "selectionPolishPreview.undoVersion",
                "restore",
                preview.can_undo,
            ),
            (
                true,
                "selectionPolishPreview.redoVersion",
                "repeat",
                preview.can_redo,
            ),
        ];
        let mut tools = Vec::new();
        for (redo, label, glyph, available) in versions {
            if redo {
                tools.push(u.col(vec![]).width(1.).height(12.).fill(u.p.line))
            }
            tools.push(
                u.icon(("review-version", redo), label, glyph, move |d| {
                    d.command(Command::Assist(AssistCommand::ReviewVersion {
                        session,
                        revision,
                        redo,
                    }))
                })
                .size(22., 22.)
                .active_if(!pending && available)
                .tooltip(u.t(label)),
            );
        }
        let field = u
            .live(
                "instruction",
                u.t("selectionPolishPreview.instructionPlaceholder"),
                u.input_kind(
                    "selectionPolishPreview.instructionPlaceholder",
                    &self.overlay.instruction,
                    Field::Single,
                ),
                |d, event| match event {
                    Intent::Edit(_, v) => d.overlay.instruction = v,
                    Intent::Activate(_) => d.rewrite(),
                    _ => {}
                },
            )
            .grow()
            .height(34.)
            .style(|l| l.hide_label = true)
            .active_if(!pending);
        u.col(vec![
            u.heading("selectionPolishPreview.title"),
            u.text(
                u.t("selectionPolishPreview.subtitle"),
                12.,
                Weight::Regular,
                u.p.secondary,
            )
            .line(16.),
            u.col(vec![
                u.text(
                    format!("{}{}", u.t("selectionPolishPreview.sourcePrefix"), source),
                    12.,
                    Weight::Regular,
                    u.p.secondary,
                )
                .line(15.),
            ])
            .pad(5., 10.)
            .round(8.)
            .fill(u.p.card)
            .scroll("source-preview")
            .style(|l| {
                l.grow = false;
                l.max_height = Some(40.)
            }),
            u.row(vec![
                u.text(
                    u.t("selectionPolishPreview.resultLabel"),
                    12.,
                    Weight::Semibold,
                    u.p.ink,
                )
                .grow(),
                u.row(tools)
                    .gap(2.)
                    .pad(2., 2.)
                    .round(8.)
                    .fill(u.p.surface)
                    .height(26.),
            ])
            .height(26.),
            result,
            u.row(vec![
                field,
                u.icon("ask-revision", "qa.composerSend", "send", Self::rewrite)
                    .active_if(!pending && !self.overlay.instruction.trim().is_empty())
                    .size(34., 34.),
            ])
            .height(34.),
            u.footer(vec![
                u.button(
                    "selectionPolishPreview.cancel",
                    Button::Secondary,
                    Self::dismiss_assist,
                )
                .height(32.),
                u.button(
                    "selectionPolishPreview.confirmReplace",
                    Button::Primary,
                    Self::submit_review,
                )
                .height(32.)
                .active_if(ready),
            ]),
        ])
    }
}
