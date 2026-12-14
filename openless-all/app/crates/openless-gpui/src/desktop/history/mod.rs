mod detail;
mod playback;

pub(super) use playback::Playback;

use super::components::{
    ActionMenuItem, ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone,
};
use super::theme::{RADIUS_CONTROL, RADIUS_PANEL};
use super::{Desktop, Dialog, Message, Page};
use anyhow::{Context as _, Result};
use chrono::{DateTime, Local};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use gpui::{
    Context, Corner, Div, FontWeight, ListAlignment, ListState, MouseButton, Pixels, Point, Window,
    anchored, deferred, div, list, prelude::*, px,
};
use openless_core::{
    DictationSession, HistorySource, RepolishRequest,
    history_retranscription::{find_recording_file, retranscribe_recording_with_path},
};
use std::collections::HashSet;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};

enum ContentTab {
    #[default]
    Polished,
    Raw,
    Repolish,
}

pub(super) struct Records {
    list: ListState,
    menu: Option<(String, Point<Pixels>)>,
    tab: ContentTab,
    polish: Option<String>,
    pack: Option<String>,
    selecting: bool,
    originals: HashSet<String>,
    pub learning: Option<Learning>,
}

pub(super) struct Learning {
    pub token: String,
    pub original: String,
    pub vocabulary: bool,
    pub expression: bool,
    pub candidates: Option<Vec<(String, String)>>,
    pub accepted: HashSet<String>,
    pub recorded: bool,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            menu: None,
            tab: ContentTab::Polished,
            polish: None,
            pack: None,
            selecting: false,
            originals: HashSet::new(),
            learning: None,
        }
    }
}

impl Records {
    pub fn show_repolish(&mut self) {
        self.tab = ContentTab::Repolish;
    }

    pub fn reset_search(&mut self) {
        self.menu = None;
        self.list.reset(0);
    }

    pub fn close_layer(&mut self) -> bool {
        if self.menu.take().is_some() || self.polish.take().is_some() {
            return true;
        }
        if self.selecting {
            self.selecting = false;
            self.originals.clear();
            return true;
        }
        false
    }
}

fn has_original(entry: &DictationSession) -> bool {
    matches!(
        entry.source,
        HistorySource::SelectionPolish | HistorySource::SelectionVoiceEdit
    ) && !entry.raw_transcript.is_empty()
}

fn toggle(set: &mut HashSet<String>, id: &str) {
    if !set.remove(id) {
        set.insert(id.to_owned());
    }
}

impl Desktop {
    fn history_style_label(&self, entry: &DictationSession) -> String {
        let style = self
            .data
            .packs
            .iter()
            .find(|p| Some(&p.id) == entry.style_pack_id.as_ref());
        match entry.source {
            HistorySource::SelectionPolish => style.map_or_else(
                || self.t("history.selectionPolish"),
                |p| {
                    self.t("history.selectionPolishStyle")
                        .replace("{{style}}", &p.name)
                },
            ),
            HistorySource::SelectionVoiceEdit => self.t("history.selectionVoiceEdit"),
            HistorySource::VoiceEdit => self.t("history.voiceEdit"),
            HistorySource::QuickNote => self.t("quickNote.title"),
            _ => style.map_or_else(|| self.mode_label(entry.mode), |p| p.name.clone()),
        }
    }

    fn history_display_text(&self, entry: &DictationSession) -> String {
        if !entry.final_text.trim().is_empty() {
            entry.final_text.clone()
        } else if !entry.raw_transcript.trim().is_empty() {
            entry.raw_transcript.clone()
        } else {
            self.t(match entry.error_code.as_deref() {
                Some("recording") => "quickNote.recording",
                Some("cancelled") => "quickNote.cancelledTitle",
                Some(_) => "quickNote.failedTitle",
                None => "quickNote.emptyTitle",
            })
        }
    }

