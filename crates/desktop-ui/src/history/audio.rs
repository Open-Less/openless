use super::*;
use crate::Transport;
use crate::ui::{CompletionNotice, ToastTone};
use std::{cell::Cell, rc::Rc, sync::atomic::Ordering, time::Duration};

/// Isolated GPUI entity for the recording audio player bar.
/// 75ms playback progress ticks notify only this entity while `SidebarView`,
/// `HistoryListView`, and `HistoryDocumentView` replay from cache in O(1).
fn resolve_audio_duration_ms(
    clip_duration: u64,
    inspected_duration: Option<u64>,
    record_duration: Option<u64>,
) -> u64 {
    if clip_duration > 0 {
        clip_duration
    } else if let Some(d) = inspected_duration.filter(|&d| d > 0) {
        d
    } else {
        record_duration.unwrap_or_default()
    }
}

pub(crate) struct AudioPlayerView {
    workspace: WeakEntity<Workspace>,
    record_id: String,
    fallback_duration_ms: Option<u64>,
    seek_rect: Rc<Cell<Bounds<Pixels>>>,
}

impl AudioPlayerView {
    fn new(
        workspace: WeakEntity<Workspace>,
        record_id: String,
        fallback_duration_ms: Option<u64>,
    ) -> Self {
        Self {
            workspace,
            record_id,
            fallback_duration_ms,
            seek_rect: Rc::new(Cell::new(Bounds::default())),
        }
    }
}

impl Render for AudioPlayerView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div();
        };
        let s = ws.read(cx);
        let id = self.record_id.clone();
        if let Some(raw) = &s.history.audio_error {
            let retry_id = id.clone();
            return col().flex_shrink_0().child(s.empty_failed(
                "history-audio-failed",
                EmptySize::Card,
                ErrorScope::Audio,
                raw,
                false,
                Workspace::ws_click(&ws, move |s, _, cx| {
                    s.history.audio_error = None;
                    s.toggle_playback(&retry_id, cx);
                }),
            ));
        }
        let clip = s.history.playing.as_ref().filter(|p| p.id == id);
        let ms = clip.map_or(0, |v| v.controls.position.load(Ordering::Relaxed));
        let clip_total = clip.map_or(0, |v| v.controls.duration.load(Ordering::Acquire));
        let total = resolve_audio_duration_ms(
            clip_total,
            s.history.audio_duration,
            self.fallback_duration_ms,
        );
        let fraction = (ms as f32 / total.max(1) as f32).min(1.);
        let playing = clip.is_some_and(|c| !c.controls.paused.load(Ordering::Acquire));
        let p = s.p;
        let stamp = |t: u64| format!("{}:{:02}", t / 60000, t / 1000 % 60);
        let save = self.seek_rect.clone();
        let rect = self.seek_rect.clone();
        let seek_id = id.clone();
        let ws_seek = ws.clone();
        let player_weak = cx.weak_entity();
        row()
            .hover_group("history-audio")
            .gap(dp(8.))
            .flex_shrink_0()
            .px(dp(8.))
            .py(dp(4.))
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.bg)
            .child(
                p.tool_in(
                    "audio-play",
                    if playing { "pause" } else { "play" },
                    s.t(if playing {
                        "desktop.pause"
                    } else {
                        "history.playRecording"
                    }),
                    "history-audio",
                    Placement::Top,
                )
                .rounded(radius::inner(radius::MD, 4.))
                .on_press(Workspace::ws_click(&ws, move |s, _, cx| {
                    s.toggle_playback(&id, cx)
                })),
            )
            .child(
                crate::ui::OdometerNumber::live(p, stamp(ms), stamp(total.max(ms)), 12., p.muted)
                    .min_w(dp(48.))
                    .justify_end()
                    .flex_shrink_0(),
            )
            .child(
                row()
                    .id("seek")
                    .h(dp(23.))
                    .flex_1()
                    .cursor_pointer()
                    .relative()
                    .child(
                        div().w_full().h(dp(5.)).bg(p.line).rounded_full().child(
                            div()
                                .w(relative(fraction))
                                .h_full()
                                .bg(p.blue)
                                .rounded_full(),
                        ),
                    )
                    .child(
                        canvas(move |r, _, _| save.set(r), |_, _, _, _| {})
                            .absolute()
                            .inset_0()
                            .size_full(),
                    )
                    .on_press(move |event: &ClickEvent, _, cx| {
                        let bounds = rect.get();
                        let ratio = ((event.position().x - bounds.origin.x)
                            / bounds.size.width.max(px(1.)))
                        .clamp(0., 1.);
                        ws_seek.update(cx, |s, cx| {
                            if s.history.playing.is_none() {
                                s.toggle_playback(&seek_id, cx);
                            }
                            if let Some(clip) = &s.history.playing {
                                clip.seek(ratio);
                            }
                        });
                        let _ = player_weak.update(cx, |_, cx| cx.notify());
                    }),
            )
            .child(
                p.numeric(stamp(total), 12., p.muted)
                    .min_w(dp(48.))
                    .flex_shrink_0(),
            )
            .child(if clip.is_some() {
                p.tool_in(
                    "audio-stop",
                    "x",
                    s.t("common.close"),
                    "history-audio",
                    Placement::Top,
                )
                .on_press(Workspace::ws_click(&ws, |s, _, cx| {
                    s.history.playing = None;
                    if let Some(player) = &s.history.audio_view {
                        gpui::App::notify(cx, player.entity_id());
                    } else {
                        cx.notify();
                    }
                }))
                .into_any_element()
            } else {
                div().size(dp(30.)).flex_shrink_0().into_any_element()
            })
    }
}

