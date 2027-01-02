use crate::{DateFormat, Desktop, Effect, Picker, runtime::page, shell::Page as Route, ui::*};
use openless_facade::{dictation::DictationCommand, history::*, *};
use std::collections::BTreeSet;

mod actions;
mod detail;
mod materials;
mod playback;

#[derive(Default)]
pub(super) struct History {
    pub records: Vec<DictationRecord>,
    pub retention: Option<HistoryState>,
    pub export_directory: Option<(LocationId, String)>,
    next: Option<PageCursor>,
    query: [String; 2],
    selected: [Option<RecordId>; 2],
    detail: bool,
    selecting: bool,
    checked: BTreeSet<RecordId>,
    copying: Option<RequestId>,
    pub(super) reveal: Option<Id>,
    tab: detail::Tab,
    result: Option<(OperationId, DictationRecord)>,
    channel: Option<ChannelId>,
    eligible: [Vec<ChannelId>; 2],
    preview_request: u64,
    processing: bool,
    preview_raw: bool,
    correction: String,
    style: Option<StyleId>,
    playback: playback::Player,
    materials: materials::Materials,
}
fn selectable_record(record: &DictationRecord) -> bool {
    record.source != RecordSource::QuickNote && !record.original_text.is_empty()
}
impl Desktop {
    pub(crate) fn processing_channels(&mut self) {
        self.query(
            || SnapshotRequest::ProcessingChannels,
            |d, p| {
                if let Projection::ProcessingChannels {
                    recognition,
                    polish,
                } = p
                {
                    d.history.eligible = [recognition.clone(), polish.clone()]
                }
            },
        );
    }
    fn notes(&self) -> bool {
        self.nav.page == Route::Notes
    }
    pub(super) fn refresh_history(&mut self) {
        self.query(
            || SnapshotRequest::History,
            |d, p| {
                if let Projection::History(state) = p {
                    d.history.retention = Some(state.clone())
                }
            },
        );
        match self.nav.page {
            Route::Overview => {
                self.read_records(None);
                self.read_metrics()
            }
            Route::History | Route::Notes => self.read_records(None),
            Route::Usage => self.read_metrics(),
            _ => {}
        }
    }
    pub(super) fn read_records(&mut self, after: Option<PageCursor>) {
        let route = self.nav.page;
        let notes = self.notes();
        let search = &self.history.query[notes as usize];
        let append = after.is_some();
        let query = HistoryQuery {
            source: notes.then_some(RecordSource::QuickNote),
            text: (route != Route::Overview && !search.is_empty()).then(|| search.clone()),
            time: None,
            channel: None,
            page: page(after),
        };
        self.query(
            move || SnapshotRequest::Records(query.clone()),
            move |d, p| {
                if d.nav.page != route {
                    return;
                }
                let Projection::Records(page) = p else { return };
                let history = &mut d.history;
                if !append {
                    history.records.clear()
                }
                history.records.extend_from_slice(&page.items);
                history.next = page.next.clone();
                let saved = &mut history.selected[notes as usize];
                if route != Route::Overview && !history.records.iter().any(|r| Some(r.id) == *saved)
                {
                    *saved = history.records.first().map(|r| r.id);
                    history.tab = detail::Tab::Result;
                    history.detail = false;
                }
                if !append && matches!(route, Route::History | Route::Notes) {
                    d.read_materials()
                }
            },
        );
    }
    pub(super) fn leave_history(&mut self) {
        self.history.materials = Default::default();
        self.stop_playback();
        self.history.detail = false;
        self.history.selecting = false;
        self.history.copying = None;
        self.history.checked.clear();
        self.clear_preview();
        self.history.tab = detail::Tab::Result;
    }
    pub(super) fn open_record(&mut self, id: RecordId, source: RecordSource) {
        let page = if source == RecordSource::QuickNote {
            Route::Notes
        } else {
            Route::History
        };
        self.history.query[(page == Route::Notes) as usize].clear();
        self.go(page);
        self.select_record(id);
    }
    fn select_record(&mut self, id: RecordId) {
        let index = self.notes() as usize;
        if self.history.selected[index] != Some(id) {
            self.stop_playback();
            self.clear_preview();
            self.history.tab = detail::Tab::Result;
        }
        self.history.selected[index] = Some(id);
        self.history.detail = true;
        self.read_materials();
    }
    fn search_records(&mut self, text: String) {
        self.stop_playback();
        self.clear_preview();
        let index = self.notes() as usize;
        self.history.query[index] = text;
        self.history.copying = None;
        self.history.checked.clear();
        self.history.detail = false;
        self.read_records(None);
    }
    pub(super) fn history_page(&self, u: &Ui) -> Control {
        let h = &self.history;
        let notes = self.notes();
        let narrow = u.env.width - 226. - 48. < 680.;
        let selected = h
            .records
            .iter()
            .find(|r| Some(r.id) == h.selected[notes as usize]);
        let (title, desc, search) = if notes {
            (
                "quickNote.title",
                "quickNote.desc",
                "quickNote.searchPlaceholder",
            )
        } else {
            ("history.title", "history.desc", "history.searchPlaceholder")
        };
        let mut controls = vec![
            u.field(search, &h.query[notes as usize], Self::search_records)
                .grow(),
        ];
        if notes {
            controls.push(u.icon("record-note", "quickNote.recording", "mic", |d| {
                d.command(Command::Dictation(DictationCommand::StartNote))
            }))
        }
        if !notes && !h.selecting {
            controls.push(u.icon("more-history", "nav.more", "more", Self::history_list_menu))
        }
        let mut list = vec![u.row(controls)];
        if h.selecting {
            list.push(self.selection_bar(u))
        }
        let mut rows = vec![];
        if h.records.is_empty() {
            if !h.query[notes as usize].is_empty() {
                rows.push(u.no_results(
                    "emptyStates.noResults.historyTitle",
                    "emptyStates.noResults.historyDesc",
                    &h.query[notes as usize],
                ));
                rows.push(u.empty_action(u.button(
                    "emptyStates.clearSearch",
                    Button::Secondary,
                    |d| d.search_records(String::new()),
                )));
            } else {
                let (title, description) = if notes {
                    (
                        "emptyStates.firstUse.quickNotesTitle",
                        "emptyStates.firstUse.quickNotesDesc",
                    )
                } else {
                    (
                        "emptyStates.firstUse.historyTitle",
                        "emptyStates.firstUse.historyDesc",
                    )
                };
                let trigger = self.shortcut_label(
                    u,
                    if notes {
                        lifecycle::HotkeyAction::QuickNote
                    } else {
                        lifecycle::HotkeyAction::Dictation
                    },
                );
                rows.push(u.illustrated(
                    openless_desktop_ui_kit::Illustration::HistoryList,
                    u.passive(
                        u.t(title),
                        Kind::Empty(u.fmt(description, &[("trigger", trigger)])),
                    ),
                ));
                rows.push(u.empty_action(u.button(
                    "emptyStates.firstUse.viewShortcuts",
                    Button::Secondary,
                    Self::open_shortcuts,
                )));
            }
        }
        for record in &h.records {
            let id = record.id;
            let selectable = selectable_record(record);
            let checked = selectable && h.checked.contains(&id);
            let current = if h.selecting {
                checked
            } else {
                h.selected[notes as usize] == Some(id)
            };
            let text = if record.final_text.is_empty() {
                &record.original_text
            } else {
                &record.final_text
            };
            let summary = text
                .trim()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect::<String>();
            let date = u
                .text(
                    u.history_stamp(record.captured_at),
                    11.,
                    Weight::Regular,
                    u.p.secondary,
                )
                .typography(|s| s.tabular = true)
                .lines(1)
                .grow();
            let time = u
                .text(
                    crate::metrics::elapsed(u, record.duration.as_millis() as u64),
                    10.,
                    Weight::Regular,
                    u.p.muted,
                )
                .typography(|s| {
                    s.tabular = true;
                    s.align = openless_desktop_ui_kit::TextAlign::Right
                })
                .width(44.);
            let style = self.record_style(u, record);
            let mut tags = vec![
                u.text(style, 11., Weight::Regular, u.p.secondary)
                    .line(14.)
                    .lines(1)
                    .fill(u.p.surface)
                    .round(6.)
                    .pad(3., 8.),
            ];
            if let Some(name) = &record.application {
                tags.push(
                    u.text(name, 11., Weight::Regular, u.p.muted)
                        .lines(1)
                        .grow(),
                )
            }
            let mut content = vec![];
            if h.selecting && selectable {
                let indicator = if checked {
                    vec![u.glyph("check", 13., u.p.background)]
                } else {
                    vec![]
                };
                content.push(
                    u.col(indicator)
                        .size(18., 18.)
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .round(4.)
                        .fill(if checked { u.p.blue } else { u.p.background })
                        .style(|l| l.border = true),
                );
            }
            content.push(
                u.col(vec![
                    u.row(vec![date, time]).gap(4.).height(16.),
                    u.text(&summary, 12., Weight::Regular, u.p.text)
                        .line(17.4)
                        .lines(2)
                        .height(35.)
                        .style(|l| l.clip = true),
                    u.row(tags).gap(4.),
                ])
                .gap(4.)
                .grow(),
            );
            let row = u
                .tap(
                    ("record", id),
                    summary,
                    Kind::ActionGroup(Axis::Row, content),
                    move |d| {
                        if d.history.selecting {
                            if !selectable {
                                return;
                            }
                            d.history.copying = None;
                            if !d.history.checked.remove(&id) {
                                d.history.checked.insert(id);
                            }
                        } else {
                            d.select_record(id)
                        }
                    },
                )
                .active_if(!h.selecting || selectable)
                .height(100.)
                .pad(8., 12.)
                .gap(8.)
                .align(Align::Center)
                .round(16.)
                .style(|l| {
                    l.background = current.then_some(u.p.subtle);
                    l.hover = Some(u.p.hover);
                    l.pressed = Some(u.p.active)
                });
            rows.push(self.animate_row(row, rows.len()));
        }
        if let Some(cursor) = h.next.clone() {
            rows.push(u.tap(
                "history-page-next",
                u.t("nav.more"),
                Kind::Button(Button::Ghost),
                move |d| d.read_records(Some(cursor.clone())),
            ))
        }
        list.push(u.col(rows).gap(4.).scroll(("records", notes)));
        let mut list = u.card(list).pad(12., 12.).gap(12.);
        if !narrow {
            list = list.style(|l| l.width_fraction = Some(0.323))
        } else {
            list = list.grow()
        }
        let mut body = vec![];
        if !narrow || !h.detail || selected.is_none() {
            body.push(list)
        }
        if !narrow || h.detail {
            if let Some(record) = selected {
                body.push(self.record_detail(u, record, narrow).grow())
            } else if !narrow {
                body.push(
                    u.empty(
                        "emptyStates.firstUse.historyDetailTitle",
                        "emptyStates.firstUse.historyDetailDesc",
                    )
                    .grow(),
                )
            }
        }
        u.col(vec![
            u.header(title, desc, vec![]),
            u.row(body).align(Align::Stretch).gap(16.).grow(),
        ])
        .gap(24.)
    }
    pub(crate) fn originals_copied(&mut self, request: RequestId, success: bool) {
        if self.history.copying != Some(request) {
            return;
        }
        self.history.copying = None;
        if success {
            self.history.selecting = false;
            self.history.checked.clear();
            self.notice("common.copied")
        } else {
            self.error("insertFallbackCard.copyFailed")
        }
    }
    fn selection_bar(&self, u: &Ui) -> Control {
        let active = self
            .history
            .records
            .iter()
            .any(|r| selectable_record(r) && self.history.checked.contains(&r.id));
        u.row(vec![
            u.button("history.selectAllOriginals", Button::Ghost, |d| {
                d.history.copying = None;
                d.history.checked = d
                    .history
                    .records
                    .iter()
                    .filter(|r| selectable_record(r))
                    .map(|r| r.id)
                    .collect()
            }),
            u.button("history.copyOriginals", Button::Secondary, |d| {
                let text = d
                    .history
                    .records
                    .iter()
                    .filter(|r| selectable_record(r) && d.history.checked.contains(&r.id))
                    .map(|r| r.original_text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let request = RequestId(d.new_id());
                d.history.copying = Some(request);
                d.effects.push(Effect::CopyOriginals { request, text });
            })
            .active_if(active),
            u.icon("cancel-history", "common.cancel", "close", |d| {
                d.history.copying = None;
                d.history.selecting = false;
                d.history.checked.clear()
            }),
        ])
        .wrap()
    }
}