    /// 1:1 translation of `History.tsx` + `HistoryList.tsx` + `HistoryDetail.tsx` (`history.css`).
    pub(super) fn history(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let content_w = self.content_width(window);
        let split = content_w >= 690.;
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut previous = None;
        let mut matches = Vec::new();
        let mut originals = Vec::new();
        for (index, entry) in self.data.history.iter().enumerate() {
            let matches_refs = entry.references.iter().any(|r| {
                [r.text.as_deref(), r.url.as_deref(), r.name.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|text| text.to_lowercase().contains(&query))
            });
            if !query.is_empty()
                && !matches_refs
                && ![
                    entry.final_text.as_str(),
                    entry.raw_transcript.as_str(),
                    entry.asr_transcript.as_deref().unwrap_or_default(),
                    entry.app_name.as_deref().unwrap_or_default(),
                ]
                .iter()
                .any(|text| text.to_lowercase().contains(&query))
            {
                continue;
            }
            let date = DateTime::parse_from_rfc3339(&entry.created_at)
                .ok()
                .map(|d| d.with_timezone(&Local).date_naive());
            let heading = date.filter(|_| previous != date);
            matches.push((index, heading));
            previous = date;
            if has_original(entry) {
                originals.push(index);
            }
        }

        let count = matches.len();
        if self.records.list.item_count() != count {
            self.records.list.reset(count);
        }

        let active_entry = self
            .selected
            .as_ref()
            .and_then(|id| {
                matches
                    .iter()
                    .find_map(|&(idx, _)| self.data.history.get(idx).filter(|e| &e.id == id))
            })
            .or_else(|| {
                if split {
                    matches
                        .first()
                        .and_then(|&(idx, _)| self.data.history.get(idx))
                } else {
                    None
                }
            });
        let active_id = active_entry.map(|entry| entry.id.clone());

        let mut list_card = self
            .card()
            .p(px(12. * s))
            .gap(px(10. * s))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .child(self.search_field(&self.input).radius(RADIUS_PANEL));

        if self.page != Page::QuickNote && (!originals.is_empty() || self.records.selecting) {
            let mut sel_bar = self.row().flex_wrap().gap(px(6. * s));
            sel_bar = sel_bar.child(self.ol_button(
                "select-originals",
                self.t(if self.records.selecting {
                    "common.cancel"
                } else {
                    "history.selectOriginals"
                }),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                |view, _, cx| {
                    view.records.selecting ^= true;
                    view.records.originals.clear();
                    cx.notify();
                },
            ));
            if self.records.selecting {
                let ids = originals
                    .iter()
                    .map(|i| self.data.history[*i].id.clone())
                    .collect::<HashSet<_>>();
                let text = originals
                    .iter()
                    .map(|i| &self.data.history[*i])
                    .filter(|entry| self.records.originals.contains(&entry.id))
                    .map(|entry| entry.raw_transcript.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                sel_bar = sel_bar
                    .child(self.ol_button(
                        "all-originals",
                        self.t("history.selectAllOriginals"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.records.originals = ids.clone();
                            cx.notify();
                        },
                    ))
                    .child(self.ol_button(
                        "copy-originals",
                        self.t("history.copyOriginals"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            if !text.is_empty() {
                                view.copy(text.clone(), cx);
                            }
                        },
                    ));
            }
            list_card = list_card.child(sel_bar);
        }

        if count == 0 {
            let message = if self.loading {
                self.t("common.loading")
            } else if !query.is_empty() {
                self.t("history.searchNoMatch").replace("{{query}}", &query)
            } else if self.page == Page::QuickNote {
                self.t("quickNote.noTranscript")
            } else {
                self.t("emptyStates.firstUse.historyTitle")
            };
            let retry = self.notice.as_ref().map(|_| {
                self.ol_button(
                    "retry",
                    self.t("history.retry"),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.notice = None;
                        view.reload(cx);
                    },
                )
                .into_any_element()
            });
            let trigger = self
                .backend
                .get_preferences()
                .dictation_hotkey
                .display_label(self.backend.platform_profile());
            let empty_desc = if self.page == Page::QuickNote {
                None
            } else {
                self.t_opt("emptyStates.firstUse.historyDesc")
                    .map(|text| text.replace("{{trigger}}", &trigger))
            };
            list_card = list_card.child(self.empty_state_page(
                if self.page == Page::QuickNote {
                    "text"
                } else {
                    "history"
                },
                EmptyStateKind::Normal,
                message,
                empty_desc.map(gpui::SharedString::from),
                retry,
            ));
        } else {
            let active_id_for_list = active_id.clone();
            let records = list(
                self.records.list.clone(),
                cx.processor(move |view, i: usize, _, cx| {
                    let Some(&(index, heading)) = matches.get(i) else {
                        return div().into_any_element();
                    };
                    let Some(entry) = view.data.history.get(index) else {
                        return div().into_any_element();
                    };
                    let selected = active_id_for_list.as_ref() == Some(&entry.id);
                    div()
                        .w_full()
                        .when_some(heading, |row, date| {
                            row.child(
                                view.label(view.day_label(date))
                                    .text_size(px(11.5 * s))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(view.colors.ink_4)
                                    .pt(px(10. * s))
                                    .pb(px(5. * s))
                                    .pl(px(8. * s)),
                            )
                        })
                        .child(view.history_list_item(entry, index, selected, cx))
                        .into_any_element()
                }),
            )
            .size_full();
            list_card = list_card.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded(px(RADIUS_PANEL * s))
                    .overflow_hidden()
                    .child(div().absolute().inset_0().child(records)),
            );
        }

