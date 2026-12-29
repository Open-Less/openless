//! Offline replay of a 16 kHz mono PCM WAV. No microphone access, upload or model download.
//! Usage: dictation_replay DATA_DIR SENSEVOICE_DIR WAV... [--step] [--show-transcript]
//! With --step, read one newline per WAV after model warm-up, and decode once.
use anyhow::{ensure, Context, Result};
use openless_core::{
    audio::decode_dictation_wav,
    external_audio::pcm_i16_le_rms,
    silence_auto_stop::{SilenceAutoStop, SilenceDecision, SPEECH_LEVEL_THRESHOLD},
    SherpaModelFamily,
};
use openless_sherpa_engine::native::OfflineRecognizer;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().context("missing data directory")?);
    let model = PathBuf::from(args.next().context("missing SenseVoice directory")?);
    let mut files: Vec<_> = args.collect();
    let show = files.last().is_some_and(|s| s == "--show-transcript");
    if show {
        files.pop();
    }
    let step = files.last().is_some_and(|s| s == "--step");
    if step {
        files.pop();
    }
    ensure!(!files.is_empty(), "missing WAV");
    let started = Instant::now();
    openless_sherpa_engine::load_installed(&root)?;
    let recognizer = OfflineRecognizer::create(SherpaModelFamily::SenseVoice, &model)?;
    eprintln!(
        "cold_load_ms={:.2}",
        started.elapsed().as_secs_f64() * 1000.
    );
    for (i, file) in files.iter().enumerate() {
        if step {
            use std::io::Write;
            println!("ready");
            std::io::stdout().flush()?;
            ensure!(
                std::io::stdin().read_line(&mut String::new())? != 0,
                "input closed"
            );
        }
        let bytes = std::fs::read(file)?;
        let start = Instant::now();
        let pcm = decode_dictation_wav(&bytes)?;
        let (frames, remainder) = pcm.as_chunks::<2>();
        ensure!(remainder.is_empty(), "incomplete 16-bit PCM sample");
        let samples = frames
            .iter()
            .map(|&bytes| f32::from(i16::from_le_bytes(bytes)) / 32768.)
            .collect::<Vec<_>>();
        let convert = start.elapsed();
        let vad = Instant::now();
        let mut detector = SilenceAutoStop::new(Duration::from_millis(600), vad);
        let mut last_voice = None;
        let mut endpoint = None;
        // Feed the same level units as the recorder, then pad the *detector*
        // only. Preserve the complete, unpadded waveform for the ASR run.
        for (frame, block) in pcm
            .chunks(320)
            .chain(std::iter::repeat_n(&[][..], 60))
            .enumerate()
        {
            let ms = (frame + 1) as u64 * 10;
            let level = if block.is_empty() {
                0.
            } else {
                pcm_i16_le_rms(block) * 4.
            };
            if level >= SPEECH_LEVEL_THRESHOLD {
                last_voice = Some(ms);
            }
            if detector.on_level(level, vad + Duration::from_millis(ms))
                == Some(SilenceDecision::Stop)
            {
                endpoint = Some(ms);
            }
        }
        let vad_cpu = vad.elapsed();
        let mut runs = Vec::new();
        let mut transcript = None;
        for _ in 0..if step { 1 } else { 5 } {
            let started = Instant::now();
            let stream = recognizer.create_stream()?;
            stream.accept_waveform(16_000, &samples);
            recognizer.decode(&stream);
            let result = stream.get_result().context("missing ASR result")?;
            runs.push(started.elapsed().as_secs_f64() * 1000.);
            ensure!(!result.text.trim().is_empty(), "empty transcript");
            ensure!(
                transcript.get_or_insert(result.text.clone()) == &result.text,
                "unstable ASR output"
            );
        }
        let first = runs[0];
        runs.sort_by(f64::total_cmp);
        println!(
            "{}",
            serde_json::json!({
                "sample": i, "audio_ms": samples.len() as f64 / 16., "convert_us": convert.as_micros(),
                "vad_us": vad_cpu.as_micros(), "last_active_frame_ms": last_voice, "first_stop_ms": endpoint,
                "asr_first_ms": first, "asr_p50_ms": runs[runs.len()/2], "asr_max_ms": runs[runs.len()-1],
                "transcript": if show { transcript } else { None }
            })
        );
    }
    Ok(())
}
