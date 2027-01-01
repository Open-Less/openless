//! Manage manual speech activities and WebSocket lifetimes independently of Stop.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep_until, timeout, Instant};
use tokio_tungstenite::tungstenite::{protocol::frame::coding::CloseCode, Message};

use super::activity::{frame_duration, Audio, MAX_ACTIVITY};
use super::{
    protocol, transport, Command, GeminiLiveConfig, RawTranscript, CHUNK_BYTES, CONNECT_TIMEOUT,
    FINISH_TIMEOUT, WRITE_TIMEOUT,
};
use crate::asr::{
    gemini::TranscriptionMode, pcm::pcm_duration_ms_from_bytes, qwen_realtime::join_segments,
};
use crate::ports::{TextStreamChunk, TextStreamSink};

const TRANSCRIPT_QUIET_PERIOD: Duration = Duration::from_millis(500);
// Leave room for the next activity and its drain before the usual goAway warning.
const SESSION_BUDGET: Duration = Duration::from_secs(540);

/// Wait for setupComplete before starting the manually delimited activity.
pub(super) async fn connect(config: &GeminiLiveConfig) -> Result<transport::Socket> {
    let mut socket = transport::connect(config).await?;
    send(&mut socket, protocol::setup(config)).await?;
    loop {
        let message = socket
            .next()
            .await
            .context("Gemini Live disconnected during setup")?
            .map_err(|_| anyhow::anyhow!("Gemini Live setup receive failed"))?;
        if let Some(value) = protocol::decode(message)? {
            if value.get("setupComplete").is_some() {
                break;
            }
        }
    }
    send(&mut socket, protocol::activity(true)).await?;
    Ok(socket)
}

pub(super) async fn run(
    mut socket: transport::Socket,
    config: GeminiLiveConfig,
    commands: mpsc::Receiver<Command>,
    mut cancelled: watch::Receiver<Option<&'static str>>,
    partials: Arc<dyn TextStreamSink>,
    confirmed: Arc<Mutex<String>>,
) -> Result<RawTranscript> {
    let cancellation = async {
        loop {
            if let Some(reason) = *cancelled.borrow_and_update() {
                break reason;
            }
            if cancelled.changed().await.is_err() {
                break "Gemini Live session dropped";
            }
        }
    };
    let mut input = Input {
        commands,
        pending: VecDeque::new(),
        duration_ms: None,
        retry_bytes: 0,
    };
    let mut text = RecordingText {
        mode: config.mode,
        partials,
        confirmed,
        prefix: String::new(),
        completed: String::new(),
    };
    let result = tokio::select! {
        biased;
        reason = cancellation => Err(anyhow::anyhow!(reason)),
        result = transcribe(&mut socket, &config, &mut input, &mut text) => result,
    };
    close(&mut socket).await;
    result
}

/// Replay goes ahead of queued microphone frames, even when Stop was already read.
struct Input {
    commands: mpsc::Receiver<Command>,
    pending: VecDeque<Vec<u8>>,
    duration_ms: Option<u64>,
    retry_bytes: usize,
}

impl Input {
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(frame) = self.pending.pop_front() {
            return Ok(Some(frame));
        }
        if self.duration_ms.is_some() {
            return Ok(None);
        }
        match self.commands.recv().await {
            Some(Command::Audio(frame)) => Ok(Some(frame)),
            Some(Command::Finish { duration_ms }) => {
                self.duration_ms = Some(duration_ms);
                Ok(None)
            }
            None => bail!("Gemini Live audio source closed before finalization"),
        }
    }

    fn prepend(&mut self, pcm: &[u8]) {
        for frame in pcm.chunks(CHUNK_BYTES).rev() {
            self.pending.push_front(frame.to_vec());
        }
    }
}

struct RecordingText {
    mode: TranscriptionMode,
    partials: Arc<dyn TextStreamSink>,
    confirmed: Arc<Mutex<String>>,
    // Smart finals revise this connection's entire text. Earlier sockets are immutable.
    prefix: String,
    completed: String,
}

impl RecordingText {
    fn snapshot(&self, turn: String, has_final: bool) -> String {
        let base = if matches!(self.mode, TranscriptionMode::Smart) && has_final {
            &self.prefix
        } else {
            &self.completed
        };
        join_segments(&[base.clone(), turn])
    }

