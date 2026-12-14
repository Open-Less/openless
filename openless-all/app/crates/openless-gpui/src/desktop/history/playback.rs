use super::*;

pub(in crate::desktop) struct Playback {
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
    pub(in crate::desktop) fn playback(&mut self, id: String, cx: &mut Context<Self>) {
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

    pub(in crate::desktop) fn playback_ended(&mut self, generation: Arc<AtomicBool>, result: Result<()>) {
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


impl Desktop {
    pub(in crate::desktop) fn audio_player_bar(&self, entry: &DictationSession, cx: &Context<Self>) -> Div {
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
}