impl Workspace {
    fn delete_recordings(
        &self,
        id: Option<String>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send + 'static + use<> {
        use openless_core::recording_retention::{
            HistoryDeleteError, delete_history_with_recordings,
        };
        let core = self.desktop.core.clone();
        let active = self.t("desktop.stopRecordingFirst");
        let missing = self.t("desktop.entryUnavailable");
        async move {
            tokio::task::spawn_blocking(move || {
                delete_history_with_recordings(&core, id.as_deref()).map_err(|error| match error {
                    HistoryDeleteError::ActiveRecording => anyhow::anyhow!("{active}"),
                    HistoryDeleteError::EntryUnavailable => anyhow::anyhow!("{missing}"),
                    HistoryDeleteError::Storage(error) => anyhow::Error::from(error),
                })
            })
            .await?
        }
    }

    pub(super) fn clear_history(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let title = self.t("common.clear");
        self.destructive(
            title.clone(),
            self.t("history.confirmClearLocal"),
            title,
            w,
            cx,
            |s, _, cx| {
                s.history.playing = None;
                s.save_dialog(cx, s.delete_recordings(None), |s, _, cx| {
                    s.history.originals = None;
                    s.history.detail = false;
                    s.toast_status(s.t("history.cleared"), ToastTone::Done, cx);
                });
            },
        );
    }

