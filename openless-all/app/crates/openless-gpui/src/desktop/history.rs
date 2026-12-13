use super::{Desktop, Dialog, Message, Page};
use anyhow::{Context as _, Result};
use chrono::{DateTime, Local};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use gpui::{
    Context, Div, FontWeight, ListAlignment, ListState, MouseButton, Pixels, Point, Window,
    anchored, deferred, div, list, prelude::*, px,
};
use gpui_component::input::Input;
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

pub(super) struct Records {
    list: ListState,
    menu: Option<(String, Point<Pixels>)>,
    raw: HashSet<String>,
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
            raw: HashSet::new(),
            polish: None,
            pack: None,
            selecting: false,
            originals: HashSet::new(),
            learning: None,
        }
    }
}

impl Records {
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
    pub(super) fn history(&self, _: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut previous = None;
        let mut matches = Vec::new();
        let mut originals = Vec::new();
        for (index, entry) in self.data.history.iter().enumerate() {
            if !query.is_empty()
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
        let mut toolbar = self.row().flex_wrap().child(
            div().flex_1().min_w(px(185. * s)).child(
                Input::new(&self.input)
                    .cleanable(true)
                    .prefix(crate::assets::icon("search")),
            ),
        );
        if !originals.is_empty() || self.records.selecting {
            toolbar = toolbar.child(self.button(
                "select-originals",
                self.t(if self.records.selecting {
                    "common.cancel"
                } else {
                    "history.selectOriginals"
                }),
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
                toolbar = toolbar
                    .child(self.button(
                        "all-originals",
                        self.t("history.selectAllOriginals"),
                        cx,
                        move |view, _, cx| {
                            view.records.originals = ids.clone();
                            cx.notify();
                        },
                    ))
                    .child(self.button(
                        "copy-originals",
                        self.t("history.copyOriginals"),
                        cx,
                        move |view, _, cx| {
                            if !text.is_empty() {
                                view.copy(text.clone(), cx);
                            }
                        },
                    ));
            }
        }
        let mut page = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(12. * s))
            .child(toolbar);
        let count = matches.len();
        if self.records.list.item_count() != count {
            self.records.list.reset(count);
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
            return page.child(
                self.card()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::assets::icon("history")
                            .size(px(30. * s))
                            .text_color(self.colors.faint),
                    )
                    .child(self.label(message))
                    .when(self.notice.is_some(), |row| {
                        row.child(self.button(
                            "retry",
                            self.t("history.retry"),
                            cx,
                            |view, _, cx| {
                                view.notice = None;
                                view.reload(cx);
                            },
                        ))
                    }),
            );
        }
        // The list needs a definite viewport. A content-sized parent measures it as zero.
        let records = list(
            self.records.list.clone(),
            cx.processor(move |view, i: usize, _, cx| {
                let Some(&(index, heading)) = matches.get(i) else {
                    return div().into_any_element();
                };
                let Some(entry) = view.data.history.get(index) else {
                    return div().into_any_element();
                };
                div()
                    .w_full()
                    .when_some(heading, |row, date| {
                        row.child(
                            view.label(view.day_label(date))
                                .font_weight(FontWeight::MEDIUM)
                                .pt(px(14. * s))
                                .pb(px(7. * s))
                                .pl(px(6. * s)),
                        )
                    })
                    .child(view.history_row(entry, index, cx))
                    .into_any_element()
            }),
        )
        .size_full();
        page = page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(div().absolute().inset_0().child(records)),
        );
        if let Some((id, position)) = &self.records.menu {
            if let Some(entry) = self.data.history.iter().find(|entry| entry.id == *id) {
                page = page.child(
                    deferred(
                        anchored()
                            .position(*position)
                            .anchor(gpui::Corner::TopRight)
                            .snap_to_window()
                            .child(self.record_menu(entry, cx)),
                    )
                    .with_priority(2),
                );
            }
        }
        page
    }

    fn history_row(
        &self,
        entry: &DictationSession,
        index: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let s = self.scale();
        let colors = self.colors;
        let id = entry.id.clone();
        let expanded = self.selected.as_ref() == Some(&id);
        let raw = self.records.raw.contains(&id);
        let style = self
            .data
            .packs
            .iter()
            .find(|p| Some(&p.id) == entry.style_pack_id.as_ref());
        let style_name = match entry.source {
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
        };
        let mut head = self.row().gap(px(9. * s));
        if self.records.selecting && has_original(entry) {
            let key = id.clone();
            head = head.child(
                self.icon_button(
                    "select",
                    if self.records.originals.contains(&id) {
                        "check"
                    } else {
                        "plus"
                    },
                    self.t("history.selectOriginals"),
                    cx,
                    move |view, _, cx| {
                        toggle(&mut view.records.originals, &key);
                        cx.notify();
                    },
                )
                .bg(colors.surface),
            );
        }
        let open = id.clone();
        let context = id.clone();
        head = head
            .child(
                self.label(self.session_time(entry))
                    .font_family("monospace"),
            )
            .child(
                self.label(style_name)
                    .truncate()
                    .rounded_full()
                    .px(px(8. * s))
                    .bg(colors.active),
            )
            .child(
                self.label(entry.app_name.clone().unwrap_or_default())
                    .flex_1()
                    .truncate(),
            )
            .child(self.label(self.duration(entry.duration_ms.unwrap_or_default() as f64)))
            .child(self.copy_record(entry, cx))
            .child(self.icon_button(
                "menu",
                "more",
                self.t("history.actionMenu"),
                cx,
                move |view, window, cx| {
                    view.records.menu = Some((open.clone(), window.mouse_position()));
                    cx.notify();
                },
            ));
        let text = if !entry.final_text.trim().is_empty() {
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
        };
        let selectable = self.records.selecting && has_original(entry);
        let mut row = self
            .card()
            .id(("record", index))
            .tab_stop(true)
            .mb(px(6. * s))
            .gap(px(5. * s))
            .py(px(10. * s))
            .rounded(px(14. * s))
            .cursor_pointer()
            .hover(move |style| style.bg(colors.muted))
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
                    view.selected = (!expanded).then(|| id.clone());
                }
                cx.notify();
            }))
            .child(head)
            .child(
                div()
                    .text_size(px(14. * s))
                    .line_height(px(22. * s))
                    .when(!expanded, |body| body.line_clamp(3).overflow_hidden())
                    .child(text),
            );
        if let Some(
            code @ ("recordingFailed" | "emptyTranscript" | "transcribeFailed" | "polishFailed"
            | "insertFailed"),
        ) = entry.error_code.as_deref()
        {
            let hint = if entry.has_audio_recording == Some(true) {
                "history.audioRetranscribeHint"
            } else {
                "history.audioUnavailableHint"
            };
            row = row.child(self.label(format!(
                "{} · {}",
                self.t(&format!("history.failedStatus.{code}")),
                self.t(hint)
            )));
        }
        if let Some(player) = self.player.as_ref().filter(|p| p.id == entry.id) {
            let key = entry.id.clone();
            let paused = player.paused.load(Ordering::Relaxed);
            let elapsed = player.samples.load(Ordering::Relaxed);
            let duration = player.duration.load(Ordering::Relaxed).max(1);
            let clock = |samples: u32| format!("{}:{:02}", samples / 960000, samples / 16000 % 60);
            let mut audio = self
                .row()
                .child(self.button(
                    "pause",
                    if paused { "▶" } else { "Ⅱ" },
                    cx,
                    |view, _, cx| {
                        if let Some(player) = &view.player {
                            player.paused.fetch_xor(true, Ordering::Relaxed);
                        }
                        cx.notify();
                    },
                ))
                .child(self.label(clock(elapsed)));
            for (label, offset) in [
                ("−10", elapsed.saturating_sub(160000)),
                ("+10", elapsed.saturating_add(160000).min(duration)),
            ] {
                let id = entry.id.clone();
                audio = audio.child(self.button(label, label, cx, move |view, _, cx| {
                    view.play_from(id.clone(), offset, cx)
                }));
                if label == "−10" {
                    audio =
                        audio.child(
                            div()
                                .flex_1()
                                .h(px(4. * s))
                                .rounded_full()
                                .bg(colors.bar)
                                .child(
                                    div().h_full().rounded_full().bg(colors.accent).w(
                                        gpui::relative((elapsed as f32 / duration as f32).min(1.)),
                                    ),
                                ),
                        );
                }
            }
            row = row.child(audio.child(self.label(clock(duration))).child(self.button(
                "stop",
                self.t("qa.stop"),
                cx,
                move |view, _, cx| view.playback(key.clone(), cx),
            )));
        }
        if expanded {
            let mut meta = self.row().flex_wrap().child(
                self.label(
                    self.t("history.chars")
                        .replace("{{count}}", &entry.final_text.chars().count().to_string()),
                ),
            );
            for (label, ms, model) in [
                ("history.stepAsr", entry.asr_ms, &entry.asr_model),
                ("history.stepPolish", entry.polish_ms, &entry.llm_model),
            ] {
                if let Some(ms) = ms {
                    meta = meta.child(self.label(format!(
                        "{} {} · {ms} ms",
                        self.t(label),
                        model.as_deref().unwrap_or_default()
                    )));
                }
            }
            row = row.child(meta);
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
                let mut item = self
                    .row()
                    .child(self.label(label.clone()).flex_1().line_clamp(4));
                if let Some(path) = reference.stored_file.as_ref().and_then(|name| {
                    openless_core::history::history_material_file_path(
                        self.backend.data_dir(),
                        &entry.id,
                        name,
                    )
                }) {
                    let id = entry.id.clone();
                    let seq = reference.sequence;
                    item = item
                        .child(self.icon_button(
                            ("open-image", seq as usize),
                            "eye",
                            label.clone(),
                            cx,
                            move |_, _, cx| cx.open_with_system(&path),
                        ))
                        .child(self.icon_button(
                            ("delete-image", seq as usize),
                            "trash",
                            self.t("history.deleteCopiedImage"),
                            cx,
                            move |view, window, cx| {
                                view.present(
                                    Dialog::DeleteImage(id.clone(), seq, label.clone()),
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
                row = row.child(item);
            }
        }
        if raw {
            let text = entry.raw_transcript.clone();
            row = row.child(
                self.card()
                    .bg(colors.surface)
                    .rounded(px(10. * s))
                    .child(
                        self.row()
                            .justify_between()
                            .child(self.label(self.t("history.rawLabel")))
                            .child(self.icon_button(
                                "copy-raw",
                                "copy",
                                self.t("history.copyOriginal"),
                                cx,
                                move |view, _, cx| view.copy(text.clone(), cx),
                            )),
                    )
                    .child(entry.raw_transcript.clone())
                    .when_some(
                        entry
                            .asr_transcript
                            .clone()
                            .filter(|t| t != &entry.raw_transcript),
                        |node, asr| node.child(self.label(self.t("history.stepAsr"))).child(asr),
                    ),
            );
        }
        if self.records.polish.as_ref() == Some(&entry.id) {
            let mut packs = self.row().flex_wrap();
            for pack in self.data.packs.iter().filter(|p| p.enabled) {
                let id = entry.id.clone();
                let pack_id = pack.id.clone();
                packs = packs.child(
                    self.button(
                        gpui::SharedString::from(pack.id.clone()),
                        pack.name.clone(),
                        cx,
                        move |view, _, cx| view.run_polish(&id, Some(pack_id.clone()), cx),
                    )
                    .bg(colors.active),
                );
            }
            row = row
                .child(self.label(self.t("history.repolish.pickStyle")))
                .child(packs);
        }
        if let Some((_, text)) = self.preview.as_ref().filter(|(id, _)| *id == entry.id) {
            let value = text.clone();
            let mut controls = self.row().child(self.icon_button(
                "copy-result",
                "copy",
                self.t("common.copy"),
                cx,
                move |view, _, cx| view.copy(value.clone(), cx),
            ));
            if entry.source == HistorySource::QuickNote {
                let id = entry.id.clone();
                let result = text.clone();
                controls = controls.child(self.button(
                    "apply",
                    self.t("quickNote.applyResult"),
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        let text = result.clone();
                        let pack = view.records.pack.clone();
                        view.perform(cx, async move {
                            backend.apply_history_repolish(&id, text, pack)?;
                            Ok(())
                        });
                    },
                ));
            }
            row = row.child(self.card().bg(colors.surface).child(text.clone()).child(
                controls.child(self.icon_button(
                    "clear-result",
                    "x",
                    self.t("history.repolish.clear"),
                    cx,
                    |view, _, cx| {
                        view.preview = None;
                        cx.notify();
                    },
                )),
            ));
        }
        row
    }

    fn record_menu(&self, entry: &DictationSession, cx: &Context<Self>) -> impl IntoElement {
        let id = entry.id.clone();
        let playing = self.player.as_ref().is_some_and(|p| p.id == id);
        let s = self.scale();
        let mut menu = self
            .card()
            .id("record-menu")
            .occlude()
            .p(px(5. * s))
            .gap_0()
            .min_w(px(204. * s))
            .rounded(px(13. * s))
            .shadow_lg()
            .border_1()
            .border_color(self.colors.active)
            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                view.records.menu = None;
                cx.notify();
            }));
        let mut actions = Vec::new();
        if entry.has_audio_recording == Some(true)
            && entry.error_code.as_deref() != Some("recording")
        {
            actions.push((
                "play",
                "play",
                if playing {
                    "qa.stop"
                } else {
                    "history.playRecording"
                },
            ));
            actions.push(("export", "download", "history.exportRecording"));
            actions.push(("asr", "refresh", "history.retranscribe"));
        }
        if !entry.raw_transcript.is_empty() || entry.asr_transcript.is_some() {
            actions.push((
                "raw",
                "eye",
                if self.records.raw.contains(&id) {
                    "history.hideRaw"
                } else {
                    "history.showRaw"
                },
            ));
            actions.push(("retry", "sparkle", "history.repolish.retry"));
            actions.push(("polish", "style", "history.repolish.title"));
        }
        if entry.source == HistorySource::Voice
            && !entry.translation_active
            && entry.error_code.is_none()
        {
            let prefs = self.backend.get_preferences();
            if prefs.vocabulary_learning_enabled || prefs.expression_learning_enabled {
                actions.push(("learn", "vocab", "historyLearning.title"));
            }
        }
        if entry.error_code.as_deref() != Some("recording") {
            actions.push(("edit", "pencil", "vocab.edit"));
            actions.push(("delete", "trash", "common.delete"));
        }
        if self.page == Page::QuickNote {
            let configured = !self
                .backend
                .get_preferences()
                .quick_note_export_directory
                .is_empty();
            actions.push((
                "folder",
                "archive",
                if configured {
                    "history.changeSaveDirectory"
                } else {
                    "history.saveDirectory"
                },
            ));
            if configured {
                actions.push(("reset", "x", "history.resetSaveDirectory"));
            }
        }
        for (action, icon, label) in actions {
            let key = id.clone();
            menu = menu.child(
                self.row()
                    .id(action)
                    .tab_stop(true)
                    .cursor_pointer()
                    .h(px(31. * s))
                    .px(px(9. * s))
                    .rounded(px(7. * s))
                    .text_size(px(13. * s))
                    .when(action == "delete", |item| {
                        item.text_color(gpui::rgb(0xef4444))
                    })
                    .hover({
                        let color = self.colors.active;
                        move |style| style.bg(color)
                    })
                    .child(crate::assets::icon(icon).size(px(14. * s)))
                    .child(self.t(label))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.records.menu = None;
                        view.record_action(&key, action, window, cx);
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
            "raw" => toggle(&mut self.records.raw, id),
            "edit" => self.present(Dialog::EditRecord(entry), window, cx),
            "delete" => self.present(Dialog::Delete(self.page, id.to_owned()), window, cx),
            "play" => self.playback(id.to_owned(), cx),
            "export" => self.export_audio(id.to_owned(), cx),
            "folder" => self.choose_folder(cx),
            "reset" => self.update_setting(cx, |prefs| prefs.quick_note_export_directory.clear()),
            "retry" => self.run_polish(id, entry.style_pack_id, cx),
            "polish" => {
                self.records.polish = Some(id.to_owned());
                self.records.raw.insert(id.to_owned());
            }
            "learn" => self.begin_learning(id, window, cx),
            "asr" if !self.pending => {
                let backend = self.backend.clone();
                let sender = self.sender.clone();
                let id = id.to_owned();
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
        self.records.polish = None;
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
                .create_new(true)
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
                    expression: prefs.expression_learning_enabled,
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
        let Some(state) = &self.records.learning else {
            return panel;
        };
        panel = panel
            .child(self.label(self.t("historyLearning.original")))
            .child(div().line_clamp(4).child(state.original.clone()));
        if let Some(candidates) = &state.candidates {
            if state.recorded {
                panel = panel.child(self.label(self.t("historyLearning.expressionRecorded")));
            }
            if candidates.is_empty() {
                panel = panel.child(self.label(self.t("emptyStates.allDone.historyLearningTitle")));
            }
            for (i, (id, text)) in candidates.iter().enumerate() {
                let accepted = state.accepted.contains(id);
                let key = id.clone();
                panel = panel.child(self.row().child(div().flex_1().child(text.clone())).child(
                    self.button(
                        ("accept", i),
                        self.t(if accepted {
                            "common.saved"
                        } else {
                            "vocabCard.accept"
                        }),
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
                    ),
                ));
            }
        } else {
            panel = panel
                .child(self.label(self.t("historyLearning.corrected")))
                .child(Input::new(self.dialog_field.as_ref().unwrap()).h(px(110. * self.scale())));
            let prefs = self.backend.get_preferences();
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
                    panel = panel.child(
                        self.button(key, self.t(key), cx, move |view, _, cx| {
                            if let Some(state) = &mut view.records.learning {
                                if vocab {
                                    state.vocabulary ^= true;
                                } else {
                                    state.expression ^= true;
                                }
                                cx.notify();
                            }
                        })
                        .when(selected, |b| {
                            b.bg(self.colors.active).child(crate::assets::icon("check"))
                        }),
                    );
                }
            }
        }
        panel
    }
}
