//! Only History exposes list actions. Recording actions target one revision.
use super::*;

fn entry(u: &Ui, key: &'static str, icon: &str, on: impl Fn(&mut Desktop) + 'static) -> Control {
    u.tap(key, u.t(key), icon_kind(icon, false, false), on)
        .height(32.)
}
impl Desktop {
    pub(super) fn history_list_menu(&mut self) {
        self.dialog("nav.more", |d, u| {
            let can_select = d.history.records.iter().any(selectable_record);
            vec![
                entry(u, "history.selectOriginals", "textSelect", |d| {
                    d.cancel_dialog();
                    d.history.selecting = true;
                })
                .active_if(!d.history.selecting && can_select),
                u.divider(),
                u.tap(
                    "history-clear",
                    u.t("common.clear"),
                    Kind::IconButton {
                        icon: "trash".into(),
                        icon_only: false,
                        active: false,
                        variant: Button::Destructive,
                    },
                    move |d| {
                        d.confirm("common.clear", "history.confirmClearLocal", move |d| {
                            if d.nav.page == Route::History {
                                d.command(Command::History(HistoryCommand::DeleteAll {
                                    source: None,
                                }))
                            }
                        })
                    },
                )
                .active_if(
                    d.history
                        .records
                        .iter()
                        .any(|r| r.source != RecordSource::QuickNote),
                )
                .height(32.),
            ]
        });
        self.present_as(DialogStyle::Popover {
            anchor: identity("more-history"),
            width: 264.,
        })
    }
    fn note_directory_menu(&self, u: &Ui, items: &mut Vec<Control>) {
        let current = &self.history.export_directory;
        let action = if current.is_some() {
            "history.changeSaveDirectory"
        } else {
            "history.saveDirectory"
        };
        items.push(u.divider());
        items.push(entry(u, action, "folder", |d| {
            d.effects.push(Effect::Pick(Picker::NoteDirectory))
        }));
        if let Some((_, label)) = current {
            items.push(u.document(label));
            items.push(entry(u, "history.resetSaveDirectory", "x", |d| {
                d.cancel_dialog();
                d.effects.push(Effect::SetNoteDirectory(None))
            }));
        }
    }
    pub(super) fn record_menu(&mut self, id: RecordId, revision: Revision) {
        self.dialog("history.actionMenu", move |d, u| {
            let Some(record) = d
                .history
                .records
                .iter()
                .find(|r| r.id == id && r.revision == revision)
            else {
                return vec![u.hint("quickNote.noTranscript")];
            };
            if d.history.selected[d.notes() as usize] != Some(id) {
                return vec![u.hint("quickNote.noTranscript")];
            }
            let mut items = vec![];
            if let Some(recording) = record.recording {
                items.push(entry(u, "history.playRecording", "play", move |d| {
                    d.cancel_dialog();
                    d.play(recording, 0)
                }));
                let note = record.source == RecordSource::QuickNote;
                items.push(entry(u, "history.exportRecording", "download", move |d| {
                    d.cancel_dialog();
                    let directory = d.history.export_directory.as_ref().map(|v| v.0);
                    d.submit(
                        Command::History(HistoryCommand::Export(recording)),
                        move |d, _, output| {
                            if let OperationOutput::Recording(data) = output {
                                let target = if note {
                                    crate::Export::NoteRecording { directory }
                                } else {
                                    crate::Export::Recording
                                };
                                d.effects.push(Effect::Save(target, data))
                            }
                        },
                    )
                }));
                items.push(u.divider());
                items.push(
                    entry(u, "history.retranscribe", "refresh", move |d| {
                        d.reprocess_dialog(id, revision, true)
                    })
                    .active_if(!d.history.processing),
                );
            }
            items.push(
                entry(u, "history.repolish.title", "sparkle", move |d| {
                    d.reprocess_dialog(id, revision, false)
                })
                .active_if(!d.history.processing && !record.original_text.is_empty()),
            );
            if d.notes() {
                d.note_directory_menu(u, &mut items)
            } else if !record.final_text.is_empty() {
                items.push(entry(u, "historyLearning.title", "pencil", move |d| {
                    d.review_record(id)
                }));
            }
            items
        });
        self.present_as(DialogStyle::Popover {
            anchor: identity(("record-menu", id)),
            width: 264.,
        })
    }
}