    /// Show full recording snapshots. During replay the previous snapshot stays
    /// visible until all replacement activities are confirmed.
    fn observe(
        &self,
        transcript: &mut protocol::Transcript,
        value: &Value,
        retrying: bool,
    ) -> Result<bool> {
        let content = &value["serverContent"];
        let final_frame = content["inputTranscription"]["text"].is_string();
        let changed = final_frame || content["interimInputTranscription"]["text"].is_string();
        let preview = transcript.update(value);
        if changed && !retrying {
            let confirmed = transcript.final_text();
            let has_final = !confirmed.is_empty();
            if final_frame && has_final {
                *self.confirmed.lock() = self.snapshot(confirmed, true);
            }
            if let Some(preview) = preview {
                self.publish(self.snapshot(preview, has_final))?;
            }
        }
        Ok(changed)
    }

    fn publish(&self, text: String) -> Result<()> {
        self.partials
            .publish(TextStreamChunk { text, offset: 0 })
            .map_err(|_| anyhow::anyhow!("Gemini Live preview delivery failed"))
    }
}

async fn transcribe(
    socket: &mut transport::Socket,
    config: &GeminiLiveConfig,
    input: &mut Input,
    text: &mut RecordingText,
) -> Result<RawTranscript> {
    let mut opened = Instant::now();
    let mut stream_bytes = 0;
    loop {
        let retrying = input.retry_bytes > 0;
        let mut turn = Activity::new(stream_bytes);
        turn.stream(socket, input, text).await?;
        let sent = turn.audio.pcm.len();
        stream_bytes = turn.start + sent;

        if turn.accept_or_replay(input)? {
            let final_text = turn.transcript.final_text();
            if retrying && final_text.is_empty() && !turn.audio.is_quiet() {
                bail!("Gemini Live returned no text for the replayed speech");
            }
            if !final_text.is_empty() {
                text.completed = text.snapshot(final_text, true);
            }
            if retrying {
                input.retry_bytes -= sent;
                if input.retry_bytes == 0 {
                    *text.confirmed.lock() = text.completed.clone();
                    text.publish(text.completed.clone())?;
                }
            }
        }

        // An exact split at Stop must never open an empty activity.
        let Some(next) = input.next().await? else {
            return Ok(RawTranscript {
                text: std::mem::take(&mut text.completed),
                duration_ms: input
                    .duration_ms
                    .context("missing Gemini Live recording duration")?,
            });
        };
        input.pending.push_front(next);
        if turn.renew || opened.elapsed() + MAX_ACTIVITY + FINISH_TIMEOUT >= SESSION_BUDGET {
            close(socket).await;
            *socket = timeout(CONNECT_TIMEOUT, connect(config))
                .await
                .context("Gemini Live setup timed out")??;
            text.prefix = text.completed.clone();
            stream_bytes = 0;
            opened = Instant::now();
        } else {
            send(socket, protocol::activity(true)).await?;
        }
    }
}

/// State is discarded at each boundary, including late-final and completion flags.
struct Activity {
    start: usize,
    audio: Audio,
    transcript: protocol::Transcript,
    early_end: bool,
    covered: Option<usize>,
    renew: bool,
}

impl Activity {
    fn new(start: usize) -> Self {
        Self {
            start,
            audio: Audio::default(),
            transcript: protocol::Transcript::default(),
            early_end: false,
            covered: None,
            renew: false,
        }
    }

    /// Keep a cleanly covered prefix or retry the entire affected activity once.
    fn accept_or_replay(&mut self, input: &mut Input) -> Result<bool> {
        if !self.early_end {
            return Ok(true);
        }
        if input.retry_bytes > 0 || self.audio.pcm.is_empty() {
            bail!("Gemini Live ended before all audio was transcribed");
        }
        if let Some(cut) = self.audio.safe_cut(self.covered) {
            input.prepend(&self.audio.pcm[cut..]);
            return Ok(true);
        }
        self.renew = true;
        input.retry_bytes = self.audio.pcm.len();
        input.prepend(&self.audio.pcm);
        Ok(false)
    }

    /// Convert the server's stream position to a byte index in this activity.
    /// A duplicate end from a preceding activity must not close the new one.
    fn observe_boundary(&mut self, value: &Value, draining: bool) -> bool {
        let kind = &value["voiceActivity"]["type"];
        if kind == "ACTIVITY_START" {
            if let Some(offset) = protocol::audio_offset(value) {
                self.start = offset;
            }
        } else if kind == "ACTIVITY_END" && !self.early_end {
            let offset = protocol::audio_offset(value);
            if self.start > 0 && offset.is_some_and(|end| end <= self.start) {
                return false;
            }
            self.covered = offset.and_then(|end| end.checked_sub(self.start));
            // A cut can race the client's end request. Allow sub-millisecond
            // rounding of the final PCM sample only for a requested end.
            self.early_end = !draining
                || self.covered.is_some_and(|end| {
                    pcm_duration_ms_from_bytes(self.audio.pcm.len().saturating_sub(end) as u64) > 0
                });
        }
        true
    }