        let mut root = div().size_full().min_h_0().flex().gap(px(16. * s));
        if split {
            let list_w = ((content_w - 16.) * 4. / 12.).clamp(240., 380.);
            root = root
                .child(list_card.w(px(list_w * s)).flex_shrink_0())
                .child(self.history_detail_pane(active_entry, false, cx));
        } else if let Some(entry) = active_entry {
            root = root.child(self.history_detail_pane(Some(entry), true, cx));
        } else {
            root = root.child(list_card.flex_1());
        }

        if let Some((id, position)) = &self.records.menu {
            if let Some(entry) = self.data.history.iter().find(|entry| entry.id == *id) {
                root = root.child(
                    deferred(
                        anchored()
                            .position(*position)
                            .anchor(Corner::TopRight)
                            .snap_to_window()
                            .child(self.record_menu(entry, cx)),
                    )
                    .with_priority(2),
                );
            }
        }
        root
    }

    fn history_list_item(
        &self,
        entry: &DictationSession,
        index: usize,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let s = self.scale();
        let c = self.colors;
        let id = entry.id.clone();
        let context = id.clone();
        let style_name = self.history_style_label(entry);
        let text = self.history_display_text(entry);
        let selectable = self.records.selecting && has_original(entry);
        let checked = self.records.originals.contains(&id);

        let mut head = self.row().gap(px(6. * s));
        if selectable {
            let key = id.clone();
            head = head.child(self.ol_icon_button(
                ("sel-orig", index),
                if checked { "check" } else { "plus" },
                self.t("history.selectOriginals"),
                if checked {
                    ButtonVariant::Blue
                } else {
                    ButtonVariant::Secondary
                },
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    toggle(&mut view.records.originals, &key);
                    cx.notify();
                },
            ));
        }
        head = head
            .child(
                self.label(self.session_time(entry))
                    .font_family("monospace")
                    .text_size(px(11.5 * s))
                    .text_color(c.ink_4)
                    .flex_shrink_0(),
            )
            .child(self.pill(style_name, PillTone::Outline, PillSize::Sm))
            .child(div().flex_1())
            .child(
                self.label(self.duration(entry.duration_ms.unwrap_or_default() as f64))
                    .font_family("monospace")
                    .text_size(px(11. * s))
                    .text_color(c.ink_4)
                    .flex_shrink_0(),
            );

        div()
            .id(("record", index))
            .tab_index(0)
            .w_full()
            .mb(px(4. * s))
            .px(px(12. * s))
            .py(px(10. * s))
            .rounded(px(RADIUS_PANEL * s))
            .flex()
            .flex_col()
            .gap(px(5. * s))
            .cursor_pointer()
            .when(selected, |row| row.bg(c.surface).shadow(c.shadow_sm()))
            .when(!selected, |row| {
                row.hover(move |st| st.bg(c.choice_hover_bg))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                    view.records.menu = Some((context.clone(), event.position));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                if selectable {
                    toggle(&mut view.records.originals, &id);
                } else {
                    if view.selected.as_ref() != Some(&id) {
                        view.records.tab = ContentTab::Polished;
                        view.records.polish = None;
                    }
                    view.selected = Some(id.clone());
                }
                cx.notify();
            }))
            .child(head)
            .child(
                div()
                    .text_size(px(13. * s))
                    .line_height(px(19. * s))
                    .text_color(if selected { c.ink } else { c.ink_2 })
                    .line_clamp(2)
                    .overflow_hidden()
                    .child(text),
            )
    }
}
