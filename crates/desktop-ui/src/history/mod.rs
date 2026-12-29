mod audio;
mod detail;
mod feedback;
use crate::{
    locale::Language,
    overview::local_time,
    playback::Clip,
    shell::{CopyStatus, Page, Workspace},
    ui::{ListDeleteCollapse, OverlayScroll, Popconfirm, SemanticText},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    DictationSession, HistorySource, OpenLessBackend, api::history_learning::LearningResult,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Default, PartialEq, Eq, Clone, Copy, Hash)]
enum Tab {
    #[default]
    Result,
    Original,
    Polish,
    Recognition,
}
#[derive(Clone)]
pub(crate) struct Polished {
    pub(crate) text: SharedString,
    pub(crate) pack: String,
    pub(crate) title: SharedString,
}
#[derive(Default)]
struct Polishing {
    pack: String,
    results: Vec<Polished>,
    error: Option<SharedString>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Polish,
    Recognition,
    Apply,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingOpen {
    id: String,
    seq: u64,
    min_revision: u64,
    already_visible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingOpenOutcome {
    None,
    Waiting,
    Found { index: usize, source: HistorySource },
    Missing { id: String },
}

const HISTORY_ROW_DP: f32 = 104.;
const SPLIT_CONTENT_DP: f32 = 680.;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum HistoryLayout {
    List,
    Detail,
    Split,
}

impl HistoryLayout {
    fn narrow(window_dp: f32) -> bool {
        window_dp - crate::shell::SIDEBAR_WIDTH_DP - 2. * 24. < SPLIT_CONTENT_DP
    }
}

struct RemovedRecord {
    record: DictationSession,
    slot: usize,
}

#[derive(Default)]
pub struct History {
    tab: Tab,
    tab_dir: i8,
    originals: Option<HashSet<String>>,
    visible: Vec<usize>,
    visible_ids: Vec<String>,
    can_clear: bool,
    query: String,
    notes: bool,
    dirty: bool,
    pub(crate) snapshot_generation: u64,
    pub(crate) loaded_revision: Option<u64>,
    pending_open: Option<PendingOpen>,
    pub(crate) missing_open: Option<String>,
    open_seq: u64,
    detail: bool,
    layout: Option<HistoryLayout>,
    list: UniformListScrollHandle,
    removed: Option<RemovedRecord>,
    reveal: bool,
    playing: Option<Clip>,
    polish: Option<Polishing>,
    saved_polishes: HashMap<String, Vec<Polished>>,
    recognition: Option<Result<SharedString, SharedString>>,
    saved_recognitions: HashMap<String, SharedString>,
    pending: Option<Pending>,
    generation: u64,
    audio_missing: bool,
    audio_error: Option<SharedString>,
    inspected: bool,
    audio_duration: Option<u64>,
    saved_selected: Option<String>,
    saved_notes_selected: Option<String>,
    learning: Option<(String, String, LearningResult)>,
    learning_done: Option<String>,
    learning_error: Option<SharedString>,
    content: ScrollHandle,
    panels: crate::motion::Surface,
    document: crate::motion::Surface,
    pub(crate) audio_view: Option<Entity<audio::AudioPlayerView>>,
    list_view: Option<Entity<HistoryListView>>,
    list_key: u64,
    doc_view: Option<Entity<detail::HistoryDocumentView>>,
    doc_key: u64,
    materials_inspected: bool,
    verified_materials: HashSet<(String, u32)>,
    materials_revision: u64,
    escaped_html: RefCell<Option<(String, u64, SharedString)>>,
}

struct HistoryListView {
    workspace: WeakEntity<Workspace>,
    search: Option<Entity<gpui_component::input::InputState>>,
    search_hint: SharedString,
    narrow: bool,
    notes: bool,
}

impl Render for HistoryListView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div();
        };
        let Some(search_state) = self.search.clone() else {
            return div();
        };
        ws.read(cx).render_history_list(
            &ws,
            search_state,
            self.search_hint.clone(),
            self.notes,
            window,
        )
    }
}

impl History {
    pub fn invalidate(&mut self) {
        self.snapshot_generation = self.snapshot_generation.wrapping_add(1);
        self.dirty = true;
        self.materials_inspected = false;
        self.verified_materials.clear();
        self.materials_revision = self.materials_revision.wrapping_add(1);
        *self.escaped_html.borrow_mut() = None;
    }
    pub(crate) fn has_query(&self) -> bool {
        !self.query.is_empty()
    }
    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    pub(crate) fn set_detail(&mut self, open: bool) {
        self.detail = open;
    }

    fn layout(&mut self, width: f32, selected: bool) -> HistoryLayout {
        let narrow = HistoryLayout::narrow(width);
        if narrow && self.layout == Some(HistoryLayout::Split) {
            // A split selection is an anchor, not a request to push a page.
            self.detail = false;
            self.reveal = true;
        }
        let next = if !narrow {
            HistoryLayout::Split
        } else if self.detail && selected {
            HistoryLayout::Detail
        } else {
            HistoryLayout::List
        };
        if self.layout == Some(HistoryLayout::Detail) && next != HistoryLayout::Detail {
            self.reveal = true;
        }
        self.layout = Some(next);
        next
    }
    pub(crate) fn begin_open(&mut self, id: &str, min_revision: u64, already_visible: bool) -> u64 {
        self.open_seq = self.open_seq.wrapping_add(1).max(1);
        let seq = self.open_seq;
        self.missing_open = None;
        self.pending_open = Some(PendingOpen {
            id: id.to_owned(),
            seq,
            min_revision,
            already_visible,
        });
        seq
    }
    pub(crate) fn clear_pending_open(&mut self) {
        self.open_seq = self.open_seq.wrapping_add(1).max(1);
        self.pending_open = None;
    }
    pub(crate) fn resolve_pending_open(
        &mut self,
        records: &[DictationSession],
        loaded_revision: u64,
        current_revision: u64,
        has_more_refresh: bool,
    ) -> PendingOpenOutcome {
        let Some(pending) = self.pending_open.clone() else {
            return PendingOpenOutcome::None;
        };
        if pending.seq != self.open_seq {
            self.pending_open = None;
            return PendingOpenOutcome::None;
        }
        if let Some((index, record)) = records.iter().enumerate().find(|(_, r)| r.id == pending.id)
        {
            self.pending_open = None;
            self.missing_open = None;
            return PendingOpenOutcome::Found {
                index,
                source: record.source,
            };
        }
        if has_more_refresh
            || loaded_revision < pending.min_revision
            || current_revision != loaded_revision
        {
            return PendingOpenOutcome::Waiting;
        }
        self.pending_open = None;
        PendingOpenOutcome::Missing { id: pending.id }
    }
    pub(crate) fn follows_latest(&self, selected: Option<&str>, first: Option<&str>) -> bool {
        !self.detail
            && self.pending_open.is_none()
            && self.missing_open.is_none()
            && self.query.is_empty()
            && self.playing.is_none()
            && self.pending.is_none()
            && self.learning.is_none()
            && self.originals.is_none()
            && self.list.0.borrow().base_handle.offset().y >= px(0.)
            && (selected.is_none() || selected == first)
    }

