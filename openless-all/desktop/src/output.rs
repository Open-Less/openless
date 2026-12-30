use anyhow::{ensure, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_queue::ArrayQueue;
use openless_ui::Transport;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

const FRAMES: usize = 1024;
struct Block {
    samples: [f32; FRAMES],
    generation: u64,
    used: usize,
    start: u64,
}
struct Ring {
    queue: ArrayQueue<Block>,
    state: Arc<Transport>,
    generation: AtomicU64,
    eof: AtomicBool,
    drained: AtomicBool,
    rate: u32,
    channels: usize,
}

struct Consumer {
    ring: Arc<Ring>,
    block: Option<Block>,
    offset: usize,
}
impl Consumer {
    fn read<T: Copy>(&mut self, out: &mut [T], convert: fn(f32) -> T) {
        out.fill(convert(0.));
        let ring = &self.ring;
        if ring.state.stopped.load(Ordering::Acquire) || ring.state.paused.load(Ordering::Acquire) {
            return;
        }
        let generation = ring.generation.load(Ordering::Acquire);
        let mut written = 0;
        let frames = out.len() / ring.channels;
        while written < frames {
            if !self
                .block
                .as_ref()
                .is_some_and(|b| b.generation == generation && self.offset < b.used)
            {
                self.block = None;
                while let Some(b) = ring.queue.pop() {
                    if b.generation == generation {
                        self.block = Some(b);
                        break;
                    }
                }
                self.offset = 0;
            }
            let Some(b) = self.block.as_ref() else {
                if ring.eof.load(Ordering::Acquire) && ring.queue.is_empty() {
                    ring.drained.store(true, Ordering::Release);
                }
                break;
            };
            let n = (b.used - self.offset).min(frames - written);
            for i in 0..n {
                let pos = (written + i) * ring.channels;
                out[pos..pos + ring.channels].fill(convert(b.samples[self.offset + i]));
            }
            self.offset += n;
            written += n;
            ring.state.position.store(
                (b.start + self.offset as u64) * 1000 / ring.rate as u64,
                Ordering::Relaxed,
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn output_event(state: &Transport, error: cpal::Error) {
    // PipeWire reports automatic reroutes and recovered underruns on the error channel.
    if matches!(error.kind(), cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::Xrun) {
        return;
    }
    state.failed.store(true, Ordering::Release);
    state.wake();
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn playback_survives_reroute_and_underrun_but_not_disconnect() {
    let state = Transport::default();
    output_event(&state, cpal::ErrorKind::DeviceChanged.into());
    output_event(&state, cpal::ErrorKind::Xrun.into());
    assert!(!state.failed.load(Ordering::Acquire));
    output_event(&state, cpal::ErrorKind::DeviceNotAvailable.into());
    assert!(state.failed.load(Ordering::Acquire));
}

pub fn play(path: PathBuf, state: Arc<Transport>) -> Result<()> {
    #[cfg(not(target_os = "linux"))]
    let _lease = crate::persistence::acquire_recording_archive_lease(&path);
    state.attach();
    let mut reader = hound::WavReader::open(&path)?;
    let spec = reader.spec();
    ensure!(
        spec.channels == 1
            && spec.bits_per_sample == 16
            && spec.sample_rate == 16000
            && reader.duration() > 0,
        "Expected a 16 kHz mono PCM recording"
    );
    let total = reader.duration() as u64;
    state
        .duration
        .store(total * 1000 / 16000, Ordering::Release);
    let device = cpal::default_host()
        .default_output_device()
        .context("No output device")?;
    let output = device.default_output_config()?;
    let format = output.sample_format();
    let config: cpal::StreamConfig = output.into();
    #[cfg(target_os = "linux")]
    let rate = config.sample_rate;
    #[cfg(not(target_os = "linux"))]
    let rate = config.sample_rate.0;
    let ring = Arc::new(Ring {
        queue: ArrayQueue::new(16),
        state: state.clone(),
        generation: AtomicU64::new(1),
        eof: AtomicBool::new(false),
        drained: AtomicBool::new(false),
        rate,
        channels: usize::from(config.channels),
    });
    let mut consumer = Consumer {
        ring: ring.clone(),
        block: None,
        offset: 0,
    };
    let failed = state.clone();
    #[cfg(target_os = "linux")]
    let error = move |event| output_event(&failed, event);
    #[cfg(not(target_os = "linux"))]
    let error = move |_| {
        failed.failed.store(true, Ordering::Release);
        failed.wake();
    };
    #[cfg(not(target_os = "linux"))]
    let config = &config;
    macro_rules! stream {
        ($ty:ty,$convert:expr) => {
            device.build_output_stream(
                config,
                move |out: &mut [$ty], _| consumer.read(out, $convert),
                error,
                None,
            )?
        };
    }
    let stream = match format {
        cpal::SampleFormat::F32 => stream!(f32, |f| f),
        cpal::SampleFormat::I16 => stream!(i16, |f| (f * 32768.) as i16),
        cpal::SampleFormat::U16 => stream!(u16, |f| (f * 32768. + 32768.) as u16),
        _ => anyhow::bail!("Unsupported audio output format"),
    };
    let mut generation = 1;
    let mut input = 0;
    let mut position = 0;
    let mut playing = false;
    let mut prev = reader
        .samples::<i16>()
        .next()
        .context("Empty recording")?? as f32;
    let mut next = reader
        .samples::<i16>()
        .next()
        .transpose()?
        .map_or(prev, f32::from);
    let rate = u64::from(rate);
    while !state.stopped.load(Ordering::Acquire) {
        ensure!(
            !state.failed.load(Ordering::Acquire),
            "Audio output disconnected"
        );
        if let Some(ms) = state.take_seek_ms() {
            ring.eof.store(false, Ordering::Release);
            ring.drained.store(false, Ordering::Release);
            generation += 1;
            ring.generation.store(generation, Ordering::Release);
            input = ms.saturating_mul(16).min(total - 1);
            reader.seek(input as u32)?;
            prev = reader
                .samples::<i16>()
                .next()
                .context("Position outside recording")?? as f32;
            next = reader
                .samples::<i16>()
                .next()
                .transpose()?
                .map_or(prev, f32::from);
            position = (input * rate).div_ceil(16000);
            state.position.store(input / 16, Ordering::Release);
            while ring.queue.pop().is_some() {}
        }
        if state.paused.load(Ordering::Acquire) {
            if playing && stream.pause().is_ok() {
                playing = false
            }
            std::thread::park_timeout(Duration::from_secs(1));
            continue;
        }
        if !playing && (ring.queue.len() >= 3 || ring.eof.load(Ordering::Acquire)) {
            stream.play()?;
            playing = true
        }
        if ring.drained.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(60));
            break;
        }
        if ring.queue.is_full() || ring.eof.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(12));
            continue;
        }
        let mut block = Block {
            start: position,
            samples: [0.; FRAMES],
            generation,
            used: 0,
        };
        let mut samples = reader.samples::<i16>();
        for dst in block.samples.iter_mut() {
            let target = position * 16000 / rate;
            if target >= total {
                break;
            }
            while input < target {
                prev = next;
                next = samples.next().transpose()?.map_or(prev, f32::from);
                input += 1;
            }
            let f = (position * 16000 % rate) as f32 / rate as f32;
            *dst = (prev + (next - prev) * f) / 32768.;
            position += 1;
            block.used += 1;
        }
        let end = block.used < FRAMES;
        if block.used > 0 {
            let _ = ring.queue.push(block);
        }
        if end {
            ring.eof.store(true, Ordering::Release);
        }
    }
    Ok(())
}
