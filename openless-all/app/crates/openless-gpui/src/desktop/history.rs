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

pub(super) struct Playback {
    pub id: String,
    cancelled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    samples: Arc<AtomicU32>,
    duration: Arc<AtomicU32>,
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

// Decode away from the audio callback and bound buffering independently of clip length.
fn play(
    path: &Path,
    cancelled: &AtomicBool,
    paused: Arc<AtomicBool>,
    position: Arc<AtomicU32>,
    duration: &AtomicU32,
    offset: u32,
) -> Result<()> {
    let mut wav = hound::WavReader::open(path)?;
    let spec = wav.spec();
    anyhow::ensure!(
        spec.channels == 1 && spec.bits_per_sample == 16 && spec.sample_rate == 16000,
        "Unsupported OpenLess recording"
    );
    duration.store(wav.duration(), Ordering::Relaxed);
    let offset = offset.min(wav.duration());
    wav.seek(offset)?;
    position.store(offset, Ordering::Relaxed);
    let device = cpal::default_host()
        .default_output_device()
        .context("No output device")?;
    let supported = device.default_output_config()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = usize::from(config.channels);
    #[cfg(target_os = "linux")]
    let rate = config.sample_rate;
    #[cfg(not(target_os = "linux"))]
    let rate = config.sample_rate.0;
    let (send, receive) = mpsc::sync_channel::<Vec<i16>>(4);
    let (finished, done) = mpsc::channel();
    let errors = finished.clone();
    let mut block = Vec::new();
    let mut index = 0;
    let mut phase = 0u32;
    let mut drained = false;
    let mut sample = move || {
        if paused.load(Ordering::Relaxed) {
            return 0i16;
        }
        while index >= block.len() {
            match receive.try_recv() {
                Ok(next) => {
                    block = next;
                    index = 0;
                }
                Err(mpsc::TryRecvError::Empty) => return 0i16,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !drained {
                        drained = true;
                        let _ = finished.send(Ok(()));
                    }
                    return 0;
                }
            }
        }
        let value = block[index];
        phase += spec.sample_rate;
        let consumed = phase / rate;
        index += consumed as usize;
        if consumed != 0 {
            position.fetch_add(consumed, Ordering::Relaxed);
        }
        phase %= rate;
        value
    };
    #[cfg(not(target_os = "linux"))]
    let config = &config;
    macro_rules! stream {
        ($ty:ty, $convert:expr) => {
            device.build_output_stream(
                config,
                move |output: &mut [$ty], _| {
                    let convert: fn(i16) -> $ty = $convert;
                    for frame in output.chunks_exact_mut(channels) {
                        frame.fill(convert(sample()));
                    }
                },
                move |error| {
                    let _ = errors.send(Err(anyhow::anyhow!("{error}")));
                },
                None,
            )?
        };
    }
    let stream = match format {
        cpal::SampleFormat::F32 => stream!(f32, |v| f32::from(v) / 32768.),
        cpal::SampleFormat::I16 => stream!(i16, |v| v),
        cpal::SampleFormat::U16 => stream!(u16, |v| (i32::from(v) + 32768) as u16),
        _ => anyhow::bail!("Unsupported output sample format"),
    };
    stream.play()?;
    let mut samples = wav.samples::<i16>();
    while !cancelled.load(Ordering::Acquire) {
        let mut next = samples.by_ref().take(1600).collect::<Result<Vec<_>, _>>()?;
        if next.is_empty() {
            break;
        }
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Ok(());
            }
            if let Ok(result) = done.try_recv() {
                return result;
            }
            match send.try_send(next) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(pending)) => {
                    next = pending;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => anyhow::bail!("Playback stopped"),
            }
        }
    }
    drop(send);
    while !cancelled.load(Ordering::Acquire) {
        match done.recv_timeout(Duration::from_millis(50)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        }
    }
    Ok(())
}

impl Desktop {
    pub(super) fn playback(&mut self, id: String, cx: &mut Context<Self>) {
        if self.player.take().is_some_and(|clip| clip.id == id) {
            cx.notify();
            return;
        }
        self.play_from(id, 0, cx);
    }

