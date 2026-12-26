use anyhow::{ensure, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_queue::ArrayQueue;
use openless_application::playback::{PlaybackSource, Transport};
use std::{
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

pub fn play(source: PlaybackSource, state: Arc<Transport>) -> Result<()> {
    state.attach();
    match source {
        PlaybackSource::Recording(path) => play_wav(hound::WavReader::open(path)?, state),
        PlaybackSource::Tutorial(bytes) => {
            play_wav(hound::WavReader::new(std::io::Cursor::new(bytes))?, state)
        }
    }
}

fn play_wav(
    mut reader: hound::WavReader<impl std::io::Read + std::io::Seek>,
    state: Arc<Transport>,
) -> Result<()> {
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
    let host = cpal::default_host();
    let device = host.default_output_device().context("No output device")?;
    let device = crate::session_device(device)?;
    let output = device.default_output_config()?;
    let format = output.sample_format();
    let config: cpal::StreamConfig = output.into();
    let rate = config.sample_rate;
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
    let error = move |error| {
        if !crate::stream_has_failed(&error) {
            return;
        }
        failed.failed.store(true, Ordering::Release);
        failed.wake();
    };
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
        cpal::SampleFormat::F64 => stream!(f64, f64::from),
        cpal::SampleFormat::I32 => stream!(i32, <i32 as cpal::Sample>::from_sample),
        cpal::SampleFormat::I24 => stream!(cpal::I24, <cpal::I24 as cpal::Sample>::from_sample),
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
