use super::*;
use crate::Transport;
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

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
                                    "Stop recording before deleting its history"
                                );
                            }
                            let entries = core.list_history()?;
                            let ids = if let Some(id) = id {
                                ensure!(
                                    entries.iter().any(|r| r.id == id),
                                    "History entry is no longer available"
                                );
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
            cx.notify();
            return;
        }
        let platform = self.desktop.platform.clone();
        let root = self.desktop.core.data_dir().to_owned();
        let controls = Arc::new(Transport::default());
        self.history.playing = Some(Clip {
            id: id.into(),
            controls: controls.clone(),
        });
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
                if !controls.paused.load(Ordering::Relaxed)
                    && view.update(cx, |_, cx| cx.notify()).is_err()
                {
                    return;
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
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn player(&self, r: &DictationSession, cx: &Context<Self>) -> Div {
        let id = r.id.clone();
        if let Some(raw) = &self.history.audio_error {
            let retry_id = id.clone();
            return col().flex_shrink_0().child(self.empty_failed(
                "history-audio-failed",
                EmptySize::Card,
                ErrorScope::Audio,
                raw,
                false,
                self.click(cx, move |s, _, cx| {
                    s.history.audio_error = None;
                    s.toggle_playback(&retry_id, cx);
                }),
            ));
        }
        let clip = self.history.playing.as_ref().filter(|p| p.id == id);
        let ms = clip.map_or(0, |v| v.controls.position.load(Ordering::Relaxed));
        let total = clip.map_or(0, |v| v.controls.duration.load(Ordering::Acquire));
        let total = if total == 0 {
            self.history.audio_duration.unwrap_or_default()
        } else {
            total
        };
        let fraction = (ms as f32 / total.max(1) as f32).min(1.);
        let playing = clip.is_some_and(|c| !c.controls.paused.load(Ordering::Acquire));
        let p = self.p;
        let stamp = |t: u64| format!("{}:{:02}", t / 60000, t / 1000 % 60);
        let rect = Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let save = rect.clone();
        let seek_id = id.clone();
        row()
            .hover_group("history-audio")
            .gap(dp(9.))
            .flex_shrink_0()
            .px(dp(7.))
            .py(dp(4.))
            .rounded(dp(12.))
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .child(
                p.tool_in(
                    "audio-play",
                    if playing { "pause" } else { "play" },
                    self.t(if playing {
                        "desktop.pause"
                    } else {
                        "history.playRecording"
                    }),
                    "history-audio",
                    Placement::Top,
                )
                .on_press(self.click(cx, move |s, _, cx| s.toggle_playback(&id, cx))),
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
                    .on_press(cx.listener(move |s, event: &ClickEvent, _, cx| {
                        let bounds = rect.get();
                        let ratio = ((event.position().x - bounds.origin.x)
                            / bounds.size.width.max(px(1.)))
                        .clamp(0., 1.);
                        if s.history.playing.is_none() {
                            s.toggle_playback(&seek_id, cx);
                        }
                        if let Some(clip) = &s.history.playing {
                            clip.seek(ratio)
                        }
                        cx.notify();
                    })),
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
                    self.t("common.close"),
                    "history-audio",
                    Placement::Top,
                )
                .on_press(self.click(cx, |s, _, cx| {
                    s.history.playing = None;
                    cx.notify()
                }))
                .into_any_element()
            } else {
                div().size(dp(30.)).flex_shrink_0().into_any_element()
            })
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
            let _ = view.update(cx, |s, cx| {
                let ok = matches!(exported, Ok(Ok(())));
                s.toast(
                    s.t(if ok {
                        "common.saved"
                    } else {
                        "history.exportError"
                    }),
                    !ok,
                    cx,
                );
            });
        })
        .detach();
    }
    pub(super) fn retranscribe(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.history.pending.is_some() {
            return;
        }
        self.history.pending = Some(Pending::Recognition);
        self.history.recognition = None;
        self.history.tab = Tab::Recognition;
        self.history.content.set_offset(Point::default());
        let generation = self.history.generation;
        self.history.playing = None;
        cx.notify();
        let core = self.desktop.core.clone();
        let id = id.to_owned();
        let target = id.clone();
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
            move |s, result, _| {
                if s.history.generation != generation || s.selected.as_ref() != Some(&target) {
                    return;
                }
                s.history.pending = None;
                s.history.recognition = Some(match result {
                    Ok(value) => Ok(value.text.into()),
                    Err(error) => {
                        let message = error.to_string();
                        let reason = message
                            .strip_prefix("historyRetranscribe")
                            .unwrap_or("Provider");
                        if reason == "Missing" {
                            s.history.audio_missing = true;
                        }
                        Err(s
                            .lang
                            .find(&format!("history.retranscribeErrors.{reason}"))
                            .unwrap_or_else(|| s.t("history.retranscribeErrors.Provider")))
                    }
                });
            },
        );
    }
}
use std::rc::Rc;
