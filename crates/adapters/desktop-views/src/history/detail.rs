use super::*;

#[derive(Default, Copy, Clone, PartialEq, Eq, Hash)]
pub(super) enum Tab {
    Original,
    #[default]
    Result,
    Preview,
}
impl Desktop {
    pub(super) fn record_detail(&self, u: &Ui, r: &DictationRecord, narrow: bool) -> Control {
        let (id, revision) = (r.id, r.revision);
        let mut bar = vec![];
        if narrow {
            bar.push(
                u.icon("back-history", "history.backToList", "chevLeft", |d| {
                    d.stop_playback();
                    d.history.detail = false
                }),
            )
        }
        bar.push(
            u.text(
                u.env
                    .resources
                    .timestamp(r.captured_at, DateFormat::DateTime),
                15.,
                Weight::Semibold,
                u.p.ink,
            )
            .grow(),
        );
        if !self.history.selecting {
            bar.push(u.icon("delete-record", "common.delete", "trash", move |d| {
                d.confirm("common.delete", "history.confirmDeleteLocal", move |d| {
                    d.command(Command::History(HistoryCommand::Delete {
                        record: id,
                        expected_revision: revision,
                    }))
                })
            }));
            let owner = ("record-menu", id);
            bar.push(u.icon(owner, "history.actionMenu", "more", move |d| {
                d.record_menu(id, revision)
            }));
        }
        let result = self.history.result.as_ref().filter(|(_, v)| v.id == id);
        let mut tabs = vec![];
        let tab = self.history.tab;
        for (value, key) in [
            (Tab::Result, "history.stepPolish"),
            (Tab::Original, "history.rawLabel"),
            (Tab::Preview, "history.repolish.resultTitle"),
        ] {
            if (value == Tab::Original && r.original_text.is_empty())
                || (value == Tab::Preview && result.is_none())
            {
                continue;
            }
            tabs.push(
                u.tap(
                    ("document", value),
                    if value == Tab::Preview {
                        let name = self
                            .providers
                            .iter()
                            .flat_map(|p| &p.configuration.channels)
                            .find(|c| Some(c.id) == self.history.channel)
                            .map(|c| c.name.clone())
                            .unwrap_or_default();
                        u.fmt(key, &[("name", name)])
                    } else {
                        u.t(key)
                    },
                    Kind::Segment {
                        active: tab == value,
                        compact: narrow,
                    },
                    move |d| d.history.tab = value,
                )
                .width(if value == Tab::Preview { 164. } else { 102. }),
            )
        }
        let text = match tab {
            Tab::Original => &r.original_text,
            Tab::Preview => result.map_or(&r.final_text, |(_, r)| {
                if self.history.preview_raw {
                    &r.original_text
                } else {
                    &r.final_text
                }
            }),
            Tab::Result if r.final_text.is_empty() => &r.original_text,
            Tab::Result => &r.final_text,
        };
        let mut metadata = vec![
            u.text(self.record_style(u, r), 12., Weight::Medium, u.p.secondary)
                .lines(1),
        ];
        if let Some(app) = &r.application {
            metadata.push(u.app_icon(app, 16.));
            metadata.push(u.text(app, 12., Weight::Regular, u.p.muted).lines(1))
        }
        if r.source != RecordSource::QuickNote
            && let Some(status) = r.delivery
        {
            let (key, tone) = match status {
                DeliveryStatus::Inserted => ("history.inserted", Tone::Success),
                DeliveryStatus::Copied => ("common.copied", Tone::Neutral),
                DeliveryStatus::Failed => ("desktop.insertBlocked", Tone::Danger),
                DeliveryStatus::Unknown => ("desktop.insertUnconfirmed", Tone::Warning),
            };
            metadata.push(u.passive(u.t(key), Kind::Tag(tone)));
        }
        let mut top = vec![u.row(bar), u.row(metadata).wrap()];
        let mut pipeline = vec![];
        for (key, step) in [
            ("overview.asrKind", &r.pipeline.recognition),
            ("overview.llmKind", &r.pipeline.polish),
        ] {
            if step == &PipelineStage::default() {
                continue;
            }
            let mut row = vec![u.text(u.t(key), 11., Weight::Medium, u.p.muted)];
            if let Some(provider) = step.provider.as_ref().or(step.service.as_ref()) {
                row.push(u.text(provider, 12., Weight::Medium, u.p.text).lines(1))
            }
            if let Some(model) = &step.model {
                row.push(u.text(model, 12., Weight::Regular, u.p.secondary).lines(1))
            }
            if let Some(ms) = step.latency_ms {
                row.push(u.text(
                    u.count("common.durationMillis", ms),
                    11.,
                    Weight::Regular,
                    u.p.muted,
                ))
            }
            if !pipeline.is_empty() {
                pipeline.push(u.glyph("arrowRight", 14., u.p.muted))
            }
            pipeline.push(u.row(row).gap(8.).pad(4., 12.).round(13.).fill(u.p.surface));
        }
        if !pipeline.is_empty() {
            top.push(u.row(pipeline).wrap())
        }
        if let Some(recording) = r.recording {
            top.push(self.playback(u, recording, r.duration.as_millis() as u64))
        }
        let copy = if tab == Tab::Original {
            "history.copyOriginal"
        } else {
            "common.copy"
        };
        let displayed = text.clone();
        let copy_button = u
            .icon("copy-document", copy, "copy", move |d| {
                d.effects.push(Effect::Copy(displayed.clone()))
            })
            .active_if(!text.is_empty());
        let document = if text.is_empty() {
            u.hint("quickNote.noTranscript")
        } else {
            u.document(text).line(22.5).typography(|s| s.size = 13.5)
        };
        top.push(
            u.card(vec![
                u.row(vec![u.segments(tabs), copy_button])
                    .justify(Justify::Between)
                    .wrap(),
                u.col(vec![document]).scroll(("transcript", id, tab)),
            ])
            .grow(),
        );
        if tab != Tab::Preview
            && let Some(materials) = self.material_bar(u, r)
        {
            top.push(materials)
        }
        let mut actions = vec![];
        if let Some((operation, _)) = result {
            let operation = *operation;
            let apply = if r.source == RecordSource::QuickNote {
                "quickNote.applyResult"
            } else {
                "history.repolish.apply"
            };
            actions.push(u.button(apply, Button::Primary, move |d| {
                d.submit(
                    Command::History(HistoryCommand::ApplyPreview(operation)),
                    move |d, _, _| {
                        if d.history.result.as_ref().is_some_and(|v| v.0 == operation) {
                            d.history.result = None;
                            d.history.tab = Tab::Result;
                        }
                    },
                )
            }));
            actions.push(u.button("history.repolish.clear", Button::Ghost, Self::clear_preview));
        }
        if !actions.is_empty() {
            top.push(u.row(actions).wrap())
        }
        u.card(top).pad(12., 12.).gap(10.)
    }
    pub(super) fn clear_preview(&mut self) {
        self.history.preview_request = self.new_id();
        self.history.processing = false;
        self.history.tab = Tab::Result;
        if let Some((id, _)) = self.history.result.take() {
            self.command(Command::History(HistoryCommand::DiscardPreview(id)))
        }
    }
    pub(super) fn review_record(&mut self, id: RecordId) {
        let Some(original) = self.history.records.iter().find(|r| r.id == id) else {
            return;
        };
        self.history.correction = original.final_text.clone();
        let expected_revision = original.revision;
        self.dialog("historyLearning.title", move |d, u| {
            let mut body = vec![];
            if let Some(r) = d.history.records.iter().find(|r| r.id == id) {
                body.extend([
                    u.heading("historyLearning.original"),
                    u.document(&r.final_text),
                    u.editor(
                        "corrected",
                        "historyLearning.corrected",
                        &d.history.correction,
                        Field::Multi(6),
                        |d, v| d.history.correction = v,
                    ),
                    u.button("historyLearning.review", Button::Primary, move |d| {
                        d.command(Command::Knowledge(knowledge::KnowledgeCommand::LearnEdit {
                            record: id,
                            expected_revision,
                            corrected: d.history.correction.clone(),
                        }))
                    })
                    .active_if(
                        d.history.correction != r.final_text && r.revision == expected_revision,
                    ),
                ]);
            }
            body.extend(d.suggestions(u, Some(id), false));
            body.push(u.button("common.close", Button::Secondary, Desktop::cancel_dialog));
            body
        })
    }
    pub(super) fn reprocess_dialog(&mut self, id: RecordId, revision: Revision, recognize: bool) {
        let Some(record) = self.history.records.iter().find(|r| r.id == id) else {
            return;
        };
        self.history.channel = if recognize {
            record.recognition_channel
        } else {
            record.polish_channel
        };
        self.history.style = None;
        let title = if recognize {
            "history.retranscribe"
        } else {
            "history.repolish.title"
        };
        self.dialog(title, move |d, u| {
            let channels = d.history.eligible[usize::from(!recognize)]
                .iter()
                .filter_map(|id| {
                    d.providers
                        .as_ref()?
                        .configuration
                        .channels
                        .iter()
                        .find(|c| c.id == *id)
                })
                .map(|c| (Some(c.id), c.name.clone()))
                .collect::<Vec<_>>();
            let available = channels.iter().any(|(id, _)| *id == d.history.channel);
            let mut controls = vec![u.picker(
                if recognize {
                    "history.stepAsr"
                } else {
                    "history.stepPolish"
                },
                channels,
                &d.history.channel,
                |d, v| d.history.channel = v,
            )];
            if !recognize {
                let mut styles = vec![(None, u.t("appStyles.useCurrent"))];
                styles.extend(d.style_choices());
                controls.push(u.picker(
                    "history.repolish.pickStyle",
                    styles,
                    &d.history.style,
                    |d, v| d.history.style = v,
                ));
            }
            controls.push(u.footer(vec![
                    u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                    u.button("common.confirmAction", Button::Primary, move |d| {
                        let Some(channel) = d.history.channel else {
                            return;
                        };
                        let mode = if recognize {
                            ReprocessMode::Retranscribe { channel }
                        } else {
                            ReprocessMode::Repolish { channel }
                        };
                        let style = d.history.style;
                        d.clear_preview();
                        let request = d.history.preview_request;
                        d.modal = None;
                        let command = HistoryCommand::Preview {
                            record: id,
                            expected_revision: revision,
                            mode,
                            style,
                        };
                        d.history.processing = true;
                        d.start_tracked(
                            Command::History(command),
                            move |d| {
                                if d.history.preview_request == request {
                                    d.history.processing = false
                                }
                            },
                            |_, _| {},
                            move |d, operation, result| {
                                if d.history.preview_request == request {
                                    d.history.processing = false
                                }
                                let result = match result {
                                    Ok(v) => v,
                                    Err(error) => {
                                        d.operation_error(error);
                                        return;
                                    }
                                };
                                if let OperationOutput::Reprocessed(record) = result {
                                    if request != d.history.preview_request
                                        || d.history.selected[d.notes() as usize] != Some(record.id)
                                    {
                                        d.command(Command::History(
                                            HistoryCommand::DiscardPreview(operation),
                                        ));
                                        return;
                                    }
                                    d.history.result = Some((operation, record));
                                    d.history.preview_raw = recognize;
                                    d.history.tab = Tab::Preview;
                                }
                                d.notice(if recognize {
                                    "desktop.retranscribeDone"
                                } else {
                                    "desktop.repolishDone"
                                });
                            },
                        );
                    })
                    .active_if(available),
                ]));
            controls
        });
    }
}
