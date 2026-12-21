use super::*;
use crate::Transport;
use anyhow::{Result, ensure};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::Ordering,
    time::Duration,
};

/// Isolated GPUI entity for the recording audio player bar.
/// 75ms playback progress ticks notify only this entity while `SidebarView`,
/// `HistoryListView`, and `HistoryDocumentView` replay from cache in O(1).
pub(crate) struct AudioPlayerView {
    workspace: WeakEntity<Workspace>,
    record_id: String,
    seek_rect: Rc<Cell<Bounds<Pixels>>>,
}

impl AudioPlayerView {
    fn new(workspace: WeakEntity<Workspace>, record_id: String) -> Self {
        Self {
            workspace,
            record_id,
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
        let total = clip.map_or(0, |v| v.controls.duration.load(Ordering::Acquire));
        let total = if total == 0 {
            s.history.audio_duration.unwrap_or_default()
        } else {
            total
        };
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
            .border_1()
            .border_color(p.line)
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
                p.numeric(stamp(ms), 12., p.muted)
                    .min_w(dp(38.))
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
                    .min_w(dp(38.))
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

fn archives(root: &Path, id: &str) -> Vec<PathBuf> {
    if !uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id) {
        return vec![];
    }
    [root.join("recordings"), root.join("quick-notes/recordings")]
        .into_iter()
        .filter(|dir| {
            !dir.ancestors()
                .take_while(|a| *a != root)
                .any(Path::is_symlink)
        })
        .map(|dir| dir.join(format!("{id}.wav")))
        .collect()
}
fn archive(root: &Path, id: &str) -> Result<PathBuf> {
    archives(root, id)
        .into_iter()
        .find(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.len() > 44))
        .ok_or_else(|| anyhow::anyhow!("Recording not found"))
}

impl Workspace {
    pub(super) fn delete_history(
        &mut self,
        id: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let single = id.is_some();
        let title = self.t(if single {
            "common.delete"
        } else {
            "common.clear"
        });
        self.destructive(
            title.clone(),
            self.t(if single {
                "history.confirmDeleteLocal"
            } else {
                "history.confirmClearLocal"
            }),
            title,
            w,
            cx,
            move |s, _, cx| {
                let core = s.desktop.core.clone();
                let id = id.clone();
                let err_recording = s.t("desktop.stopRecordingFirst").to_string();
                let err_missing = s.t("desktop.entryUnavailable").to_string();
                s.history.playing = None;
                s.save_dialog(
                    cx,
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let state = core.snapshot();
                            let active = state.dictation.session_id.into_iter().chain(
                                state
                                    .processing_dictations
                                    .iter()
                                    .filter_map(|job| job.session_id),
                            );
                            for session in active {
                                ensure!(
                                    id.as_deref().is_some_and(|i| i != session.to_string()),
                                    "{err_recording}"
                                );
                            }
                            let entries = core.list_history()?;
                            let ids = if let Some(id) = id {
                                ensure!(entries.iter().any(|r| r.id == id), "{err_missing}");
                                core.delete_history(&id)?;
                                vec![id]
                            } else {
                                let ids = entries
                                    .into_iter()
                                    .filter(|r| r.source != HistorySource::QuickNote)
                                    .map(|r| r.id)
                                    .collect();
                                core.clear_history()?;
                                ids
                            };
                            for entry in ids {
                                for wav in archives(core.data_dir(), &entry) {
                                    for path in [wav.with_extension("raw.wav"), wav] {
                                        if let Err(error) = fs::remove_file(path)
                                            && error.kind() != std::io::ErrorKind::NotFound
                                        {
                                            log::warn!("Recording cleanup: {error}");
                                        }
                                    }
                                }
                            }
                            Ok(())
                        })
                        .await?
                    },
                    move |s, _, cx| {
                        s.history.detail = false;
                        s.toast(
                            s.t(if single {
                                "history.deleted"
                            } else {
                                "history.cleared"
                            }),
                            false,
                            cx,
                        );
                    },
                );
            },
        );
    }

    pub(super) fn inspect_audio(&mut self, id: String, cx: &mut Context<Self>) {
        self.history.inspected = true;
        let generation = self.history.generation;
        let root = self.desktop.core.data_dir().to_owned();
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let Ok(path) = archive(&root, &id) else {
                        return Ok(None);
                    };
                    let wav = hound::WavReader::open(path)?;
                    let rate = wav.spec().sample_rate;
                    ensure!(rate != 0 && wav.duration() > 0, "Empty recording");
                    Ok(Some(wav.duration() as u64 * 1000 / u64::from(rate)))
                })
                .await?
            },
            move |s, result, _| {
                if s.history.generation == generation
                    && let Ok(duration) = result
                {
                    s.history.audio_duration = duration;
                    s.history.audio_missing = duration.is_none()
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
        let root = self.desktop.core.data_dir().to_owned();
        let controls = Arc::new(Transport::default());
        self.history.playing = Some(Clip {
            id: id.into(),
            controls: controls.clone(),
        });
        let player_weak = self
            .history
            .audio_view
            .as_ref()
            .map(Entity::downgrade);
        let key = id.to_string();
        let state = controls.clone();
        let job = tokio::task::spawn_blocking(move || platform.play(archive(&root, &key)?, state));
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
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AudioPlayerView> {
        let weak = cx.weak_entity();
        let view = self
            .history
            .audio_view
            .get_or_insert_with(|| cx.new(|_| AudioPlayerView::new(weak, record_id.to_owned())))
            .clone();
        let mut changed = false;
        view.update(cx, |v, _| {
            if v.record_id != record_id {
                v.record_id = record_id.to_owned();
                changed = true;
            }
        });
        if changed {
            w.mark_view_dirty_now(view.entity_id());
        }
        view
    }
    pub(super) fn select_recording_directory(&mut self, cx: &mut Context<Self>) {
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.t("history.chooseSaveDirectory")),
            file_extensions: Vec::new(),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = pick.await
                && let Some(dir) = paths.first()
            {
                let _ = view.update(cx, |s, cx| {
                    s.edit(
                        "/quickNoteExportDirectory",
                        dir.to_string_lossy().to_string(),
                        cx,
                    )
                });
            }
        })
        .detach()
    }

    pub(super) fn export_audio(&mut self, id: &str, notes: bool, cx: &mut Context<Self>) {
        let file = format!("openless-recording-{id}.wav");
        let name = self.prefs.quick_note_export_directory.trim();
        let dir = if notes && !name.is_empty() {
            Some(PathBuf::from(name))
        } else {
            None
        };
        let picker = dir.is_none().then(|| {
            cx.prompt_for_new_path(
                self.desktop
                    .core
                    .config()
                    .home_dir
                    .as_deref()
                    .unwrap_or(Path::new(".")),
                Some(&file),
            )
        });
        let root = self.desktop.core.data_dir().to_owned();
        let id = id.to_string();
        cx.spawn(async move |view, cx| {
            let path = if let Some(picker) = picker {
                match picker.await {
                    Ok(Ok(Some(p))) => p,
                    Ok(Ok(None)) => return,
                    _ => {
                        let _ =
                            view.update(cx, |s, cx| s.toast(s.t("history.exportError"), true, cx));
                        return;
                    }
                }
            } else {
                dir.unwrap().join(file)
            };
            let display = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("openless-recording-{id}.wav"));
            let progress_id = view
                .update(cx, |s, cx| {
                    let msg = s
                        .lang
                        .fmt("desktop.exporting", &[("name", display.clone())]);
                    s.start_progress_toast(msg, cx)
                })
                .unwrap_or(0);
            let reveal_path = path.clone();
            let exported = tokio::task::spawn_blocking(move || -> Result<()> {
                let source = archive(&root, &id)?;
                ensure!(
                    source != path,
                    "Choose a location outside the recording archive"
                );
                let mut input = fs::File::open(&source)?;
                let parent = path
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("Invalid export path"))?;
                fs::create_dir_all(parent)?;
                let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                std::io::copy(&mut input, &mut temp)?;
                temp.persist(path)?;
                Ok(())
            })
            .await;
            let _ = view.update(cx, |s, cx| match exported {
                Ok(Ok(())) => {
                    let msg = s
                        .lang
                        .fmt("desktop.exported", &[("name", display.clone())]);
                    let path_display = reveal_path.display().to_string();
                    let reveal = crate::toast::ToastAction {
                        label: s.t("desktop.revealInFiles"),
                        callback: std::rc::Rc::new(move |_, _, _| {
                            crate::actions::reveal_in_file_manager(&reveal_path);
                        }),
                    };
                    if !s.finish_progress_toast(
                        progress_id,
                        msg.clone(),
                        crate::toast::ToastTone::Done,
                        Some(reveal.clone()),
                        cx,
                    ) {
                        let spec = crate::notifications::NotificationSpec::new(
                            msg,
                            path_display,
                            crate::notifications::NotifKind::Success,
                        )
                        .action(crate::notifications::NotifAction::primary(
                            reveal.label,
                            reveal.callback,
                        ));
                        s.notify(spec, cx);
                    }
                }
                _ => {
                    let err_msg = s.t("history.exportError");
                    if !s.finish_progress_toast(
                        progress_id,
                        err_msg.clone(),
                        crate::toast::ToastTone::Error,
                        None,
                        cx,
                    ) {
                        s.toast(err_msg, true, cx);
                    }
                }
            });
        })
        .detach();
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
                openless_core::history_retranscription::retranscribe_recording_with_path(
                    &core,
                    id,
                    |key| archive(core.data_dir(), key).map_err(|e| e.to_string()),
                )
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
                            let open_action = crate::toast::ToastAction {
                                label: s.t("desktop.viewRecord"),
                                callback: std::rc::Rc::new(move |s, _, cx| {
                                    s.open_recognized_record(&open_id, transcript.clone(), cx);
                                }),
                            };
                            let _ = s.finish_progress_toast(
                                progress_id,
                                done_msg.clone(),
                                crate::toast::ToastTone::Done,
                                Some(open_action.clone()),
                                cx,
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                done_msg,
                                SharedString::default(),
                                crate::notifications::NotifKind::Success,
                            )
                            .action(crate::notifications::NotifAction::primary(
                                open_action.label,
                                open_action.callback,
                            ));
                            s.notify(spec, cx);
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
                            let _ = s.finish_progress_toast(
                                progress_id,
                                s.t("emptyStates.failed.retranscribeTitle"),
                                crate::toast::ToastTone::Error,
                                None,
                                cx,
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("emptyStates.failed.retranscribeTitle"),
                                detail,
                                crate::notifications::NotifKind::Error,
                            )
                            .action(crate::notifications::NotifAction::primary(
                                s.t("desktop.viewRecord"),
                                std::rc::Rc::new(move |s, _, cx| {
                                    s.open_record_by_id(&open_id, cx);
                                }),
                            ));
                            s.notify(spec, cx);
                        }
                    }
                    return;
                }
                s.history.pending = None;
                match result {
                    Ok(value) => {
                        s.history.recognition = Some(Ok(value.text.into()));
                        let _ = s.finish_progress_toast(
                            progress_id,
                            s.t("desktop.retranscribeDone"),
                            crate::toast::ToastTone::Done,
                            None,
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
                        let _ = s.finish_progress_toast(
                            progress_id,
                            s.t("emptyStates.failed.retranscribeTitle"),
                            crate::toast::ToastTone::Error,
                            None,
                            cx,
                        );
                    }
                }
            },
        );
    }
}