    async fn stream(
        &mut self,
        socket: &mut transport::Socket,
        input: &mut Input,
        text: &RecordingText,
    ) -> Result<()> {
        let retrying = input.retry_bytes > 0;
        let mut next_frame = Instant::now();
        let mut deadline = next_frame + MAX_ACTIVITY;
        let mut draining = false;
        let mut quiet_deadline = None;
        let mut silence = true;
        loop {
            tokio::select! {
                biased;
                _ = sleep_until(deadline) => {
                    if draining {
                        if self.early_end || self.renew {
                            // The provider left no time for a final. No offset is safe.
                            self.early_end = true;
                            self.covered = None;
                            return Ok(());
                        }
                        bail!("Gemini Live transcription timed out before final text arrived");
                    }
                    send(socket, protocol::activity(false)).await?;
                    draining = true;
                    deadline = Instant::now() + FINISH_TIMEOUT;
                }
                message = socket.next() => {
                    if (self.renew || self.early_end) && matches!(message, None | Some(Err(_) | Ok(Message::Close(_))))
                        && !self.transcript.can_finish(silence)
                    {
                        self.early_end = true;
                        self.covered = None;
                        return Ok(());
                    }
                    let message = message.context("Gemini Live disconnected before finalization")?
                        .map_err(|_| anyhow::anyhow!("Gemini Live receive failed"))?;
                    if let Message::Close(frame) = &message {
                        if frame.as_ref().is_none_or(|frame| frame.code == CloseCode::Normal)
                            && draining && self.transcript.can_finish(silence)
                        {
                            self.renew = true;
                            return Ok(());
                        }
                    }
                    let Some(value) = protocol::decode(message)? else {
                        timeout(WRITE_TIMEOUT, socket.flush()).await
                            .context("Gemini Live write timed out")?
                            .map_err(|_| anyhow::anyhow!("Gemini Live write failed"))?;
                        continue;
                    };
                    if !self.observe_boundary(&value, draining) {
                        continue;
                    }
                    if self.early_end && !draining {
                        draining = true;
                        deadline = Instant::now() + FINISH_TIMEOUT;
                    }
                    if let Some(left) = protocol::time_left(&value) {
                        self.renew = true;
                        let expires = Instant::now() + left.min(FINISH_TIMEOUT);
                        if !draining {
                            send(socket, protocol::activity(false)).await?;
                            draining = true;
                            deadline = expires;
                        } else {
                            deadline = deadline.min(expires);
                        }
                    }

                    let changed = text.observe(&mut self.transcript, &value, retrying)?;
                    if draining {
                        if !self.transcript.can_finish(silence) {
                            quiet_deadline = None;
                        } else if quiet_deadline.is_none() || changed {
                            quiet_deadline = Some(Instant::now() + TRANSCRIPT_QUIET_PERIOD);
                        }
                    }
                }
                _ = sleep_until(quiet_deadline.unwrap_or(deadline)), if quiet_deadline.is_some() => {
                    return Ok(());
                }
                frame = async {
                    sleep_until(next_frame).await;
                    input.next().await
                }, if !draining => {
                    if let Some(pcm) = frame? {
                        // Pace both live backlog and buffered History at the original sample rate.
                        // Do not accumulate timer rounding or burst after a long stall.
                        let now = Instant::now();
                        let span = frame_duration(pcm.len());
                        if now.saturating_duration_since(next_frame) > span {
                            next_frame = now;
                        }
                        next_frame += span;
                        send(socket, protocol::audio(&pcm)).await?;
                        silence &= pcm.iter().all(|byte| *byte == 0);
                        let rotate = self.audio.push(&pcm, retrying);
                        if !rotate && self.audio.pcm.len() != input.retry_bytes {
                            continue;
                        }
                    }
                    send(socket, protocol::activity(false)).await?;
                    draining = true;
                    deadline = Instant::now() + FINISH_TIMEOUT;
                }
            }
        }
    }
}

async fn close(socket: &mut transport::Socket) {
    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
}

async fn send(socket: &mut transport::Socket, message: Message) -> Result<()> {
    timeout(WRITE_TIMEOUT, socket.send(message))
        .await
        .context("Gemini Live write timed out")?
        .map_err(|_| anyhow::anyhow!("Gemini Live write failed"))
}