    pub(crate) fn show_latest(&mut self) {
        self.reveal = true;
        self.dirty = true;
        self.list.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub(crate) fn save_selected_for(&mut self, page: Page, selected: Option<String>) {
        match page {
            Page::History => self.saved_selected = selected,
            Page::QuickNote => self.saved_notes_selected = selected,
            _ => {}
        }
    }

    pub(crate) fn restored_selected_for(&self, page: Page) -> Option<String> {
        match page {
            Page::History => self.saved_selected.clone(),
            Page::QuickNote => self.saved_notes_selected.clone(),
            _ => None,
        }
    }

    pub(crate) fn clear_saved_state(&mut self) {
        self.saved_selected = None;
        self.saved_notes_selected = None;
        self.query.clear();
        self.dirty = true;
    }

    pub(crate) fn clear_query(&mut self) {
        self.query.clear();
        self.dirty = true;
    }

    pub(crate) fn restore_record_caches(&mut self, id: &str) {
        if let Some(saved) = self.saved_polishes.get(id).cloned() {
            self.polish = Some(Polishing {
                pack: saved.first().map(|p| p.pack.clone()).unwrap_or_default(),
                results: saved,
                error: None,
            });
        }
        if let Some(transcript) = self.saved_recognitions.get(id).cloned() {
            self.recognition = Some(Ok(transcript));
        }
    }

    pub fn leave(&mut self, core: &openless_core::OpenLessBackend) {
        self.originals = None;
        self.detail = false;
        self.layout = None;
        self.removed = None;
        self.reveal = true;
        self.clear_pending_open();
        self.missing_open = None;
        self.reset_record(core);
    }
    fn reset_record(&mut self, core: &OpenLessBackend) {
        self.playing = None;
        self.polish = None;
        self.recognition = None;
        self.pending = None;
        self.audio_missing = false;
        self.audio_error = None;
        self.inspected = false;
        self.audio_duration = None;
        self.materials_inspected = false;
        self.verified_materials.clear();
        self.materials_revision = self.materials_revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
        self.tab = Tab::Result;
        self.content.set_offset(Point::default());
        self.learning_done = None;
        self.learning_error = None;
        if let Some((_, token, _)) = self.learning.take() {
            core.cancel_history_learning(&token);
        }
    }
    fn filter(&mut self, records: &[DictationSession], query: String, notes: bool) {
        if self.dirty || self.query != query || self.notes != notes {
            let reset = self.query != query || self.notes != notes;
            let list = self.list.0.borrow().base_handle.clone();
            let offset = list.offset();
            let content_height = list.bounds().size.height + list.max_offset().height;
            let anchor = (!reset
                && offset.y < px(0.)
                && !self.visible_ids.is_empty()
                && content_height > px(0.))
            .then(|| {
                let height = content_height / self.visible_ids.len() as f32;
                let index = (-offset.y / height).floor() as usize;
                Some((self.visible_ids.get(index)?.clone(), index, height))
            })
            .flatten();
            self.dirty = false;
            self.can_clear = records.iter().any(|r| r.source != HistorySource::QuickNote);
            self.visible = records
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    (!notes || r.source == HistorySource::QuickNote)
                        && (query.is_empty()
                            || r.raw_transcript.to_lowercase().contains(&query)
                            || r.asr_transcript
                                .as_deref()
                                .is_some_and(|s| s.to_lowercase().contains(&query))
                            || r.final_text.to_lowercase().contains(&query)
                            || r.references
                                .iter()
                                .flat_map(|reference| {
                                    [&reference.text, &reference.url, &reference.name]
                                })
                                .flatten()
                                .any(|s| s.to_lowercase().contains(&query)))
                })
                .map(|(i, _)| i)
                .collect();
            self.visible_ids = self
                .visible
                .iter()
                .map(|&i| records[i].id.clone())
                .collect();
            if reset {
                self.removed = None;
                list.set_offset(Point::default());
                self.list.0.borrow_mut().deferred_scroll_to_item = None;
            } else if let Some((id, old, height)) = anchor
                && let Some(new) = self.visible_ids.iter().position(|key| *key == id)
                && old != new
            {
                let y = offset.y + height * (old as f32 - new as f32);
                list.set_offset(point(offset.x, y.min(px(0.))));
            }
            self.query = query;
            self.notes = notes;
            if let Some(selected) = self.originals.as_mut().filter(|s| !s.is_empty()) {
                let visible = self
                    .visible
                    .iter()
                    .map(|&i| records[i].id.as_str())
                    .collect::<HashSet<_>>();
                selected.retain(|id| visible.contains(id.as_str()));
            }
        }
    }
}
pub(super) fn original_transcript(record: &DictationSession) -> &str {
    if !record.raw_transcript.trim().is_empty() {
        record.raw_transcript.as_str()
    } else if let Some(asr) = record.asr_transcript.as_deref()
        && !asr.trim().is_empty()
    {
        asr
    } else {
        ""
    }
}

fn source_available(record: &DictationSession) -> bool {
    matches!(
        record.source,
        HistorySource::Voice
            | HistorySource::VoiceEdit
            | HistorySource::SelectionPolish
            | HistorySource::SelectionVoiceEdit
    ) && !original_transcript(record).is_empty()
}

pub(super) type StatusBadge = (SharedString, Hsla, Hsla, Option<SharedString>);

pub(super) fn history_status_badges(
    r: &DictationSession,
    lang: Language,
    p: Palette,
) -> Vec<StatusBadge> {
    let amber = p.amber_fg();
    let bg_alpha = if p.dark { 0.18 } else { 0.12 };
    let paste_sent_badge = || {
        (
            lang.t("history.pasteSent"),
            p.amber_bg(),
            amber,
            Some(lang.t("history.failedHint.insertOutcomeUnknown")),
        )
    };
    // Old versions stored an uncertain native write as Failed plus a reason.
    // Never reinterpret a shortcut or a stale history entry as a confirmed edit.
    let code = match r.error_code.as_deref() {
        Some("insertOutcomeUnknown" | "selectionPolishWriteUnconfirmed") => "insertOutcomeUnknown",
        Some(code) => code,
        None if r.insert_status == openless_core::HistoryInsertStatus::PasteSent => {
            return vec![paste_sent_badge()];
        }
        None => return Vec::new(),
    };
    let primary = match code {
        "llmNotConfigured" => (
            lang.t("history.failedBadge.llmNotConfigured"),
            p.amber_bg(),
            amber,
            Some(lang.t("history.failedHint.llmNotConfigured")),
        ),
        "polishFailed" => {
            if r.final_text.trim().is_empty() {
                (
                    lang.t("history.failedStatus.polishFailed"),
                    p.red.opacity(bg_alpha),
                    p.red,
                    Some(polish_failure_hint(r, lang)),
                )
            } else {
                (
                    lang.t("history.failedBadge.polishFailed"),
                    p.amber_bg(),
                    amber,
                    Some(polish_failure_hint(r, lang)),
                )
            }
        }
        "transcribeFailed" => (
            lang.t("history.failedStatus.transcribeFailed"),
            p.red.opacity(bg_alpha),
            p.red,
            provider_failure_hint(r, lang),
        ),
        "recordingFailed" => (
            lang.t("history.failedStatus.recordingFailed"),
            p.red.opacity(bg_alpha),
            p.red,
            None,
        ),
        "emptyTranscript" => (
            lang.t("history.failedStatus.emptyTranscript"),
            p.surface,
            p.muted,
            None,
        ),
        "insertOutcomeUnknown" => paste_sent_badge(),
        "insertTargetChanged" => (
            lang.t("history.failedStatus.insertFailed"),
            p.amber_bg(),
            amber,
            Some(lang.t("history.failedHint.insertTargetChanged")),
        ),
        "insertAccessRequired" | "insertClipboardProtected" => (
            lang.t("history.failedStatus.insertFailed"),
            p.amber_bg(),
            amber,
            Some(
                lang.t(if r.error_code.as_deref() == Some("insertAccessRequired") {
                    "desktop.insertBlocked"
                } else {
                    "desktop.clipboardProtected"
                }),
            ),
        ),
        "insertFailed" => (
            lang.t("history.failedStatus.insertFailed"),
            p.red.opacity(bg_alpha),
            p.red,
            Some(lang.t("desktop.insertRecovery")),
        ),
        "cancelled" => (lang.t("quickNote.cancelledTitle"), p.surface, p.muted, None),
        _ => {
            return if r.insert_status == openless_core::HistoryInsertStatus::PasteSent {
                vec![paste_sent_badge()]
            } else {
                Vec::new()
            };
        }
    };
    let mut badges = Vec::with_capacity(2);
    // Keep unconfirmed delivery visible alongside polish fallback errors.
    if r.insert_status == openless_core::HistoryInsertStatus::PasteSent
        && matches!(code, "polishFailed" | "llmNotConfigured")
    {
        badges.push(paste_sent_badge());
    }
    badges.push(primary);
    badges
}