    fn play_from(&mut self, id: String, offset: u32, cx: &mut Context<Self>) {
        let dir = self.backend.config().data_dir.clone();
        let sender = self.sender.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(AtomicU32::new(offset));
        let duration = Arc::new(AtomicU32::new(0));
        self.player = Some(Playback {
            paused: paused.clone(),
            samples: samples.clone(),
            duration: duration.clone(),
            id: id.clone(),
            cancelled: cancelled.clone(),
        });
        let generation = cancelled.clone();
        cx.spawn(async move |view, cx| {
            while !generation.load(Ordering::Acquire) {
                gpui::Timer::after(Duration::from_millis(200)).await;
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        tokio::task::spawn_blocking(move || {
            let result = find_recording_file(&dir, &id)
                .map_err(anyhow::Error::from)
                .and_then(|path| path.context("Recording unavailable"))
                .and_then(|path| play(&path, &cancelled, paused, samples, &duration, offset));
            if !cancelled.load(Ordering::Acquire) {
                let _ = sender.send_blocking(Message::PlaybackEnded(cancelled, result));
            }
        });
        cx.notify();
    }

    pub(super) fn playback_ended(&mut self, generation: Arc<AtomicBool>, result: Result<()>) {
        if self
            .player
            .as_ref()
            .is_some_and(|player| Arc::ptr_eq(&player.cancelled, &generation))
        {
            self.player = None;
            self.notice = result.err().map(|err| err.to_string());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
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

    fn history_detail_pane(
        &self,
        entry: Option<&DictationSession>,
        mobile: bool,
        cx: &Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let mut card = self
            .card()
            .flex_1()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .gap(px(12. * s));

        let Some(entry) = entry else {
            return card.child(self.empty_state_page(
                "history",
                EmptyStateKind::Neutral,
                self.t("emptyStates.firstUse.historyTitle"),
                self.t_opt("history.desc").map(gpui::SharedString::from),
                None,
            ));
        };

        if mobile {
            card = card.child(
                div().flex().child(self.ol_button_icon(
                    "history-back",
                    "chevLeft",
                    self.t("history.backToList"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.selected = None;
                        cx.notify();
                    },
                )),
            );
        }

        let id = entry.id.clone();
        let style_name = self.history_style_label(entry);
        let time_full = DateTime::parse_from_rfc3339(&entry.created_at)
            .map(|d| {
                let local = d.with_timezone(&Local);
                format!(
                    "{} {}",
                    self.day_label(local.date_naive()),
                    local.format("%H:%M")
                )
            })
            .unwrap_or_else(|_| self.session_time(entry));
        let recorded = self.t("history.recorded").replace(
            "{{duration}}",
            &self.duration(entry.duration_ms.unwrap_or_default() as f64),
        );

        let mut meta = self
            .row()
            .flex_wrap()
            .flex_1()
            .gap(px(8. * s))
            .child(
                div()
                    .font_family("monospace")
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(time_full),
            )
            .child(self.pill(style_name.clone(), PillTone::Outline, PillSize::Sm));
        if entry.pipeline_mode.as_deref() == Some("multimodal") {
            meta = meta.child(self.pill(
                self.t("history.multimodalPipeline"),
                PillTone::Blue,
                PillSize::Sm,
            ));
        }
        if let Some(app_name) = entry.app_name.as_ref().filter(|n| !n.trim().is_empty()) {
            meta = meta.child(self.pill(app_name.clone(), PillTone::Default, PillSize::Sm));
        }
        meta = meta.child(
            div()
                .text_size(px(11.5 * s))
                .text_color(c.ink_4)
                .child(recorded),
        );

        let menu_items = self.detail_menu_items(entry);
        let detail_header = self
            .row()
            .justify_between()
            .flex_shrink_0()
            .child(meta)
            .child(self.ol_action_menu(
                gpui::SharedString::from(format!("detail-menu-{id}")),
                "more",
                32.0,
                Corner::TopRight,
                menu_items,
                cx,
            ));
        card = card.child(detail_header);

        if entry.has_audio_recording == Some(true)
            && entry.error_code.as_deref() != Some("recording")
        {
            card = card.child(self.audio_player_bar(entry, cx));
        }

        let has_asr =
            entry.asr_provider.is_some() || entry.asr_model.is_some() || entry.asr_ms.is_some();
        let has_polish =
            entry.llm_provider.is_some() || entry.llm_model.is_some() || entry.polish_ms.is_some();
        if has_asr || has_polish {
            let mut chips = self.row().gap(px(8. * s)).flex_shrink_0();
            if has_asr {
                let model = [entry.asr_provider.as_deref(), entry.asr_model.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let dur = entry.asr_ms.map(|ms| format!("{ms} ms")).unwrap_or_default();
                chips = chips.child(self.pipeline_chip("history.stepAsr", model, dur));
            }
            if has_polish {
                let model = [entry.llm_provider.as_deref(), entry.llm_model.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let dur = entry
                    .polish_ms
                    .map(|ms| format!("{ms} ms"))
                    .unwrap_or_default();
                chips = chips.child(self.pipeline_chip("history.stepPolish", model, dur));
            }
            card = card.child(chips);
        }

        let has_raw = !entry.raw_transcript.trim().is_empty();
        let has_repolish = self.records.polish.as_ref() == Some(&id)
            || self.preview.as_ref().is_some_and(|(pid, _)| pid == &id);
        let active_tab = match self.records.tab {
            ContentTab::Raw if has_raw => ContentTab::Raw,
            ContentTab::Repolish if has_repolish => ContentTab::Repolish,
            _ => ContentTab::Polished,
        };
        let polish_tab_label = match entry.source {
            HistorySource::SelectionPolish
            | HistorySource::SelectionVoiceEdit
            | HistorySource::VoiceEdit => style_name,
            _ => format!("{} · {}", self.t("history.stepPolish"), style_name),
        };

        let frame_header_left: gpui::AnyElement = if has_raw || has_repolish {
            let mut seg = self.segmented_track();
            if has_repolish {
                seg = seg.child(self.segmented_option(
                    "tab-repolish",
                    self.t("history.repolish.title"),
                    None,
                    active_tab == ContentTab::Repolish,
                    true,
                    cx,
                    |view, _, cx| {
                        view.records.tab = ContentTab::Repolish;
                        cx.notify();
                    },
                ));
            }
            seg = seg.child(self.segmented_option(
                "tab-polished",
                polish_tab_label,
                None,
                active_tab == ContentTab::Polished,
                true,
                cx,
                |view, _, cx| {
                    view.records.tab = ContentTab::Polished;
                    cx.notify();
                },
            ));
            if has_raw {
                seg = seg.child(self.segmented_option(
                    "tab-raw",
                    self.t("history.rawLabel"),
                    None,
                    active_tab == ContentTab::Raw,
                    true,
                    cx,
                    |view, _, cx| {
                        view.records.tab = ContentTab::Raw;
                        cx.notify();
                    },
                ));
            }
            seg.into_any_element()
        } else {
            self.pill(polish_tab_label, PillTone::Blue, PillSize::Sm)
                .into_any_element()
        };

        let mut content_body = div()
            .id("history-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(16. * s))
            .py(px(14. * s))
            .flex()
            .flex_col()
            .gap(px(12. * s));

        match active_tab {
            ContentTab::Polished => {
                content_body = content_body.child(
                    div()
                        .text_size(px(13.5 * s))
                        .line_height(px(23. * s))
                        .text_color(c.ink)
                        .child(self.history_display_text(entry)),
                );
                if let Some(code) = entry.error_code.as_deref() {
                    let status_key = match code {
                        "recordingFailed" | "emptyTranscript" | "transcribeFailed"
                        | "polishFailed" | "insertFailed" => {
                            Some(format!("history.failedStatus.{code}"))
                        }
                        "insertTargetChanged" | "insertOutcomeUnknown" => {
                            Some("history.failedStatus.insertFailed".into())
                        }
                        _ => None,
                    };
                    if let Some(status_key) = status_key {
                        let hint = if entry.has_audio_recording == Some(true) {
                            "history.audioRetranscribeHint"
                        } else {
                            "history.audioUnavailableHint"
                        };
                        content_body = content_body.child(self.empty_state_row(
                            EmptyStateKind::Failed,
                            format!("{} · {}", self.t(&status_key), self.t(hint)),
                            None,
                        ));
                    }
                }
            }
            ContentTab::Raw => {
                content_body = content_body.child(
                    div()
                        .text_size(px(13.5 * s))
                        .line_height(px(23. * s))
                        .text_color(c.ink_2)
                        .child(entry.raw_transcript.clone()),
                );
                if let Some(asr) = entry
                    .asr_transcript
                    .as_ref()
                    .filter(|t| *t != &entry.raw_transcript && !t.trim().is_empty())
                {
                    content_body = content_body
                        .child(
                            div()
                                .pt(px(10. * s))
                                .border_t(px(0.5))
                                .border_color(c.line_soft)
                                .text_size(px(11.5 * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.ink_4)
                                .child(self.t("history.stepAsr")),
                        )
                        .child(
                            div()
                                .text_size(px(13. * s))
                                .line_height(px(21. * s))
                                .text_color(c.ink_3)
                                .child(asr.clone()),
                        );
                }
            }
            ContentTab::Repolish => {
                let mut packs_row = self.row().flex_wrap().gap(px(6. * s));
                for pack in self.data.packs.iter().filter(|p| p.enabled) {
                    let entry_id = entry.id.clone();
                    let pack_id = pack.id.clone();
                    let chosen = self.records.pack.as_ref() == Some(&pack.id);
                    packs_row = packs_row.child(self.ol_button(
                        gpui::SharedString::from(format!("repolish-pack-{}", pack.id)),
                        self.pack_name(pack),
                        if chosen {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| view.run_polish(&entry_id, Some(pack_id.clone()), cx),
                    ));
                }
                content_body = content_body
                    .child(
                        div()
                            .text_size(px(12. * s))
                            .text_color(c.ink_3)
                            .child(self.t("history.repolish.pickStyle")),
                    )
                    .child(packs_row);
                if let Some((_, text)) = self.preview.as_ref().filter(|(pid, _)| pid == &id) {
                    content_body = content_body.child(
                        div()
                            .pt(px(10. * s))
                            .border_t(px(0.5))
                            .border_color(c.line_soft)
                            .text_size(px(13.5 * s))
                            .line_height(px(23. * s))
                            .text_color(c.ink)
                            .child(text.clone()),
                    );
                }
            }
        }

        if !entry.references.is_empty() {
            let mut materials = div()
                .mt(px(8. * s))
                .pt(px(12. * s))
                .border_t(px(0.5))
                .border_color(c.line_soft)
                .flex()
                .flex_col()
                .gap(px(8. * s));
            for reference in &entry.references {
                let label = reference
                    .text
                    .as_ref()
                    .or(reference.url.as_ref())
                    .or(reference.name.as_ref())
                    .cloned()
                    .unwrap_or_else(|| {
                        self.t("history.copiedImageLabel").replace(
                            "{{index}}",
                            &reference
                                .image_index
                                .unwrap_or(reference.sequence)
                                .to_string(),
                        )
                    });
                let mut item = div()
                    .px(px(10. * s))
                    .py(px(8. * s))
                    .rounded(px(10. * s))
                    .bg(c.surface_2)
                    .border_1()
                    .border_color(c.line)
                    .flex()
                    .items_center()
                    .gap(px(8. * s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5 * s))
                            .text_color(c.ink_2)
                            .line_clamp(3)
                            .child(label.clone()),
                    );
                if let Some(path) = reference.stored_file.as_ref().and_then(|name| {
                    openless_core::history::history_material_file_path(
                        self.backend.data_dir(),
                        &entry.id,
                        name,
                    )
                }) {
                    let entry_id = entry.id.clone();
                    let seq = reference.sequence;
                    item = item
                        .child(self.icon_button(
                            ("open-image", seq as usize),
                            "eye",
                            label.clone(),
                            cx,
                            move |_, _, cx| cx.open_with_system(&path),
                        ))
                        .child(self.ol_icon_button(
                            ("delete-image", seq as usize),
                            "trash",
                            self.t("history.deleteCopiedImage"),
                            ButtonVariant::DangerGhost,
                            ButtonSize::Sm,
                            cx,
                            move |view, window, cx| {
                                view.present(
                                    Dialog::DeleteImage(entry_id.clone(), seq, label.clone()),
                                    window,
                                    cx,
                                )
                            },
                        ));
                } else {
                    item = item.child(self.icon_button(
                        ("copy-material", reference.sequence as usize),
                        "copy",
                        self.t("common.copy"),
                        cx,
                        move |view, _, cx| view.copy(label.clone(), cx),
                    ));
                }
                materials = materials.child(item);
            }
            content_body = content_body.child(materials);
        }

        let copy_text = match active_tab {
            ContentTab::Raw => entry.raw_transcript.clone(),
            ContentTab::Repolish => self
                .preview
                .as_ref()
                .filter(|(pid, _)| pid == &id)
                .map(|(_, t)| t.clone())
                .unwrap_or_default(),
            ContentTab::Polished => self.history_display_text(entry),
        };
        let copy_label = if active_tab == ContentTab::Raw && has_original(entry) {
            self.t("history.copyOriginal")
        } else {
            self.t("common.copy")
        };
        let mut footer = div()
            .px(px(14. * s))
            .py(px(10. * s))
            .border_t(px(0.5))
            .border_color(c.line_soft)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8. * s))
            .flex_shrink_0()
            .child(
                div()
                    .text_size(px(11.5 * s))
                    .text_color(c.ink_4)
                    .child(
                        self.t("history.chars")
                            .replace("{{count}}", &copy_text.chars().count().to_string()),
                    ),
            );

        let mut footer_actions = self.row().gap(px(8. * s));
        if active_tab == ContentTab::Repolish {
            if let Some((_, preview_text)) = self.preview.as_ref().filter(|(pid, _)| pid == &id) {
                if entry.source == HistorySource::QuickNote {
                    let entry_id = entry.id.clone();
                    let result_text = preview_text.clone();
                    footer_actions = footer_actions.child(self.ol_button(
                        "apply-repolish",
                        self.t("quickNote.applyResult"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            let backend = view.backend.clone();
                            let id = entry_id.clone();
                            let text = result_text.clone();
                            let pack = view.records.pack.clone();
                            view.perform(cx, async move {
                                backend.apply_history_repolish(&id, text, pack)?;
                                Ok(())
                            });
                        },
                    ));
                }
            }
        }
        if !copy_text.trim().is_empty() {
            footer_actions = footer_actions.child(self.ol_button_icon(
                "detail-copy",
                "copy",
                copy_label,
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| view.copy(copy_text.clone(), cx),
            ));
        }
        footer = footer.child(footer_actions);

        let frame = self
            .inset_frame()
            .flex_1()
            .min_h(px(180. * s))
            .border_1()
            .border_color(c.line)
            .overflow_hidden()
            .child(
                div()
                    .px(px(12. * s))
                    .py(px(10. * s))
                    .border_b(px(0.5))
                    .border_color(c.line_soft)
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(frame_header_left),
            )
            .child(content_body)
            .child(footer);

        card.child(frame)
    }

    fn pipeline_chip(&self, label_key: &'static str, value: String, duration: String) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .flex_1()
            .min_w_0()
            .px(px(11. * s))
            .py(px(7. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .bg(c.surface)
            .border_1()
            .border_color(c.line)
            .flex()
            .items_center()
            .gap(px(8. * s))
            .child(
                div()
                    .text_size(px(11.5 * s))
                    .text_color(c.ink_4)
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .child(self.t(label_key)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_family("monospace")
                    .text_size(px(11.5 * s))
                    .text_color(c.ink_2)
                    .child(if value.is_empty() { "—".into() } else { value }),
            )
            .when(!duration.is_empty(), |row| {
                row.child(
                    div()
                        .font_family("monospace")
                        .text_size(px(11. * s))
                        .text_color(c.ink_4)
                        .whitespace_nowrap()
                        .flex_shrink_0()
                        .child(duration),
                )
            })
    }

    fn audio_player_bar(&self, entry: &DictationSession, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let id = entry.id.clone();
        let active = self.player.as_ref().filter(|p| p.id == entry.id);
        let clock = |samples: u32| format!("{}:{:02}", samples / 960000, samples / 16000 % 60);

        let mut bar = div()
            .w_full()
            .px(px(12. * s))
            .py(px(8. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .bg(c.surface)
            .border_1()
            .border_color(c.line)
            .flex()
            .items_center()
            .gap(px(8. * s))
            .flex_shrink_0();

        if let Some(player) = active {
            let paused = player.paused.load(Ordering::Relaxed);
            let elapsed = player.samples.load(Ordering::Relaxed);
            let duration = player.duration.load(Ordering::Relaxed).max(1);
            let ratio = (elapsed as f32 / duration as f32).clamp(0., 1.);
            let id_back = id.clone();
            let id_fwd = id.clone();
            let id_stop = id.clone();
            bar = bar
                .child(self.ol_icon_button(
                    "audio-toggle",
                    if paused { "play" } else { "pause" },
                    self.t(if paused {
                        "history.playRecording"
                    } else {
                        "qa.stop"
                    }),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        if let Some(player) = &view.player {
                            player.paused.fetch_xor(true, Ordering::Relaxed);
                        }
                        cx.notify();
                    },
                ))
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(px(11.5 * s))
                        .text_color(c.ink_3)
                        .child(clock(elapsed)),
                )
                .child(self.ol_button(
                    "audio-back10",
                    "−10s",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        view.play_from(id_back.clone(), elapsed.saturating_sub(160000), cx)
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .h(px(4. * s))
                        .rounded_full()
                        .bg(c.surface_2)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(c.blue)
                                .w(gpui::relative(ratio)),
                        ),
                )
                .child(self.ol_button(
                    "audio-fwd10",
                    "+10s",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        view.play_from(
                            id_fwd.clone(),
                            elapsed.saturating_add(160000).min(duration),
                            cx,
                        )
                    },
                ))
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(px(11.5 * s))
                        .text_color(c.ink_4)
                        .child(clock(duration)),
                )
                .child(self.ol_icon_button(
                    "audio-stop",
                    "close",
                    self.t("qa.stop"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.playback(id_stop.clone(), cx),
                ));
        } else {
            let total_dur = self.duration(entry.duration_ms.unwrap_or_default() as f64);
            let id_play = id.clone();
            bar = bar
                .child(self.ol_icon_button(
                    "audio-start",
                    "play",
                    self.t("history.playRecording"),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.playback(id_play.clone(), cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .h(px(4. * s))
                        .rounded_full()
                        .bg(c.surface_2),
                )
                .child(
                    div()
                        .font_family("monospace")
                        .text_size(px(11.5 * s))
                        .text_color(c.ink_4)
                        .child(total_dur),
                );
        }
        bar
    }

    fn detail_menu_items(&self, entry: &DictationSession) -> Vec<ActionMenuItem> {
        let id = entry.id.clone();
        let playing = self.player.as_ref().is_some_and(|p| p.id == id);
        let mut items = Vec::new();
        if entry.has_audio_recording == Some(true)
            && entry.error_code.as_deref() != Some("recording")
        {
            let k1 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "play",
                    self.t(if playing {
                        "qa.stop"
                    } else {
                        "history.playRecording"
                    }),
                    move |view, window, cx| view.record_action(&k1, "play", window, cx),
                )
                .icon("play"),
            );
            let k2 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "export",
                    self.t("history.exportRecording"),
                    move |view, window, cx| view.record_action(&k2, "export", window, cx),
                )
                .icon("download"),
            );
            let k3 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "asr",
                    self.t("history.retranscribe"),
                    move |view, window, cx| view.record_action(&k3, "asr", window, cx),
                )
                .icon("refresh"),
            );
        }
        if !entry.raw_transcript.is_empty() || entry.asr_transcript.is_some() {
            let k4 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "retry",
                    self.t("history.repolish.retry"),
                    move |view, window, cx| view.record_action(&k4, "retry", window, cx),
                )
                .icon("sparkle"),
            );
            let k5 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "polish",
                    self.t("history.repolish.title"),
                    move |view, window, cx| view.record_action(&k5, "polish", window, cx),
                )
                .icon("style"),
            );
        }
        if entry.source == HistorySource::Voice
            && !entry.translation_active
            && entry.error_code.is_none()
            && (!entry.final_text.trim().is_empty() || !entry.raw_transcript.trim().is_empty())
        {
            let prefs = self.backend.get_preferences();
            if prefs.vocabulary_learning_enabled || prefs.expression_learning_enabled {
                let k6 = id.clone();
                items.push(
                    ActionMenuItem::new(
                        "learn",
                        self.t("historyLearning.title"),
                        move |view, window, cx| view.record_action(&k6, "learn", window, cx),
                    )
                    .icon("vocab"),
                );
            }
        }
        if self.page == Page::QuickNote {
            let configured = !self
                .backend
                .get_preferences()
                .quick_note_export_directory
                .is_empty();
            let k7 = id.clone();
            items.push(
                ActionMenuItem::new(
                    "folder",
                    self.t(if configured {
                        "history.changeSaveDirectory"
                    } else {
                        "history.saveDirectory"
                    }),
                    move |view, window, cx| view.record_action(&k7, "folder", window, cx),
                )
                .icon("archive")
                .divider_before(),
            );
            if configured {
                let k8 = id.clone();
                items.push(
                    ActionMenuItem::new(
                        "reset",
                        self.t("history.resetSaveDirectory"),
                        move |view, window, cx| view.record_action(&k8, "reset", window, cx),
                    )
                    .icon("x"),
                );
            }
        }
        if entry.error_code.as_deref() != Some("recording") {
            let k9 = id.clone();
            items.push(
                ActionMenuItem::new("edit", self.t("vocab.edit"), move |view, window, cx| {
                    view.record_action(&k9, "edit", window, cx)
                })
                .icon("pencil")
                .divider_before(),
            );
            let k10 = id.clone();
            items.push(
                ActionMenuItem::new("delete", self.t("common.delete"), move |view, window, cx| {
                    view.record_action(&k10, "delete", window, cx)
                })
                .icon("trash")
                .danger(),
            );
        }
        items
    }

    fn record_menu(&self, entry: &DictationSession, cx: &Context<Self>) -> impl IntoElement {
        let s = self.scale();
        let c = self.colors;
        let items = self.detail_menu_items(entry);
        let mut menu = div()
            .id("record-menu")
            .occlude()
            .min_w(px(196. * s))
            .p(px(4. * s))
            .rounded(px(RADIUS_PANEL * s))
            .bg(c.select_popover_bg)
            .border_1()
            .border_color(c.select_popover_border)
            .shadow(c.shadow_popover())
            .flex()
            .flex_col()
            .gap(px(2. * s))
            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                view.records.menu = None;
                cx.notify();
            }));
        for (idx, item) in items.into_iter().enumerate() {
            if item.divider_before {
                menu = menu.child(div().h(px(1.)).mx(px(6. * s)).my(px(4. * s)).bg(c.line_soft));
            }
            let action = item.action;
            menu = menu.child(
                div()
                    .id(("ctx-item", idx))
                    .tab_index(0)
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(9. * s))
                    .px(px(10. * s))
                    .py(px(7. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .text_size(px(12.5 * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if item.danger { c.err } else { c.ink })
                    .cursor_pointer()
                    .hover(move |st| st.bg(c.choice_hover_bg))
                    .when_some(item.icon, |row, ic| {
                        row.child(
                            crate::assets::icon(ic)
                                .size(px(14. * s))
                                .text_color(if item.danger { c.err } else { c.ink_2 }),
                        )
                    })
                    .child(item.label)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.records.menu = None;
                        action(view, window, cx);
                        cx.notify();
                    })),
            );
        }
        menu
    }

    fn record_action(
        &mut self,
        id: &str,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.data.history.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        match action {
            "edit" => self.present(Dialog::EditRecord(entry), window, cx),
            "delete" => self.present(Dialog::Delete(self.page, id.to_owned()), window, cx),
            "play" => self.playback(id.to_owned(), cx),
            "export" => self.export_audio(id.to_owned(), cx),
            "folder" => self.choose_folder(cx),
            "reset" => self.update_setting(cx, |prefs| prefs.quick_note_export_directory.clear()),
            "retry" => {
                self.selected = Some(id.to_owned());
                self.records.tab = ContentTab::Repolish;
                self.run_polish(id, entry.style_pack_id, cx);
            }
            "polish" => {
                self.selected = Some(id.to_owned());
                self.records.polish = Some(id.to_owned());
                self.records.tab = ContentTab::Repolish;
            }
            "learn" => self.begin_learning(id, window, cx),
            "asr" if !self.pending => {
                let backend = self.backend.clone();
                let sender = self.sender.clone();
                let id = id.to_owned();
                self.selected = Some(id.clone());
                self.preview = None;
                self.records.pack = None;
                self.perform(cx, async move {
                    let result =
                        retranscribe_recording_with_path(&backend, id.clone(), |session| {
                            find_recording_file(backend.data_dir(), session)
                                .map_err(|error| error.to_string())?
                                .ok_or_else(|| "Recording unavailable".into())
                        })
                        .await
                        .map_err(anyhow::Error::msg)?;
                    if result.updated_entry.is_none() {
                        let _ = sender.send(Message::HistoryPreview(id, result.text)).await;
                    }
                    Ok(())
                });
                self.notice = Some(self.t("history.retranscribing"));
                self.notice_error = false;
            }
            _ => {}
        }
    }

    fn run_polish(&mut self, id: &str, pack: Option<String>, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(entry) = self.data.history.iter().find(|e| e.id == id) else {
            return;
        };
        let request = RepolishRequest {
            raw_text: if entry.raw_transcript.is_empty() {
                entry.asr_transcript.clone().unwrap_or_default()
            } else {
                entry.raw_transcript.clone()
            },
            style_pack_id: pack.filter(|id| self.data.packs.iter().any(|p| p.id == *id)),
            front_app: entry.app_name.clone(),
        };
        self.records.pack = request.style_pack_id.clone();
        self.records.polish = Some(id.to_owned());
        self.records.tab = ContentTab::Repolish;
        self.preview = None;
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let id = id.to_owned();
        let empty = self.t("history.repolish.empty");
        self.perform(cx, async move {
            let text = backend.services().auxiliary.repolish(request).await?;
            anyhow::ensure!(!text.trim().is_empty(), "{empty}");
            let _ = sender.send(Message::HistoryPreview(id, text)).await;
            Ok(())
        });
        self.notice = Some(self.t("history.repolish.applying"));
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            directories: true,
            files: false,
            multiple: false,
            prompt: Some(self.t("history.chooseSaveDirectory").into()),
        });
        cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |view, cx| match result {
                Ok(Ok(Some(mut paths))) => {
                    if let Some(dir) = paths.pop() {
                        view.update_setting(cx, move |prefs| {
                            prefs.quick_note_export_directory = dir.to_string_lossy().into_owned()
                        });
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    view.notice = Some(view.t("common.operationFailed"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_audio(&mut self, id: String, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let dir = self.backend.config().data_dir.clone();
        let name = format!("OpenLess-{id}.wav");
        let folder = self.backend.get_preferences().quick_note_export_directory;
        let direct = self.page == Page::QuickNote && !folder.is_empty();
        let prompt = (!direct).then(|| {
            cx.prompt_for_new_path(
                self.backend.config().home_dir.as_deref().unwrap_or(&dir),
                Some(&name),
            )
        });
        self.perform(cx, async move {
            let path = find_recording_file(&dir, &id)?.context("Recording unavailable")?;
            let output = if let Some(prompt) = prompt {
                let Some(output) = prompt.await?? else {
                    return Ok(());
                };
                output
            } else {
                Path::new(&folder).join(name)
            };
            let mut source = std::fs::File::open(path)?;
            let mut target = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&output)?;
            if let Err(error) =
                std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all())
            {
                drop(target);
                let _ = std::fs::remove_file(output);
                return Err(error.into());
            }
            Ok(())
        });
    }

    fn begin_learning(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.dialog.is_some() {
            return;
        }
        match self.backend.begin_history_learning(id) {
            Err(error) => self.notice = Some(error.to_string()),
            Ok(source) => {
                let prefs = self.backend.get_preferences();
                self.records.learning = Some(Learning {
                    token: source.token,
                    original: source.original_text,
                    vocabulary: prefs.vocabulary_learning_enabled,
                    expression: !prefs.vocabulary_learning_enabled
                        && prefs.expression_learning_enabled,
                    candidates: None,
                    accepted: HashSet::new(),
                    recorded: false,
                });
                self.present(Dialog::Learn, window, cx);
            }
        }
    }

    pub(super) fn review_learning(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.records.learning.as_mut() else {
            return;
        };
        if state.candidates.is_some() {
            self.resolve_dialog(true, window, cx);
            return;
        }
        match self.backend.submit_history_learning(
            &state.token,
            value,
            state.vocabulary,
            state.expression,
        ) {
            Ok(result) => {
                state.recorded = result.expression_recorded;
                state.candidates = Some(
                    result
                        .candidates
                        .into_iter()
                        .map(|candidate| {
                            (
                                candidate.id,
                                format!("{} → {}", candidate.pattern, candidate.replacement),
                            )
                        })
                        .collect(),
                );
                self.notice = None;
            }
            Err(error) => self.notice = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(super) fn learning_panel(&self, mut panel: Div, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let Some(state) = &self.records.learning else {
            return panel;
        };
        panel = panel
            .child(self.label(self.t("historyLearning.original")))
            .child(
                div()
                    .p(px(10. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(c.surface_2)
                    .border_1()
                    .border_color(c.line)
                    .text_size(px(13. * s))
                    .text_color(c.ink_2)
                    .line_clamp(4)
                    .child(state.original.clone()),
            );
        if let Some(candidates) = &state.candidates {
            if state.recorded {
                panel = panel.child(self.pill(
                    self.t("historyLearning.expressionRecorded"),
                    PillTone::Ok,
                    PillSize::Md,
                ));
            }
            if candidates.is_empty() {
                panel = panel.child(self.empty_state_row(
                    EmptyStateKind::Neutral,
                    self.t("emptyStates.allDone.historyLearningTitle"),
                    None,
                ));
            }
            for (i, (id, text)) in candidates.iter().enumerate() {
                let accepted = state.accepted.contains(id);
                let key = id.clone();
                panel = panel.child(
                    div()
                        .px(px(10. * s))
                        .py(px(8. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .bg(c.surface)
                        .border_1()
                        .border_color(c.line)
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .child(div().flex_1().font_family("monospace").child(text.clone()))
                        .child(self.ol_button(
                            ("accept", i),
                            self.t(if accepted {
                                "common.saved"
                            } else {
                                "vocabCard.accept"
                            }),
                            if accepted {
                                ButtonVariant::Tertiary
                            } else {
                                ButtonVariant::Blue
                            },
                            ButtonSize::Sm,
                            cx,
                            move |view, _, cx| {
                                let Some(state) = view.records.learning.as_mut() else {
                                    return;
                                };
                                if !accepted {
                                    match view.backend.accept_history_learning(&state.token, &key) {
                                        Ok(_) => {
                                            state.accepted.insert(key.clone());
                                        }
                                        Err(error) => view.notice = Some(error.to_string()),
                                    }
                                }
                                cx.notify();
                            },
                        )),
                );
            }
        } else {
            panel = panel
                .child(self.label(self.t("historyLearning.corrected")))
                .child(
                    self.text_field(self.dialog_field.as_ref().unwrap())
                        .multiline(110.),
                );
            let prefs = self.backend.get_preferences();
            let mut toggles = self.row().flex_wrap().gap(px(8. * s));
            for (key, enabled, selected, vocab) in [
                (
                    "historyLearning.vocabulary",
                    prefs.vocabulary_learning_enabled,
                    state.vocabulary,
                    true,
                ),
                (
                    "historyLearning.expression",
                    prefs.expression_learning_enabled,
                    state.expression,
                    false,
                ),
            ] {
                if enabled {
                    toggles = toggles.child(self.ol_button(
                        key,
                        self.t(key),
                        if selected {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            if let Some(state) = &mut view.records.learning {
                                if vocab {
                                    state.vocabulary ^= true;
                                } else {
                                    state.expression ^= true;
                                }
                                cx.notify();
                            }
                        },
                    ));
                }
            }
            panel = panel.child(toggles);
        }
        panel
    }
}
