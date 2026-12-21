use crate::{Platform, Transport, widgets::*};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use openh264::{
    decoder::{Decoder, DecoderConfig, Flush},
    formats::YUVSource,
};
use std::{
    cell::Cell,
    io::Cursor,
    rc::Rc,
    sync::{Arc, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct Assets {
    video: &'static [u8],
    sound: &'static [u8],
}
impl Assets {
    fn get(key: &str) -> Self {
        macro_rules! media {
            ($name:literal) => {
                Self {
                    video: include_bytes!(concat!("../../assets/guide/", $name, ".mp4")),
                    sound: include_bytes!(concat!("../../assets/guide/", $name, ".wav.gz")),
                }
            };
        }
        match key {
            "advanced" => media!("advanced"),
            "materials" => media!("materials"),
            _ => media!("shortcut"),
        }
    }
}
struct Frame {
    image: Arc<RenderImage>,
    at: Duration,
    total: Duration,
    epoch: u64,
}
enum Playback {
    Pause(bool),
    Seek(f32, u64),
}

fn frame_packet(input: &[u8], output: &mut Vec<u8>) -> Result<()> {
    let mut data = input;
    while !data.is_empty() {
        let header = data.get(..4).context("Truncated tutorial video")?;
        let length = u32::from_be_bytes(header.try_into()?) as usize;
        let nal = data.get(4..4 + length).context("Bad video frame")?;
        output.extend_from_slice(&[0, 0, 0, 1]);
        output.extend_from_slice(nal);
        data = &data[4 + length..];
    }
    Ok(())
}
fn decode(
    assets: Assets,
    events: mpsc::Receiver<Playback>,
    output: async_channel::Sender<Frame>,
) -> Result<()> {
    let mut mp4 =
        mp4::Mp4Reader::read_header(Cursor::new(assets.video), assets.video.len() as u64)?;
    let track = mp4
        .tracks()
        .values()
        .find(|t| matches!(t.media_type(), Ok(mp4::MediaType::H264)))
        .context("Missing guide track")?;
    let id = track.track_id();
    let duration = track.duration();
    let scale = track.timescale() as f64;
    let header = [
        &[0u8, 0, 0, 1][..],
        track.sequence_parameter_set()?,
        &[0, 0, 0, 1],
        track.picture_parameter_set()?,
    ]
    .concat();
    let count = track.sample_count();
    ensure!(
        scale > 0. && count > 0 && count <= 10000 && !duration.is_zero(),
        "Invalid guide timing"
    );
    let mut samples = Vec::with_capacity(count as usize);
    for n in 1..=count {
        let sample = mp4.read_sample(id, n)?.context("Missing tutorial frame")?;
        let timestamp = Duration::from_secs_f64(sample.start_time as f64 / scale);
        samples.push((timestamp, sample));
    }
    let mut decoder = Decoder::with_api_config(
        openh264::OpenH264API::from_source(),
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    )?;
    let mut packet = Vec::new();
    let mut cursor = 0;
    let mut clock = Instant::now();
    let mut offset = Duration::ZERO;
    let mut paused = false;
    let mut requested = Some(Duration::ZERO);
    let mut epoch = 0;
    loop {
        let pos = if paused {
            offset
        } else {
            offset.saturating_add(clock.elapsed())
        };
        let target = samples.get(cursor).map_or(duration, |s| s.0);
        let command = if paused && requested.is_none() {
            match events.recv() {
                Ok(value) => Some(value),
                Err(_) => break,
            }
        } else {
            let wait = if requested.is_some() {
                Duration::ZERO
            } else {
                target.saturating_sub(pos)
            };
            match events.recv_timeout(wait) {
                Ok(value) => Some(value),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => None,
            }
        };
        match command {
            Some(Playback::Pause(pause)) => {
                if paused != pause {
                    if !paused {
                        offset += clock.elapsed();
                    }
                    paused = pause;
                    clock = Instant::now()
                }
                continue;
            }
            Some(Playback::Seek(ratio, seq)) => {
                offset = duration.mul_f32(ratio.clamp(0., 0.99999));
                epoch = seq;
                cursor = samples.partition_point(|s| s.0 <= offset).saturating_sub(1);
                while cursor > 0 && !samples[cursor].1.is_sync {
                    cursor -= 1
                }
                requested = Some(offset);
                clock = Instant::now();
                continue;
            }
            None => {}
        }
        if cursor >= samples.len() {
            cursor = 0;
            offset = Duration::ZERO;
            clock = Instant::now();
            requested = Some(Duration::ZERO);
            continue;
        }
        let (at, sample) = &samples[cursor];
        cursor += 1;
        packet.clear();
        if sample.is_sync {
            packet.extend_from_slice(&header)
        }
        frame_packet(&sample.bytes, &mut packet)?;
        let Some(image) = decoder.decode(&packet)? else {
            continue;
        };
        let deadline = requested.unwrap_or_else(|| offset + clock.elapsed());
        if samples.get(cursor).is_some_and(|next| next.0 <= deadline) {
            continue;
        }
        if output.is_full() && requested.is_none() {
            continue;
        }
        if requested.take().is_some() {
            clock = Instant::now()
        }
        let (width, height) = image.dimensions();
        ensure!(
            width <= 1152 && height <= 768,
            "Unexpected guide resolution"
        );
        let mut pixels = ::image::RgbaImage::new(width as u32, height as u32);
        image.write_rgba8(pixels.as_mut());
        for pixel in pixels.as_flat_samples_mut().samples.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2)
        }
        let image = Arc::new(RenderImage::new(vec![::image::Frame::new(pixels)]));
        if output
            .send_blocking(Frame {
                image,
                at: *at,
                total: duration,
                epoch,
            })
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

pub(super) struct Video {
    pub key: &'static str,
    pub expanded: bool,
    platform: Arc<dyn Platform>,
    control: mpsc::Sender<Playback>,
    frame: Option<Frame>,
    audio: Option<Arc<Transport>>,
    paused: bool,
    hidden: bool,
    failed: bool,
    epoch: u64,
}
impl Drop for Video {
    fn drop(&mut self) {
        self.stop_audio();
    }
}
impl Video {
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.stop_audio();
        self.failed = false;
        self.paused = false;
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(old) = self.frame.take() {
            cx.drop_image(old.image, None);
        }
        let assets = Assets::get(self.key);
        let (control, events) = mpsc::channel();
        let (output, stream) = async_channel::bounded(1);
        self.control = control;
        let epoch = self.epoch;
        let _ = self.control.send(Playback::Seek(0., epoch));
        let job = tokio::task::spawn_blocking(move || decode(assets, events, output));
        cx.spawn(async move |view, cx| {
            while let Ok(frame) = stream.recv().await {
                if view
                    .update(cx, |v, cx| {
                        if frame.epoch != v.epoch {
                            return;
                        }
                        if let Some(old) = v.frame.take() {
                            if frame.at < old.at
                                && let Some(track) = &v.audio
                            {
                                track.seek_ms(frame.at.as_millis() as u64)
                            }
                            cx.drop_image(old.image, None);
                        }
                        v.frame = Some(frame);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
            if !matches!(job.await, Ok(Ok(()))) {
                let _ = view.update(cx, |v, cx| {
                    v.failed = true;
                    cx.notify()
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn new(
        key: &'static str,
        platform: Arc<dyn Platform>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let assets = Assets::get(key);
        let (control, events) = mpsc::channel();
        let (output, stream) = async_channel::bounded(1);
        let job = tokio::task::spawn_blocking(move || decode(assets, events, output));
        cx.spawn(async move |view, cx| {
            while let Ok(frame) = stream.recv().await {
                if view
                    .update(cx, |v, cx| {
                        if frame.epoch != v.epoch {
                            return;
                        }
                        if let Some(old) = v.frame.take() {
                            if frame.at < old.at
                                && let Some(track) = &v.audio
                            {
                                track.seek_ms(frame.at.as_millis() as u64)
                            }
                            cx.drop_image(old.image, None);
                        }
                        v.frame = Some(frame);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
            if !matches!(job.await, Ok(Ok(()))) {
                let _ = view.update(cx, |v, cx| {
                    v.failed = true;
                    cx.notify()
                });
            }
        })
        .detach();
        cx.on_release(|s, cx| {
            if let Some(frame) = s.frame.take() {
                cx.drop_image(frame.image, None)
            }
        })
        .detach();
        cx.observe_window_activation(w, |s, w, cx| {
            s.hidden = !w.is_window_active();
            s.update_playback(cx)
        })
        .detach();
        let paused = crate::capsule::reduced_motion();
        if paused {
            let _ = control.send(Playback::Pause(true));
        }
        Self {
            key,
            expanded: false,
            platform,
            control,
            frame: None,
            audio: None,
            paused,
            hidden: false,
            failed: false,
            epoch: 0,
        }
    }
    fn update_playback(&mut self, cx: &mut Context<Self>) {
        let paused = self.paused || self.hidden;
        let _ = self.control.send(Playback::Pause(paused));
        if let Some(audio) = &self.audio {
            audio.pause(paused)
        }
        cx.notify()
    }
    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        self.update_playback(cx)
    }
    fn seek(&mut self, fraction: f32, cx: &mut Context<Self>) {
        self.epoch += 1;
        let _ = self.control.send(Playback::Seek(fraction, self.epoch));
        if let Some(audio) = &self.audio
            && let Some(frame) = &self.frame
        {
            audio.seek_ms((frame.total.as_millis() as f32 * fraction) as u64)
        }
        cx.notify();
    }
    fn stop_audio(&mut self) {
        if let Some(track) = self.audio.take() {
            track.stop()
        }
    }
    fn toggle_sound(&mut self, cx: &mut Context<Self>) {
        if self.audio.is_some() {
            self.stop_audio();
            cx.notify();
            return;
        }
        let bytes = Assets::get(self.key).sound;
        let Some(frame) = self.frame.as_ref() else {
            return;
        };
        let start = frame.at.as_millis() as u64;
        let state = Arc::new(Transport::default());
        state.seek_ms(start);
        state.pause(self.paused || self.hidden);
        self.audio = Some(state.clone());
        let platform = self.platform.clone();
        let audio = state.clone();
        let job = tokio::task::spawn_blocking(move || -> Result<()> {
            let mut wav = tempfile::Builder::new().suffix(".wav").tempfile()?;
            std::io::copy(&mut flate2::read::GzDecoder::new(bytes), &mut wav)?;
            let file = wav.into_temp_path();
            while !audio.stopped.load(Ordering::Acquire) && !audio.failed.load(Ordering::Acquire) {
                platform.play(file.to_path_buf(), audio.clone())?;
            }
            Ok(())
        });
        cx.spawn(async move |view, cx| {
            let _ = job.await;
            let _ = view.update(cx, |s, cx| {
                if s.audio.as_ref().is_some_and(|a| Arc::ptr_eq(a, &state)) {
                    s.stop_audio();
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
}

pub(super) struct Expanded(pub Point<Pixels>);
impl EventEmitter<Expanded> for Video {}
impl Render for Video {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (now, total) = self
            .frame
            .as_ref()
            .map(|v| (v.at.as_secs_f32(), v.total.as_secs_f32()))
            .unwrap_or((0., 1.));
        let progress = (now / total.max(0.001)).clamp(0., 1.);
        let rect = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let save = rect.clone();
        let p = Palette::new(true);
        let radius = radius::xl();
        let ctrl_btn = |id: &'static str, glyph: &'static str, size: f32| {
            row()
                .id(id)
                .size(dp(26.))
                .rounded_full()
                .justify_center()
                .cursor_pointer()
                .hover(|d| d.bg(white().opacity(0.16)))
                .active(|d| d.bg(white().opacity(0.24)))
                .child(icon(glyph, size, white().opacity(0.94)))
        };
        let toggle = ctrl_btn("playback", if self.paused { "play" } else { "pause" }, 14.)
            .on_press(cx.listener(|s, _, _, cx| s.toggle(cx)));
        let stamp = |n: f32| format!("{}:{:02}", (n as u32) / 60, (n as u32) % 60);
        let seek = row()
            .id("seek")
            .flex_1()
            .min_w_0()
            .h(dp(26.))
            .cursor_pointer()
            .relative()
            .child(
                div()
                    .w_full()
                    .rounded_full()
                    .h(dp(4.))
                    .bg(white().opacity(0.24))
                    .child(
                        div()
                            .rounded_full()
                            .bg(white().opacity(0.95))
                            .h_full()
                            .w(relative(progress)),
                    ),
            )
            .child(
                canvas(move |bounds, _, _| save.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            )
            .on_press(cx.listener(move |s, e: &ClickEvent, _, cx| {
                let bounds = rect.get();
                s.seek(
                    ((e.position().x - bounds.left()) / bounds.size.width.max(px(1.)))
                        .clamp(0., 1.),
                    cx,
                )
            }));
        let sound = ctrl_btn(
            "sound",
            if self.audio.is_some() {
                "volume"
            } else {
                "silent"
            },
            14.5,
        )
        .on_press(cx.listener(|s, _, _, cx| s.toggle_sound(cx)));
        let expand = ctrl_btn(
            "expand",
            if self.expanded { "collapse" } else { "expand" },
            14.,
        )
        .on_press(cx.listener(|s, ev: &ClickEvent, _, cx| {
            s.expanded = !s.expanded;
            cx.emit(Expanded(ev.position()));
            cx.notify()
        }));
        let controls = row()
            .absolute()
            .bottom(dp(8.))
            .left(dp(8.))
            .right(dp(8.))
            .px(dp(8.))
            .h(dp(36.))
            .gap(dp(8.))
            .rounded(radius::inner(radius::XL, 8.))
            .bg(Hsla::from(rgb(0x141418)).opacity(0.76))
            .border_1()
            .border_color(white().opacity(0.14))
            .shadow(vec![BoxShadow {
                color: black().opacity(0.28),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(-2.),
            }])
            .opacity(if self.paused { 0.98 } else { 0.88 })
            .group_hover("guide-video", |s| s.opacity(1.0))
            .child(toggle)
            .child(
                p.numeric(
                    format!("{} / {}", stamp(now), stamp(total)),
                    11.,
                    white().opacity(0.88),
                )
                .min_w(dp(68.))
                .justify_center()
                .flex_shrink_0(),
            )
            .child(seek)
            .child(sound)
            .child(expand);
        row()
            .group("guide-video")
            .relative()
            .size_full()
            .justify_center()
            .rounded(radius)
            .overflow_hidden()
            .bg(rgb(0x16161a))
            .border_1()
            .border_color(black().opacity(0.12))
            .shadow(vec![BoxShadow {
                color: black().opacity(0.12),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(-6.),
            }])
            .child(
                row()
                    .id("screen")
                    .size_full()
                    .rounded(radius)
                    .overflow_hidden()
                    .cursor_pointer()
                    .justify_center()
                    .when_some(self.frame.as_ref(), |d, frame| {
                        d.child(
                            img(frame.image.clone())
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .rounded(radius),
                        )
                    })
                    .when(self.frame.is_none() && !self.failed, |d| {
                        if crate::capsule::reduced_motion() {
                            d.child(icon("refresh", 18., white().opacity(0.75)))
                        } else {
                            d.child(gpui_component::spinner::Spinner::new())
                        }
                    })
                    .when(self.failed, |d| {
                        let lang = crate::locale::Language::new("system");
                        let dark_p = Palette::new(true);
                        d.px(dp(16.)).child(
                            EmptyState::new(
                                "guide-video-failed",
                                EmptySize::Card,
                                EmptyKind::Failed,
                                dark_p,
                                lang.t("emptyStates.failed.videoTitle"),
                            )
                            .icon("video-off")
                            .primary(
                                EmptyAction::new(
                                    "retry-guide-video",
                                    lang.t("emptyStates.tryAgain"),
                                    cx.listener(|s, _, _, cx| s.retry(cx)),
                                )
                                .retry(false),
                            ),
                        )
                    })
                    .when(self.paused && self.frame.is_some(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(dp(48.))
                                        .rounded_full()
                                        .bg(Hsla::from(rgb(0x141418)).opacity(0.72))
                                        .border_1()
                                        .border_color(white().opacity(0.22))
                                        .shadow_md()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icon("play", 20., white())),
                                ),
                        )
                    })
                    .when(!self.failed, |d| {
                        d.on_press(cx.listener(|s, _, _, cx| s.toggle(cx)))
                    }),
            )
            .when(!self.failed, |d| d.child(controls))
    }
}