fn provider_failure_hint(r: &DictationSession, lang: Language) -> Option<SharedString> {
    r.provider_failure
        .map(|failure| crate::error_map::format_channel_test_hint(&lang, failure.as_str()))
}

fn polish_failure_hint(r: &DictationSession, lang: Language) -> SharedString {
    provider_failure_hint(r, lang).unwrap_or_else(|| lang.t("history.failedHint.polishFailed"))
}

fn image_label(l: Language, n: u32) -> SharedString {
    let digit = |i: u32| {
        "零一二三四五六七八九"
            .chars()
            .nth(i as usize)
            .unwrap_or_default()
    };
    let index = if l.code.starts_with("zh") && (1..100).contains(&n) {
        if n < 10 {
            digit(n).to_string()
        } else {
            format!(
                "{}十{}",
                if n / 10 == 1 {
                    String::new()
                } else {
                    digit(n / 10).to_string()
                },
                if n.is_multiple_of(10) {
                    String::new()
                } else {
                    digit(n % 10).to_string()
                }
            )
        }
    } else {
        n.to_string()
    };
    l.fmt("history.copiedImageLabel", &[("index", index)])
}

pub fn display_text(r: &DictationSession, l: Language) -> String {
    let mut text = r.final_text.clone();
    let mut image = 0;
    for reference in &r.references {
        if reference.kind != openless_core::types::HistoryReferenceKind::Image {
            continue;
        }
        image += 1;
        if let Some(token) = reference
            .rendered_token
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            text = text.replace(
                token,
                &format!(
                    "[{}]",
                    image_label(l, reference.image_index.filter(|n| *n > 0).unwrap_or(image))
                ),
            );
        }
    }
    text
}