    pub(super) fn delete_history_record(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id)
            || self.history.pending.is_some()
            || self.history.removed.is_some()
        {
            return;
        }
        let Some(slot) = self.history.visible_ids.iter().position(|key| key == id) else {
            return;
        };
        let Some(record) = self.records.iter().find(|record| record.id == id).cloned() else {
            return;
        };
        self.history.playing = None;
        self.history.removed = Some(RemovedRecord { record, slot });
        let id = id.to_owned();
        self.work(
            cx,
            self.delete_recordings(Some(id.clone())),
            move |s, result, cx| match result {
                Ok(()) => {
                    s.history.saved_polishes.remove(&id);
                    s.history.saved_recognitions.remove(&id);
                    s.toast_status(s.t("history.deleted"), ToastTone::Done, cx);
                    if !s.loading && s.records.iter().any(|r| r.id == id) {
                        s.refresh(crate::shell::Refresh::History, cx);
                    }
                }
                Err(error) => {
                    if s.history
                        .removed
                        .as_ref()
                        .is_some_and(|r| r.record.id == id)
                    {
                        s.history.removed = None;
                    }
                    s.toast_status(error.to_string(), ToastTone::Error, cx);
                }
            },
        );
        cx.notify();
    }

    pub(super) fn inspect_audio(&mut self, id: String, cx: &mut Context<Self>) {
        self.history.inspected = true;
        let generation = self.history.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(tokio::task::spawn_blocking(move || core.recording_duration(&id)).await??) },
            move |s, result, cx| {
                if s.history.generation == generation
                    && let Ok(duration) = result
                {
                    s.history.audio_duration = duration;
                    s.history.audio_missing = duration.is_none();
                    if let Some(player) = &s.history.audio_view {
                        gpui::App::notify(cx, player.entity_id());
                    }
                }
            },
        )
    }

    pub(super) fn toggle_playback(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(clip) = &self.history.playing
            && clip.id == id
        {
            clip.toggle();
            if let Some(player) = &self.history.audio_view {
                gpui::App::notify(cx, player.entity_id());
            } else {
                cx.notify();
            }
            return;
        }
        let platform = self.desktop.platform.clone();
        let core = self.desktop.core.clone();
        let controls = Arc::new(Transport::default());
        self.history.playing = Some(Clip {
            id: id.into(),
            controls: controls.clone(),
        });
        let player_weak = self.history.audio_view.as_ref().map(Entity::downgrade);
        let key = id.to_string();
        let state = controls.clone();
        let job = tokio::task::spawn_blocking(move || {
            let path = core.recording_for_playback(&key)?;
            platform.play(crate::PlaybackSource::Recording(path), state)
        });
        cx.spawn(async move |view, cx| {
            while !job.is_finished() {
                Timer::after(Duration::from_millis(
                    if controls.paused.load(Ordering::Relaxed) {
                        180
                    } else {
                        75
                    },
                ))
                .await;
                if controls.stopped.load(Ordering::Acquire) {
                    return;
                }
                if !controls.paused.load(Ordering::Relaxed) {
                    let notified = if let Some(player) = &player_weak {
                        player.update(cx, |_, cx| cx.notify()).is_ok()
                    } else {
                        view.update(cx, |_, cx| cx.notify()).is_ok()
                    };
                    if !notified {
                        return;
                    }
                }
            }
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update(cx, |s, cx| {
                if !controls.stopped.load(Ordering::Acquire) {
                    s.history.playing = None;
                    if let Err(error) = result {
                        log::warn!("[openless:audio] {error}");
                        s.history.audio_error = Some(error.to_string().into());
                    }
                    if let Some(player) = &s.history.audio_view {
                        gpui::App::notify(cx, player.entity_id());
                    } else {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        if let Some(player) = &self.history.audio_view {
            gpui::App::notify(cx, player.entity_id());
        } else {
            cx.notify();
        }
    }
    pub(super) fn player_view(
        &mut self,
        record_id: &str,
        fallback_duration_ms: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AudioPlayerView> {
        let weak = cx.weak_entity();
        let view = self
            .history
            .audio_view
            .get_or_insert_with(|| {
                cx.new(|_| AudioPlayerView::new(weak, record_id.to_owned(), fallback_duration_ms))
            })
            .clone();
        let mut changed = false;
        view.update(cx, |v, _| {
            if v.record_id != record_id || v.fallback_duration_ms != fallback_duration_ms {
                v.record_id = record_id.to_owned();
                v.fallback_duration_ms = fallback_duration_ms;
                changed = true;
            }
        });
        if changed {
            w.mark_view_dirty_now(view.entity_id());
        }
        view
    }
    pub(super) fn select_recording_directory(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_path(
            crate::ui::OpenPath::Directory,
            self.t("history.chooseSaveDirectory"),
            w,
            cx,
            |s, dir, _, cx| {
                s.edit(
                    "/quickNoteExportDirectory",
                    dir.to_string_lossy().to_string(),
                    cx,
                )
            },
        );
    }

    pub(super) fn export_audio(&mut self, id: &str, notes: bool, cx: &mut Context<Self>) {
        let scope = if notes {
            HistoryScope::QuickNotes
        } else {
            HistoryScope::All
        };
        let Some(plan) = openless_core::recording_retention::plan_export(id, scope, &self.prefs)
        else {
            self.toast_status(self.t("history.exportError"), ToastTone::Error, cx);
            return;
        };
        let core = self.desktop.core.clone();
        let id = id.to_owned();
        let error = self.t("history.exportError");
        self.export_file(plan.file_name, plan.destination, cx, move |path| {
            core.export_history_audio(&id, path)
                .map_err(|cause| anyhow::anyhow!("{error} ({cause})"))
        });
    }
    pub(crate) fn saved_recognition_for(&self, id: &str) -> Option<&SharedString> {
        self.history.saved_recognitions.get(id)
    }

    pub(crate) fn save_background_recognition(&mut self, id: &str, text: SharedString) {
        super::feedback::evict_oldest_cache_entry(&mut self.history.saved_recognitions, id);
        self.history.saved_recognitions.insert(id.to_owned(), text);
    }

    pub(crate) fn open_recognized_record(
        &mut self,
        id: &str,
        text: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.save_background_recognition(id, text.clone());
        self.open_record_by_id(id, cx);
        if self.selected.as_deref() == Some(id) {
            self.history.recognition = Some(Ok(text));
            self.history.tab = Tab::Recognition;
            self.history.content.set_offset(Point::default());
            cx.notify();
        }
    }

    pub(super) fn retranscribe(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.history.pending.is_some() {
            return;
        }
        self.history.pending = Some(Pending::Recognition);
        self.history.recognition = None;
        self.history.saved_recognitions.remove(id);
        self.history.tab = Tab::Recognition;
        self.history.content.set_offset(Point::default());
        let generation = self.history.generation;
        self.history.playing = None;
        cx.notify();
        let core = self.desktop.core.clone();
        let id = id.to_owned();
        let target = id.clone();
        let progress_id = self.start_progress_toast(self.t("desktop.retranscribing"), cx);
        self.work(
            cx,
            async move {
                openless_core::history_retranscription::retranscribe_recording(&core, id)
                    .await
                    .map_err(anyhow::Error::msg)
            },
            move |s, result, cx| {
                let still_here =
                    s.history.generation == generation && s.selected.as_ref() == Some(&target);
                if !still_here {
                    let open_id = target.clone();
                    match result {
                        Ok(value) => {
                            let transcript: SharedString = value.text.into();
                            s.save_background_recognition(&open_id, transcript.clone());
                            let done_msg = s.t("desktop.retranscribeDone");
                            let notice = CompletionNotice::done(done_msg, "")
                                .background(true)
                                .action(
                                    s.t("desktop.viewRecord"),
                                    std::rc::Rc::new(move |s, _, cx| {
                                        s.open_recognized_record(&open_id, transcript.clone(), cx);
                                    }),
                                );
                            s.finish_progress_toast(progress_id, notice, cx);
                        }
                        Err(error) => {
                            let message = error.to_string();
                            let reason = message
                                .strip_prefix("historyRetranscribe")
                                .unwrap_or("Provider");
                            let detail = s
                                .lang
                                .find(&format!("history.retranscribeErrors.{reason}"))
                                .unwrap_or_else(|| s.t("history.retranscribeErrors.Provider"));
                            s.finish_progress_toast(
                                progress_id,
                                CompletionNotice::inline(
                                    s.t("emptyStates.failed.retranscribeTitle"),
                                    ToastTone::Error,
                                ),
                                cx,
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("emptyStates.failed.retranscribeTitle"),
                                detail,
                                crate::notifications::NotifKind::Error,
                            )
                            .action(
                                crate::notifications::NotifAction::primary(
                                    s.t("desktop.viewRecord"),
                                    std::rc::Rc::new(move |s, _, cx| {
                                        s.open_record_by_id(&open_id, cx);
                                    }),
                                ),
                            );
                            s.notify(spec, cx);
                        }
                    }
                    return;
                }
                s.history.pending = None;
                match result {
                    Ok(value) => {
                        s.history.recognition = Some(Ok(value.text.into()));
                        s.finish_progress_toast(
                            progress_id,
                            CompletionNotice::inline(
                                s.t("desktop.retranscribeDone"),
                                ToastTone::Done,
                            ),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = error.to_string();
                        let reason = message
                            .strip_prefix("historyRetranscribe")
                            .unwrap_or("Provider");
                        if reason == "Missing" {
                            s.history.audio_missing = true;
                        }
                        let detail = s
                            .lang
                            .find(&format!("history.retranscribeErrors.{reason}"))
                            .unwrap_or_else(|| s.t("history.retranscribeErrors.Provider"));
                        s.history.recognition = Some(Err(detail));
                        s.finish_progress_toast(
                            progress_id,
                            CompletionNotice::inline(
                                s.t("emptyStates.failed.retranscribeTitle"),
                                ToastTone::Error,
                            ),
                            cx,
                        );
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_audio_duration_ms;

    #[test]
    fn audio_duration_falls_back_to_record_duration_before_inspection_resolves() {
        assert_eq!(resolve_audio_duration_ms(0, None, Some(14_200)), 14_200);
        assert_eq!(resolve_audio_duration_ms(0, Some(0), Some(14_200)), 14_200);
        assert_eq!(
            resolve_audio_duration_ms(0, Some(15_000), Some(14_200)),
            15_000
        );
        assert_eq!(
            resolve_audio_duration_ms(15_123, Some(15_000), Some(14_200)),
            15_123
        );
        assert_eq!(resolve_audio_duration_ms(0, None, None), 0);
    }
}
