use super::{Desktop, Message};
use anyhow::{Context as _, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use gpui::{Context, Div, div, prelude::*};
use openless_core::{
    DictationSession, HistorySource, RepolishRequest,
    history_retranscription::{find_recording_file, retranscribe_recording_with_path},
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

pub(super) struct Playback {
    pub id: String,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

// Decode away from the audio callback and bound buffering independently of clip length.
fn play(path: &Path, cancelled: &AtomicBool) -> Result<()> {
    let mut wav = hound::WavReader::open(path)?;
    let spec = wav.spec();
    anyhow::ensure!(
        spec.channels == 1 && spec.bits_per_sample == 16 && spec.sample_rate == 16000,
        "Unsupported OpenLess recording"
    );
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
        index += (phase / rate) as usize;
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
        let dir = self.backend.config().data_dir.clone();
        let sender = self.sender.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.player = Some(Playback {
            id: id.clone(),
            cancelled: cancelled.clone(),
        });
        tokio::task::spawn_blocking(move || {
            let result = find_recording_file(&dir, &id)
                .map_err(anyhow::Error::from)
                .and_then(|path| path.context("Recording unavailable"))
                .and_then(|path| play(&path, &cancelled));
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

    pub(super) fn history_actions(&self, entry: &DictationSession, cx: &Context<Self>) -> Div {
        let id = entry.id.clone();
        let playing = self.player.as_ref().is_some_and(|clip| clip.id == id);
        let mut actions = self.row().flex_wrap();
        if entry.has_audio_recording == Some(true) {
            let replay = id.clone();
            let export = id.clone();
            actions = actions
                .child(self.button(
                    "play",
                    self.t(if playing {
                        "qa.stop"
                    } else {
                        "history.playRecording"
                    }),
                    cx,
                    move |view, _, cx| view.playback(replay.clone(), cx),
                ))
                .child(self.button(
                    "export",
                    self.t("history.exportRecording"),
                    cx,
                    move |view, _, cx| {
                        let dir = view.backend.config().data_dir.clone();
                        let name = format!("OpenLess-{export}.wav");
                        let destination = cx.prompt_for_new_path(
                            view.backend.config().home_dir.as_deref().unwrap_or(&dir),
                            Some(&name),
                        );
                        let id = export.clone();
                        view.perform(cx, async move {
                            if let Some(output) = destination.await?? {
                                let path = find_recording_file(&dir, &id)?
                                    .context("Recording unavailable")?;
                                let mut file = std::fs::File::open(&path)?;
                                let mut target = std::fs::OpenOptions::new()
                                    .write(true)
                                    .create_new(true)
                                    .open(&output)?;
                                if let Err(error) = std::io::copy(&mut file, &mut target)
                                    .and_then(|_| target.sync_all())
                                {
                                    drop(target);
                                    let _ = std::fs::remove_file(output);
                                    return Err(error.into());
                                }
                            }
                            Ok(())
                        });
                    },
                ))
                .child(self.button(
                    "retranscribe",
                    self.t("history.retranscribe"),
                    cx,
                    move |view, _, cx| {
                        let id = id.clone();
                        let backend = view.backend.clone();
                        let sender = view.sender.clone();
                        view.perform(cx, async move {
                            let result =
                                retranscribe_recording_with_path(&backend, id.clone(), |session| {
                                    find_recording_file(&backend.config().data_dir, session)
                                        .map_err(|error| error.to_string())?
                                        .ok_or_else(|| "Recording unavailable".into())
                                })
                                .await
                                .map_err(anyhow::Error::msg)?;
                            if result.updated_entry.is_none() {
                                sender
                                    .send(Message::HistoryPreview(id, result.text))
                                    .await
                                    .ok();
                            }
                            Ok(())
                        });
                    },
                ));
        }
        if !entry.raw_transcript.trim().is_empty() {
            let entry = entry.clone();
            actions = actions.child(self.button(
                "repolish",
                self.t("history.repolish.title"),
                cx,
                move |view, _, cx| {
                    let backend = view.backend.clone();
                    let entry = entry.clone();
                    let sender = view.sender.clone();
                    view.perform(cx, async move {
                        let text = backend
                            .services()
                            .auxiliary
                            .repolish(RepolishRequest {
                                raw_text: entry.raw_transcript,
                                style_pack_id: entry.style_pack_id.clone(),
                                front_app: entry.app_name,
                            })
                            .await?;
                        if entry.source == HistorySource::QuickNote {
                            backend.apply_history_repolish(&entry.id, text, entry.style_pack_id)?;
                        } else {
                            sender
                                .send(Message::HistoryPreview(entry.id, text))
                                .await
                                .ok();
                        }
                        Ok(())
                    });
                },
            ));
        }
        let mut block = div().child(actions);
        if let Some((_, text)) = self.preview.as_ref().filter(|(id, _)| *id == entry.id) {
            let text = text.clone();
            block = block.child(self.card().child(text.clone()).child(self.button(
                "copy-preview",
                self.t("common.copy"),
                cx,
                move |view, _, cx| view.copy(text.clone(), cx),
            )));
        }
        block
    }
}