impl Workspace {
    fn history_list_cache_key(&self, narrow: bool, notes: bool) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        narrow.hash(&mut h);
        notes.hash(&mut h);
        self.history.visible.len().hash(&mut h);
        self.history.query.hash(&mut h);
        self.selected.hash(&mut h);
        self.copied.hash(&mut h);
        self.copy_feedback_fingerprint().hash(&mut h);
        self.history
            .pending_open
            .as_ref()
            .map(|p| (p.id.as_str(), p.seq, p.already_visible))
            .hash(&mut h);
        self.history.missing_open.hash(&mut h);
        self.history.snapshot_generation.hash(&mut h);
        self.history
            .removed
            .as_ref()
            .map(|r| &r.record.id)
            .hash(&mut h);
        if let Some(orig) = &self.history.originals {
            true.hash(&mut h);
            for id in self
                .history
                .visible_ids
                .iter()
                .filter(|id| orig.contains(*id))
            {
                id.hash(&mut h);
            }
        } else {
            false.hash(&mut h);
        }
        self.loading.hash(&mut h);
        self.ready.hash(&mut h);
        self.history_unavailable.hash(&mut h);
        self.lang.code.hash(&mut h);
        self.p.dark.hash(&mut h);
        self.p.scrollbar_visibility.hash(&mut h);
        self.p.fonts.ui.hash(&mut h);
        self.size.width.to_bits().hash(&mut h);
        self.size.height.to_bits().hash(&mut h);
        h.finish()
    }

    pub fn history_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let notes = self.page == Page::QuickNote;
        let search_key = crate::actions::search_key_for_page(self.page);
        let search_hint = self.lang.fmt(
            if notes {
                "quickNote.searchPlaceholder"
            } else {
                "history.searchPlaceholder"
            },
            &[(
                "shortcut",
                if cfg!(target_os = "macos") {
                    "⌘K"
                } else {
                    "Ctrl+K"
                }
                .into(),
            )],
        );
        let search_state = self.watch_input(search_key, search_hint.clone(), window, cx);
        let query = self.input_value(search_key, cx).trim().to_lowercase();
        if query != self.history.query {
            self.history.missing_open = None;
        }
        self.history.filter(&self.records, query, notes);
        if let Some(removed) = &self.history.removed
            && self.selected.as_ref() == Some(&removed.record.id)
            && !self.history.visible_ids.contains(&removed.record.id)
        {
            self.history.detail = false;
            self.history.reveal = false;
            self.selected = self
                .history
                .visible_ids
                .get(removed.slot)
                .or_else(|| self.history.visible_ids.last())
                .cloned();
            self.history.reset_record(&self.desktop.core);
            if let Some(id) = self.selected.as_deref() {
                self.history.restore_record_caches(id);
            }
        }
        let selected = if let Some(pending) = &self.history.pending_open {
            pending
                .already_visible
                .then(|| {
                    self.history
                        .visible
                        .iter()
                        .copied()
                        .find(|&i| self.records[i].id == pending.id)
                })
                .flatten()
        } else if self.history.missing_open.is_some() {
            None
        } else {
            self.selected
                .as_ref()
                .and_then(|id| {
                    self.history
                        .visible
                        .iter()
                        .copied()
                        .find(|&i| self.records[i].id == *id)
                })
                .or_else(|| self.history.visible.first().copied())
        };
        let visible = selected.map(|i| self.records[i].id.clone());
        let layout = self.history.layout(self.size.width, selected.is_some());
        if let Some(removed) = &self.history.removed
            && !self.history.visible_ids.contains(&removed.record.id)
        {
            let scroll = self.history.list.0.borrow().base_handle.clone();
            let stride = dp(HISTORY_ROW_DP).to_pixels(window.rem_size());
            let top = stride * removed.slot + scroll.offset().y;
            if layout == HistoryLayout::Detail
                || top + stride <= px(0.)
                || top >= scroll.bounds().size.height
            {
                self.history.removed = None;
            }
        }
        let narrow = layout != HistoryLayout::Split;
        let detail = layout == HistoryLayout::Detail;
        if visible != self.selected {
            self.history.reset_record(&self.desktop.core);
            self.selected = visible.clone();
            if let Some(id) = visible.as_deref() {
                self.history.restore_record_caches(id);
            }
            if selected.is_some_and(|i| {
                source_available(&self.records[i]) && self.records[i].final_text.trim().is_empty()
            }) {
                self.history.tab = Tab::Original;
            }
        }
        if let Some(i) = selected
            && layout != HistoryLayout::List
        {
            if !self.history.inspected && self.records[i].has_audio_recording == Some(true) {
                self.inspect_audio(self.records[i].id.clone(), cx);
            }
            if !self.history.materials_inspected {
                if self.records[i]
                    .references
                    .iter()
                    .any(|reference| reference.stored_file.is_some())
                {
                    self.inspect_materials(
                        self.records[i].id.clone(),
                        self.records[i].references.clone(),
                        cx,
                    );
                } else {
                    self.history.materials_inspected = true;
                }
            }
        }
        if !detail
            && std::mem::take(&mut self.history.reveal)
            && let Some(selected) = selected
            && let Some(index) = self.history.visible.iter().position(|i| *i == selected)
        {
            self.history
                .list
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        let (title_key, desc_key) = if notes {
            ("quickNote.title", "quickNote.desc")
        } else {
            ("history.title", "history.desc")
        };
        let title = self.t(title_key);
        let can_clear = self.history.can_clear;
        let action = p
            .control("clear-history")
            .px(dp(10.))
            .h(dp(32.))
            .child(icon("trash", 14., p.secondary))
            .child(self.t("common.clear"))
            .when(!can_clear, |d| d.opacity(0.42).cursor_default())
            .when(can_clear, |d| {
                d.on_press(self.click(cx, |s, w, cx| s.clear_history(w, cx)))
            });
        let heading = row()
            .items_start()
            .flex_shrink_0()
            .gap(dp(12.))
            .mb(dp(24.))
            .child(p.heading("", title, self.t(desc_key)))
            .when(!notes, |d| d.child(action));
        let mut panels = div().flex().gap(dp(16.)).flex_1().min_h_0();
        if !detail {
            let weak = cx.weak_entity();
            let list_view = self
                .history
                .list_view
                .get_or_insert_with(|| {
                    cx.new(|_| HistoryListView {
                        workspace: weak,
                        search: None,
                        search_hint: SharedString::default(),
                        narrow,
                        notes,
                    })
                })
                .clone();
            let mut updated_props = false;
            list_view.update(cx, |v, _| {
                let same_search = v
                    .search
                    .as_ref()
                    .is_some_and(|s| s.entity_id() == search_state.entity_id());
                if !same_search
                    || v.search_hint != search_hint
                    || v.narrow != narrow
                    || v.notes != notes
                {
                    v.search = Some(search_state.clone());
                    v.search_hint = search_hint.clone();
                    v.narrow = narrow;
                    v.notes = notes;
                    updated_props = true;
                }
            });
            let key = self.history_list_cache_key(narrow, notes);
            if updated_props
                || key != self.history.list_key
                || self.history.removed.is_some()
                || crate::access::is_active()
            {
                self.history.list_key = key;
                window.mark_view_dirty_now(list_view.entity_id());
            }
            let mut list_style = StyleRefinement::default();
            if narrow {
                list_style.flex_grow = Some(1.);
                list_style.flex_shrink = Some(1.);
            } else {
                list_style.size.width = Some(relative(0.323).into());
            }
            list_style.size.height = Some(relative(1.).into());
            list_style.min_size.height = Some(px(0.).into());
            panels = panels.child(AnyView::from(list_view).cached(list_style));
        }
        if layout != HistoryLayout::List {
            panels = if let Some(i) = selected {
                panels.child(self.history_detail(i, narrow, window, cx))
            } else if self.history.missing_open.is_some() {
                panels.child(
                    p.card().flex_1().child(
                        self.empty_state(
                            "history-entry-unavailable",
                            EmptySize::Page,
                            EmptyKind::FirstUse,
                            self.t("desktop.entryUnavailable"),
                        )
                        .wireframe(Wireframe::HistoryDetail),
                    ),
                )
            } else if (!self.ready || self.history.pending_open.is_some())
                && !self.history_unavailable
            {
                panels.child(
                    p.card()
                        .rounded(radius::card())
                        .flex_1()
                        .gap(dp(12.))
                        .child(
                            row()
                                .h(dp(30.))
                                .justify_between()
                                .child(
                                    div()
                                        .w(dp(180.))
                                        .h(dp(14.))
                                        .rounded(dp(7.))
                                        .bg(p.line.opacity(0.75)),
                                )
                                .child(
                                    div()
                                        .size(dp(28.))
                                        .rounded(radius::md())
                                        .bg(p.line.opacity(0.6)),
                                ),
                        )
                        .child(
                            col()
                                .flex_1()
                                .rounded(radius::inner(radius::CARD, 16.))
                                .bg(p.bg)
                                .p(dp(16.))
                                .child(crate::skeleton::document_lines(
                                    "history-detail-skel",
                                    p,
                                    8,
                                )),
                        ),
                )
            } else {
                panels.child(
                    p.card().flex_1().child(
                        self.empty_state(
                            "history-detail-empty",
                            EmptySize::Page,
                            EmptyKind::FirstUse,
                            self.t("emptyStates.firstUse.historyDetailTitle"),
                        )
                        .description(self.t("emptyStates.firstUse.historyDetailDesc"))
                        .wireframe(Wireframe::HistoryDetail),
                    ),
                )
            };
        }
        let panels = self.history.panels.show(
            (self.page, narrow, detail),
            if narrow {
                crate::motion::Effect::Section(if detail { 1 } else { -1 })
            } else {
                crate::motion::Effect::Direct
            },
            panels,
            window,
        );
        let copy_live = match &self.copy_feedback {
            Some((key, CopyStatus::Copied, _)) if key.starts_with("history-") => {
                (self.t("common.copied"), false)
            }
            Some((key, CopyStatus::Failed, _)) if key.starts_with("history-") => {
                (self.t("insertFallbackCard.copyFailed"), true)
            }
            _ => (SharedString::default(), false),
        };
        col()
            .size_full()
            .child(crate::access::live_region(
                "history-copy-live-region",
                copy_live.0,
                copy_live.1,
            ))
            .when(!detail, |d| d.child(heading))
            .child(panels)
    }

    fn render_history_list(
        &self,
        ws: &Entity<Workspace>,
        search_state: Entity<gpui_component::input::InputState>,
        search_hint: SharedString,
        notes: bool,
        window: &mut Window,
    ) -> Div {
        let p = self.p;
        let search = crate::access::input(
            div().w_full().min_w_0().child(
                gpui_component::input::Input::new(&search_state)
                    .prefix(icon("search", 14., p.muted))
                    .cleanable(true)
                    .rounded(radius::inner(radius::CARD, 12.))
                    .text_size(dp(13.))
                    .h(dp(36.)),
            ),
            &search_state,
            search_hint,
            false,
            false,
        );
        let rows = self.history.visible.len();
        let show_originals = !notes
            && (self.history.originals.is_some()
                || self
                    .history
                    .visible
                    .iter()
                    .any(|&i| source_available(&self.records[i])));
        let mut list = p
            .card()
            .p(dp(12.))
            .rounded(radius::card())
            .overflow_hidden()
            .size_full()
            .child(search)
            .when(show_originals, |d| {
                d.child(div().pt(dp(12.)).child(self.original_buttons_for(ws)))
            });
        let stride = dp(HISTORY_ROW_DP).to_pixels(window.rem_size());
        if let Some(removed) = self
            .history
            .removed
            .as_ref()
            .filter(|removed| !self.history.visible_ids.contains(&removed.record.id))
        {
            // A uniform list cannot reflow shorter rows. Use the same viewport
            // and visible slice for the brief interval while one row shrinks.
            let scroll = self.history.list.0.borrow().base_handle.clone();
            let slot = removed.slot.min(rows);
            let start = ((-scroll.offset().y / stride).floor() as usize).min(rows);
            let count = (scroll.bounds().size.height / stride).ceil() as usize + 2;
            let end = (start + count).min(rows);
            let weak = ws.downgrade();
            let id = removed.record.id.clone();
            let deleting = ListDeleteCollapse::new(
                SharedString::from(format!("history-remove-{id}")),
                true,
                self.history_row_for(ws, &removed.record),
                move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if s.history
                            .removed
                            .as_ref()
                            .is_some_and(|r| r.record.id == id)
                        {
                            s.history.removed = None;
                            cx.notify();
                        }
                    });
                },
            );
            let row_at = |i: &usize| self.history_row_for(ws, &self.records[*i]);
            let split = slot.clamp(start, end);
            let body = col()
                .child(div().h(stride * start).flex_shrink_0())
                .children(self.history.visible[start..split].iter().map(row_at))
                .child(deleting)
                .children(self.history.visible[split..end].iter().map(row_at))
                .child(div().h(stride * (rows - end)).flex_shrink_0());
            list = list.child(
                OverlayScroll::new("history-collapse", p, body)
                    .track_scroll(&scroll)
                    .surface(p.card)
                    .mt(dp(12.))
                    .flex_1(),
            );
        } else if rows > 0 {
            let ws_rows = ws.clone();
            let records = uniform_list("history-records", rows, move |range, _, cx| {
                let s = ws_rows.read(cx);
                range
                    .filter_map(|position| {
                        let &i = s.history.visible.get(position)?;
                        Some(s.history_row_for(&ws_rows, s.records.get(i)?))
                    })
                    .collect()
            })
            .with_item_height(stride);
            list = list.child(
                OverlayScroll::uniform("history-scroll", p, records, self.history.list.clone())
                    .surface(p.card)
                    .mt(dp(12.))
                    .flex_1(),
            );
        } else if self.history_unavailable {
            list = list.child(self.empty_failed(
                "history-list",
                EmptySize::Page,
                ErrorScope::History,
                "",
                self.loading,
                Self::ws_click(ws, |s, _, cx| s.refresh(crate::shell::Refresh::History, cx)),
            ));
        } else if !self.ready {
            let skel_rows =
                crate::skeleton::fill_rows((self.size.height - 180.).max(310.), 99., 4, 14);
            list = list.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .mt(dp(12.))
                    .child(crate::skeleton::list_rows_sized(
                        "history-list-skel",
                        p,
                        skel_rows,
                        95.,
                        4.,
                        true,
                    )),
            );
        } else if !self.history.query.is_empty() {
            list = list.child(
                self.empty_state(
                    "history-no-results",
                    EmptySize::Page,
                    EmptyKind::NoResults,
                    self.lang.fmt(
                        "emptyStates.noResults.historyTitle",
                        &[("query", self.history.query.clone())],
                    ),
                )
                .description(self.t("emptyStates.noResults.historyDesc"))
                .wireframe(Wireframe::NoResults)
                .primary(EmptyAction::new(
                    "clear-history-search",
                    self.t("emptyStates.clearSearch"),
                    Self::ws_click(ws, |s, w, cx| {
                        let search_key = crate::actions::search_key_for_page(s.page);
                        s.history.missing_open = None;
                        s.history.clear_query();
                        s.clear_and_focus_input(search_key, w, cx);
                        cx.notify();
                    }),
                )),
            );
        } else {
            let (title, desc) = if notes {
                (
                    self.t("emptyStates.firstUse.quickNotesTitle"),
                    self.t("emptyStates.firstUse.quickNotesDesc"),
                )
            } else {
                let binding = &self.prefs.dictation_hotkey;
                let hotkey = self.lang.shortcut(binding);
                (
                    self.t("emptyStates.firstUse.historyTitle"),
                    self.lang
                        .fmt("emptyStates.firstUse.historyDesc", &[("trigger", hotkey)]),
                )
            };
            list = list.child(
                self.empty_state(
                    if notes {
                        "quick-notes-first-use"
                    } else {
                        "history-first-use"
                    },
                    EmptySize::Page,
                    EmptyKind::FirstUse,
                    title,
                )
                .description(desc)
                .wireframe(Wireframe::HistoryList)
                .primary(EmptyAction::new(
                    "history-shortcuts",
                    self.t("emptyStates.firstUse.viewShortcuts"),
                    Self::ws_click(ws, |s, _, cx| s.open_settings("shortcuts", "", cx)),
                )),
            );
        }
        list
    }

    fn original_buttons_for(&self, ws: &Entity<Workspace>) -> Div {
        let p = self.p;
        let selecting = self.history.originals.is_some();
        let copy_status = self.copy_status("history-originals");
        let selected_count = self.history.originals.as_ref().map_or(0, |ids| {
            self.history
                .visible
                .iter()
                .map(|&i| &self.records[i])
                .filter(|r| ids.contains(&r.id) && !original_transcript(r).is_empty())
                .count()
        });
        let status_dot = {
            let (glyph, color, alpha, hint) = match copy_status {
                CopyStatus::Idle => ("check", p.green, 0., SharedString::default()),
                CopyStatus::Copied => ("check", p.green, 1., self.t("common.copied")),
                CopyStatus::Failed => ("x", p.red, 1., self.t("insertFallbackCard.copyFailed")),
            };
            row()
                .id("originals-copy-status")
                .size(dp(20.))
                .flex_shrink_0()
                .justify_center()
                .opacity(alpha)
                .when(!hint.is_empty(), |d| {
                    d.named(hint.clone()).hover_label(hint)
                })
                .child(icon(glyph, 14., color))
        };
        let ok_on_ink = Hsla::from(rgb(if p.dark { 0x15803d } else { 0x4ade80 }));
        let err_on_ink = Hsla::from(rgb(if p.dark { 0xb91c1c } else { 0xf87171 }));
        let copy_originals_icon = match copy_status {
            CopyStatus::Idle => ("copy", p.bg, SharedString::default()),
            CopyStatus::Copied => ("check", ok_on_ink, self.t("common.copied")),
            CopyStatus::Failed => ("x", err_on_ink, self.t("insertFallbackCard.copyFailed")),
        };
        let toggle_label = self.t(if selecting {
            "common.cancel"
        } else {
            "history.selectOriginals"
        });
        col()
            .w_full()
            .child(
                row()
                    .gap(dp(6.))
                    .child(
                        p.morph(
                            "toggle-originals-morph",
                            p.control("toggle-originals")
                                .bg(p.surface)
                                .named(toggle_label.clone())
                                .on_press(Self::ws_click(ws, move |s, _, cx| {
                                    s.history.originals = (!selecting).then(HashSet::new);
                                    cx.notify();
                                })),
                            toggle_label,
                            p.text,
                        )
                        .leading(
                            if selecting { "x" } else { "textSelect" },
                            13.,
                            p.secondary,
                        ),
                    )
                    .child(status_dot),
            )
            .child(crate::motion::Disclosure {
                id: "history-originals-actions".into(),
                body: selecting.then(|| {
                    row()
                        .pt(dp(6.))
                        .gap(dp(6.))
                        .flex_wrap()
                        .child(
                            p.button("select-originals", self.t("history.selectAllOriginals"))
                                .on_press(Self::ws_click(ws, |s, _, cx| {
                                    s.history.originals = Some(
                                        s.history
                                            .visible
                                            .iter()
                                            .map(|&i| &s.records[i])
                                            .filter(|r| source_available(r))
                                            .map(|r| r.id.clone())
                                            .collect(),
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            p.primary("copy-originals", self.t("history.copyOriginals"))
                                .when(!copy_originals_icon.2.is_empty(), |d| {
                                    d.named(format!(
                                        "{} · {}",
                                        self.t("history.copyOriginals"),
                                        copy_originals_icon.2
                                    ))
                                })
                                .child(
                                    row().size(dp(14.)).flex_shrink_0().justify_center().child(
                                        icon(copy_originals_icon.0, 13., copy_originals_icon.1),
                                    ),
                                )
                                .when(!copy_originals_icon.2.is_empty(), |d| {
                                    d.hover_label(copy_originals_icon.2)
                                })
                                .when_else(
                                    selected_count == 0,
                                    |d| d.opacity(0.42).cursor_default(),
                                    |d| {
                                        d.on_press(Self::ws_click(ws, |s, _, cx| {
                                            let text = s
                                                .history
                                                .visible
                                                .iter()
                                                .map(|&i| &s.records[i])
                                                .filter(|r| {
                                                    s.history
                                                        .originals
                                                        .as_ref()
                                                        .is_some_and(|ids| ids.contains(&r.id))
                                                })
                                                .map(original_transcript)
                                                .filter(|t| !t.is_empty())
                                                .collect::<Vec<_>>()
                                                .join("\n\n");
                                            if !text.is_empty() {
                                                let selected = s.history.originals.clone();
                                                s.copy_for_key_quiet_then(
                                                    "history-originals",
                                                    text,
                                                    cx,
                                                    move |s, _, _| {
                                                        if s.history.originals == selected {
                                                            s.history.originals = None;
                                                        }
                                                    },
                                                );
                                            }
                                        }))
                                    },
                                ),
                        )
                }),
            })
    }

    fn history_row_for(&self, ws: &Entity<Workspace>, r: &DictationSession) -> Div {
        let p = self.p;
        let id = r.id.clone();
        let selected = self.selected.as_ref() == Some(&id)
            || self
                .history
                .removed
                .as_ref()
                .is_some_and(|removed| removed.record.id == id);
        let stamp = self.history_stamp(r);
        let raw = if r.references.is_empty() {
            std::borrow::Cow::Borrowed(r.final_text.as_str())
        } else {
            std::borrow::Cow::Owned(display_text(r, self.lang))
        };
        let summary = if raw.trim().is_empty() {
            original_transcript(r)
        } else {
            &raw
        };
        let summary: SharedString = if let Some(line) = summary.trim().lines().next() {
            line.chars().take(240).collect::<String>().into()
        } else {
            self.t(match r.error_code.as_deref() {
                Some("recording") => "quickNote.recording",
                Some("cancelled") => "quickNote.cancelledTitle",
                Some(_) => "quickNote.failedTitle",
                None => "quickNote.emptyTitle",
            })
        };
        let show_check = self.history.originals.is_some() && source_available(r);
        let check = self
            .history
            .originals
            .as_ref()
            .filter(|_| source_available(r))
            .map(|ids| {
                let checked = ids.contains(&id);
                let key = id.clone();
                p.control("original")
                    .checkbox(summary.clone(), checked)
                    .rounded(radius::micro())
                    .size(dp(18.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.bg)
                    .when(checked, |d| d.bg(p.blue).child(icon("check", 13., p.bg)))
                    .on_press(Self::ws_click(ws, move |s, _, cx| {
                        if let Some(ids) = s.history.originals.as_mut() {
                            if !ids.remove(&key) {
                                ids.insert(key.clone());
                            }
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            });
        let record = row()
            .id(SharedString::from(format!("history-{id}")))
            .w_full()
            .h_full()
            .rounded(radius::inner(radius::CARD, 12.))
            .overflow_hidden()
            .px(dp(10.))
            .py(dp(8.))
            .when_else(
                selected,
                |d| d.bg(p.subtle),
                |d| d.hover(move |s| s.bg(p.hover.opacity(0.7))),
            )
            .active(move |s| s.bg(p.pressed_bg()))
            .child(crate::motion::RevealX {
                id: "original-slot".into(),
                open: show_check,
                width_dp: 26.,
                body: check,
            })
            .child(
                col()
                    .flex_1()
                    .gap(dp(4.))
                    .child(
                        row()
                            .gap(dp(4.))
                            .justify_between()
                            .child(
                                p.tabular(p.truncated(stamp, 11., FontWeight::NORMAL, p.secondary))
                                    .flex_1(),
                            )
                            .child(
                                p.numeric(
                                    self.lang.elapsed_time(r.duration_ms.unwrap_or_default()),
                                    10.,
                                    p.muted,
                                )
                                .min_w(dp(44.))
                                .justify_end()
                                .flex_shrink_0(),
                            ),
                    )
                    .child(
                        p.body(summary, 12., p.text)
                            .line_height(dp(17.4))
                            .line_clamp(2)
                            .text_ellipsis()
                            .h(dp(35.))
                            .overflow_hidden(),
                    )
                    .child({
                        let badges = history_status_badges(r, self.lang, p);
                        let (label, bg, fg) = if let Some((_, bg, fg, _)) = badges.first() {
                            let text = badges
                                .iter()
                                .map(|(title, ..)| title.as_ref())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            (SharedString::from(text), *bg, *fg)
                        } else {
                            (self.history_style(r), p.bg, p.secondary)
                        };
                        row()
                            .gap(dp(4.))
                            .child(
                                row()
                                    .flex_none()
                                    .max_w_full()
                                    .rounded(radius::sm())
                                    .bg(bg)
                                    .px(dp(8.))
                                    .py(dp(3.))
                                    .child(p.truncated(label, 11., FontWeight::NORMAL, fg)),
                            )
                            .when(badges.len() == 1, |d| {
                                d.child(
                                    p.truncated(
                                        self.history_style(r),
                                        11.,
                                        FontWeight::NORMAL,
                                        p.muted,
                                    )
                                    .min_w_0()
                                    .flex_shrink(),
                                )
                            })
                    }),
            )
            .on_press(Self::ws_click(ws, move |s, w, cx| {
                if let Some(index) = s.records.iter().position(|r| r.id == id) {
                    w.focus(&s.focus);
                    s.select_record(index, false, cx)
                }
            }));
        div()
            .w_full()
            .h(dp(HISTORY_ROW_DP))
            .pr(px(16.))
            .pb(dp(4.))
            .flex_shrink_0()
            .child(record)
    }

    pub(crate) fn open_recent(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open_record_by_id(id, cx);
    }

    pub(crate) fn show_history_list(&mut self) {
        self.history.detail = false;
        self.history.reveal = true;
    }

    pub(crate) fn select_record(&mut self, index: usize, reveal: bool, cx: &mut Context<Self>) {
        let Some(r) = self.records.get(index) else {
            return;
        };
        self.history.clear_pending_open();
        self.history.missing_open = None;
        if self.selected.as_ref() != Some(&r.id) {
            self.history.reset_record(&self.desktop.core);
            let id = r.id.clone();
            let raw_only_empty_final = source_available(r) && r.final_text.trim().is_empty();
            self.selected = Some(id.clone());
            self.history.restore_record_caches(&id);
            if raw_only_empty_final {
                self.history.tab = Tab::Original
            }
        }
        self.history.reveal = reveal;
        self.history.detail = true;
        cx.notify()
    }
    pub(super) fn open_record_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let current_rev = self.desktop.core.history_revision();
        let found = self
            .records
            .iter()
            .enumerate()
            .find(|(_, r)| r.id == id)
            .map(|(i, r)| (i, r.source));
        if let Some((idx, source)) = found {
            let target = if source == HistorySource::QuickNote {
                Page::QuickNote
            } else {
                Page::History
            };
            if !self.switch_history_page_for_open(target, cx) {
                return;
            }
            self.select_record(idx, true, cx);
            if self.loading
                || self.history_unavailable
                || self.history.loaded_revision != Some(current_rev)
            {
                self.history.begin_open(id, current_rev, true);
                self.refresh(crate::shell::Refresh::History, cx);
            }
            cx.notify();
            return;
        }
        let target = if self.page == Page::QuickNote {
            Page::QuickNote
        } else {
            Page::History
        };
        if !self.switch_history_page_for_open(target, cx) {
            return;
        }
        self.selected = None;
        self.history.detail = false;
        self.history.begin_open(id, current_rev, false);
        self.refresh(crate::shell::Refresh::History, cx);
        cx.notify();
    }
    pub(crate) fn history_key(
        &mut self,
        key: &str,
        held: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.page, Page::History | Page::QuickNote) {
            return false;
        }
        let search_key = crate::actions::search_key_for_page(self.page);
        let searching = self.input_focused(search_key, w, cx);
        if searching {
            if key == "escape" {
                self.reset_input(search_key);
                w.focus(&self.focus);
                cx.notify();
                return true;
            }
            if key == "enter" {
                w.focus(&self.focus)
            } else if !matches!(key, "up" | "down") {
                return false;
            }
        } else if !self.focus.is_focused(w) {
            return false;
        }
        let Some(slot) = self.history.visible.iter().position(|&index| {
            self.records
                .get(index)
                .is_some_and(|r| Some(&r.id) == self.selected.as_ref())
        }) else {
            return false;
        };
        let i = self.history.visible[slot];
        let r = &self.records[i];
        let playable = r.has_audio_recording == Some(true) && !self.history.audio_missing;
        match key {
            "down" | "up" | "enter" => {
                let next = match key {
                    "down" => (slot + 1).min(self.history.visible.len() - 1),
                    "up" => slot.saturating_sub(1),
                    _ => slot,
                };
                self.select_record(self.history.visible[next], true, cx);
                if (searching || self.history.layout == Some(HistoryLayout::List)) && key != "enter"
                {
                    self.show_history_list();
                }
            }
            "space" | " " if playable => {
                if !held {
                    let id = r.id.clone();
                    self.toggle_playback(&id, cx)
                }
            }
            "left" | "right" if playable => {
                let Some(clip) = &self.history.playing else {
                    return false;
                };
                let pos = clip
                    .controls
                    .position
                    .load(std::sync::atomic::Ordering::Acquire);
                let target = if key == "right" {
                    pos.saturating_add(2000)
                } else {
                    pos.saturating_sub(2000)
                };
                clip.controls.seek_ms(target);
                if let Some(player) = &self.history.audio_view {
                    gpui::App::notify(cx, player.entity_id());
                } else {
                    cx.notify();
                }
            }
            "escape" if self.history.originals.is_some() => {
                self.history.originals = None;
                cx.notify()
            }
            "escape" if self.history.playing.is_some() => {
                self.history.playing = None;
                if let Some(player) = &self.history.audio_view {
                    gpui::App::notify(cx, player.entity_id());
                } else {
                    cx.notify();
                }
            }
            "escape" if self.history.layout == Some(HistoryLayout::Detail) => {
                self.show_history_list();
                cx.notify()
            }
            _ => return false,
        }
        true
    }
    pub(crate) fn history_stamp(&self, r: &DictationSession) -> String {
        let Some(time) = local_time(r) else {
            return r.created_at.clone();
        };
        format_history_stamp(&time, jiff::ZonedDateTime::now().date(), self.lang.code)
    }
    pub(crate) fn history_style(&self, r: &DictationSession) -> SharedString {
        let pack = r
            .style_pack_id
            .as_ref()
            .and_then(|id| self.styles.iter().find(|s| s.id == *id));
        let style = pack.map_or_else(|| self.lang.mode(r.mode), |v| self.style_label(v));
        match r.source {
            HistorySource::SelectionPolish if pack.is_none() => self.t("history.selectionPolish"),
            HistorySource::SelectionPolish => self.lang.fmt(
                "history.selectionPolishStyle",
                &[("style", style.to_string())],
            ),
            HistorySource::SelectionVoiceEdit => self.t("history.selectionVoiceEdit"),
            HistorySource::VoiceEdit => self.t("history.voiceEdit"),
            _ => style,
        }
    }
}

fn format_history_stamp(
    time: &jiff::ZonedDateTime,
    today: jiff::civil::Date,
    lang: &str,
) -> String {
    let clock = time
        .strftime(if lang == "en" { "%I:%M %p" } else { "%H:%M" })
        .to_string();
    if time.date() == today {
        return clock;
    }
    let different_year = time.year() != today.year();
    let pattern = match (lang, different_year) {
        ("en", true) => "%-m/%-d/%Y,",
        ("en", false) => "%-m/%-d,",
        ("de", true) => "%-d.%-m.%Y,",
        ("de", false) => "%-d.%-m.,",
        ("fr" | "es", true) => "%d/%m/%Y",
        ("fr" | "es", false) => "%d/%m",
        ("ko", true) => "%Y. %-m. %-d.",
        ("ko", false) => "%-m. %-d.",
        (_, true) => "%Y/%-m/%-d",
        (_, false) => "%-m/%-d",
    };
    format!("{} {clock}", time.strftime(pattern))
}

#[cfg(test)]
mod tests {
    use super::{PendingOpenOutcome, format_history_stamp, original_transcript, source_available};
    use jiff::{civil::Date, tz::TimeZone};
    use openless_core::{DictationSession, HistoryInsertStatus, HistorySource, PolishMode};

    #[test]
    fn narrow_history_push_back_and_resize_keep_the_selected_record() {
        use super::{History, HistoryLayout::*};
        for page in [super::Page::History, super::Page::QuickNote] {
            let mut history = History::default();
            history.save_selected_for(page, Some("second".into()));
            assert_eq!(history.layout(953.99, true), List);
            history.set_detail(true);
            assert_eq!(history.layout(800., true), Detail);
            history.set_detail(false);
            assert_eq!(history.layout(800., true), List);
            assert!(history.reveal);
            history.reveal = false;
            history.set_detail(true);
            assert_eq!(history.layout(953., true), Detail);
            assert_eq!(history.layout(954., true), Split);
            assert!(history.reveal);
            assert_eq!(history.layout(1200., true), Split);
            assert_eq!(history.layout(900., true), List);
            assert_eq!(
                history.restored_selected_for(page).as_deref(),
                Some("second")
            );
            history.set_detail(true);
            assert_eq!(history.layout(900., false), List);
        }
    }

    #[test]
    fn uniform_list_scrolling_and_queries_control_follow_latest() {
        let mut history = super::History::default();
        let records = [test_session("A", HistorySource::Voice, "raw", None, "text")];
        history.invalidate();
        history.filter(&records, String::new(), false);
        history
            .list
            .0
            .borrow()
            .base_handle
            .set_offset(gpui::point(gpui::px(0.), gpui::px(-20.)));
        assert!(!history.follows_latest(Some("A"), Some("A")));
        history.filter(&records, "text".into(), false);
        assert_eq!(history.list.0.borrow().base_handle.offset().y, gpui::px(0.));
        assert_eq!(history.visible_ids, ["A"]);
        history.show_latest();
        assert_eq!(
            history
                .list
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            0
        );
    }

    pub(super) fn test_session(
        id: &str,
        source: HistorySource,
        raw: &str,
        asr: Option<&str>,
        final_text: &str,
    ) -> DictationSession {
        DictationSession {
            id: id.to_owned(),
            created_at: "2026-03-01T00:05:00Z".to_owned(),
            source,
            raw_transcript: raw.to_owned(),
            asr_transcript: asr.map(str::to_owned),
            final_text: final_text.to_owned(),
            mode: PolishMode::Light,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            insert_status: HistoryInsertStatus::Inserted,
            error_code: None,
            provider_failure: None,
            duration_ms: Some(1500),
            dictionary_entry_count: None,
            has_audio_recording: Some(true),
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: None,
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        }
    }

    #[test]
    fn paste_delivery_and_unconfirmed_native_writes_never_show_as_failed_or_inserted() {
        let mut record = test_session("sample", HistorySource::Voice, "raw", None, "final");
        for lang in ["en", "zh-CN", "zh-TW", "ja", "ko", "fr", "de", "es"] {
            let lang = super::Language::new(lang);
            let palette = super::Palette::new(false);
            for (status, code) in [
                (HistoryInsertStatus::PasteSent, None),
                (HistoryInsertStatus::Failed, Some("insertOutcomeUnknown")),
                (
                    HistoryInsertStatus::NotRequested,
                    Some("selectionPolishWriteUnconfirmed"),
                ),
            ] {
                record.insert_status = status;
                record.error_code = code.map(str::to_owned);
                let badges = super::history_status_badges(&record, lang, palette);
                assert_eq!(badges.len(), 1);
                let (label, _, _, hint) = &badges[0];
                assert_eq!(*label, lang.t("history.pasteSent"));
                assert_ne!(*label, lang.t("history.failedStatus.insertFailed"));
                assert_ne!(*label, lang.t("history.inserted"));
                assert!(hint.is_some());
            }
            // Mixed state: PasteSent + polishFailed / llmNotConfigured must keep unconfirmed delivery visible.
            for code in ["polishFailed", "llmNotConfigured"] {
                record.insert_status = HistoryInsertStatus::PasteSent;
                record.error_code = Some(code.into());
                let badges = super::history_status_badges(&record, lang, palette);
                assert_eq!(
                    badges.len(),
                    2,
                    "expected both delivery and {code} badges for {}",
                    lang.code
                );
                assert_eq!(badges[0].0, lang.t("history.pasteSent"));
                assert!(badges[0].3.is_some());
                assert_eq!(badges[1].0, lang.t(&format!("history.failedBadge.{code}")));
                assert!(badges[1].3.is_some());
            }
            // Confirmed insert with polishFailed still shows only polishFailed.
            record.insert_status = HistoryInsertStatus::Inserted;
            record.error_code = Some("polishFailed".into());
            let polish_only = super::history_status_badges(&record, lang, palette);
            assert_eq!(polish_only.len(), 1);
            assert_eq!(polish_only[0].0, lang.t("history.failedBadge.polishFailed"));
            record.error_code = Some("insertFailed".into());
            record.insert_status = HistoryInsertStatus::Failed;
            assert_eq!(
                super::history_status_badges(&record, lang, palette)[0].0,
                lang.t("history.failedStatus.insertFailed"),
            );
        }
    }

    #[test]
    fn pending_open_waits_for_committed_snapshot_and_tracks_only_latest_id() {
        let mut history = super::History::default();
        let rec_a = test_session("A", HistorySource::Voice, "raw a", None, "final a");
        let rec_b = test_session("B", HistorySource::QuickNote, "raw b", None, "final b");

        let seq_a = history.begin_open("A", 5, false);
        assert!(seq_a > 0);
        assert!(!history.follows_latest(None, Some("old")));
        // Stale snapshot below min_revision must wait rather than falsely reporting Missing.
        assert_eq!(
            history.resolve_pending_open(&[], 4, 5, false),
            PendingOpenOutcome::Waiting
        );
        // Same revision with a queued follow-up refresh must still wait.
        assert_eq!(
            history.resolve_pending_open(&[], 5, 5, true),
            PendingOpenOutcome::Waiting
        );

        // Consecutive open A -> B keeps only B; a snapshot containing only A must NOT open A.
        let seq_b = history.begin_open("B", 6, false);
        assert_ne!(seq_a, seq_b);
        assert_eq!(
            history.resolve_pending_open(std::slice::from_ref(&rec_a), 6, 6, true),
            PendingOpenOutcome::Waiting
        );
        assert_eq!(
            history.resolve_pending_open(&[rec_a.clone(), rec_b], 6, 6, false),
            PendingOpenOutcome::Found {
                index: 1,
                source: HistorySource::QuickNote,
            }
        );

        // Deleted or nonexistent record resolves to Missing only after a settled snapshot.
        history.begin_open("deleted", 7, false);
        assert_eq!(
            history.resolve_pending_open(std::slice::from_ref(&rec_a), 6, 7, false),
            PendingOpenOutcome::Waiting
        );
        assert_eq!(
            history.resolve_pending_open(&[rec_a], 7, 7, false),
            PendingOpenOutcome::Missing {
                id: "deleted".to_owned(),
            }
        );

        history.missing_open = Some("deleted".to_owned());
        assert!(!history.follows_latest(None, None));
        history.clear_pending_open();
        history.missing_open = None;
        assert!(history.follows_latest(None, None));
    }

    #[test]
    fn ordinary_voice_with_raw_or_asr_transcript_exposes_readable_original() {
        let voice_raw = test_session("v1", HistorySource::Voice, "um hello", None, "Hello.");
        assert_eq!(original_transcript(&voice_raw), "um hello");
        assert!(source_available(&voice_raw));

        let voice_asr = test_session("v2", HistorySource::Voice, "   ", Some("raw asr"), "");
        assert_eq!(original_transcript(&voice_asr), "raw asr");
        assert!(source_available(&voice_asr));

        let voice_empty = test_session("v3", HistorySource::Voice, "", None, "");
        assert_eq!(original_transcript(&voice_empty), "");
        assert!(!source_available(&voice_empty));

        let qa = test_session("q1", HistorySource::Qa, "question", None, "answer");
        assert_eq!(original_transcript(&qa), "question");
        assert!(!source_available(&qa));
    }

    #[test]
    fn history_revisions_cover_in_place_updates_and_follow_only_the_live_head() {
        let mut history = super::History::default();
        let initial = history.snapshot_generation;
        history.invalidate();
        let draft = history.snapshot_generation;
        history.invalidate();
        assert_ne!(initial, draft);
        assert_ne!(draft, history.snapshot_generation);
        assert!(history.follows_latest(Some("A"), Some("A")));
        assert!(!history.follows_latest(Some("A"), Some("B")));
        history.query = "query".into();
        assert!(!history.follows_latest(Some("A"), Some("A")));
        history.query.clear();
        history.detail = true;
        assert!(!history.follows_latest(Some("A"), Some("A")));
        history.detail = false;
        history.pending = Some(super::Pending::Polish);
        assert!(!history.follows_latest(Some("A"), Some("A")));
    }

    #[test]
    fn history_stamp_preserves_multilingual_same_day_year_and_cross_year_formats() {
        let midnight = Date::new(2026, 3, 1)
            .unwrap()
            .at(0, 5, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let today = Date::new(2026, 3, 1).unwrap();
        assert_eq!(format_history_stamp(&midnight, today, "en"), "12:05 AM");
        assert_eq!(format_history_stamp(&midnight, today, "zh-CN"), "00:05");

        let same_year = Date::new(2026, 1, 5)
            .unwrap()
            .at(14, 9, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        assert_eq!(
            format_history_stamp(&same_year, today, "en"),
            "1/5, 02:09 PM"
        );
        assert_eq!(format_history_stamp(&same_year, today, "de"), "5.1., 14:09");
        assert_eq!(format_history_stamp(&same_year, today, "fr"), "05/01 14:09");
        assert_eq!(format_history_stamp(&same_year, today, "es"), "05/01 14:09");
        assert_eq!(format_history_stamp(&same_year, today, "ko"), "1. 5. 14:09");
        assert_eq!(
            format_history_stamp(&same_year, today, "zh-CN"),
            "1/5 14:09"
        );
        assert_eq!(format_history_stamp(&same_year, today, "ja"), "1/5 14:09");

        let prior_year = Date::new(2025, 12, 31)
            .unwrap()
            .at(23, 59, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let new_year = Date::new(2026, 1, 1).unwrap();
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "en"),
            "12/31/2025, 11:59 PM"
        );
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "de"),
            "31.12.2025, 23:59"
        );
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "fr"),
            "31/12/2025 23:59"
        );
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "es"),
            "31/12/2025 23:59"
        );
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "ko"),
            "2025. 12. 31. 23:59"
        );
        assert_eq!(
            format_history_stamp(&prior_year, new_year, "zh-CN"),
            "2025/12/31 23:59"
        );
    }

    #[test]
    fn restore_record_caches_and_clear_query_work_across_page_switches() {
        let mut history = super::History {
            query: "filtered".into(),
            ..Default::default()
        };
        history.saved_polishes.insert(
            "rec-1".into(),
            vec![super::Polished {
                text: "Polished text".into(),
                pack: "builtin.formal".into(),
                title: "Formal".into(),
            }],
        );
        history
            .saved_recognitions
            .insert("rec-1".into(), "Retranscribed".into());

        history.clear_query();
        assert!(!history.has_query());
        assert!(history.dirty);

        history.restore_record_caches("rec-1");
        let polish = history.polish.as_ref().expect("polish cache restored");
        assert_eq!(polish.pack, "builtin.formal");
        assert_eq!(polish.results.len(), 1);
        assert_eq!(
            history
                .recognition
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(|s| s.as_ref()),
            Some("Retranscribed")
        );
    }
}
