//! Manage manual speech activities and WebSocket lifetimes independently of Stop.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures_util::{stream, SinkExt, Stream, StreamExt};
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep_until, timeout, Instant};
use tokio_tungstenite::tungstenite::{protocol::frame::coding::CloseCode, Message};

use super::activity::{duration, Audio, Limits};
use super::{
    protocol, transport, GeminiLiveConfig, CHUNK_BYTES, CONNECT_TIMEOUT, FINISH_TIMEOUT,
    WRITE_TIMEOUT,
};
use crate::asr::{gemini::TranscriptionMode, qwen_realtime::join_segments};
use crate::ports::{TextStreamChunk, TextStreamSink};

const TRANSCRIPT_QUIET_PERIOD: Duration = Duration::from_millis(500);
// Allow a small timestamp discrepancy on a requested end, never on a forced end.
const END_TOLERANCE: Duration = Duration::from_millis(20);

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
    audio: mpsc::Receiver<Vec<u8>>,
    mut cancelled: watch::Receiver<Option<&'static str>>,
    partials: Arc<dyn TextStreamSink>,
    confirmed: Arc<Mutex<String>>,
    limits: Limits,
) -> Result<String> {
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
        result = transcribe(&mut socket, &config, audio, &mut text, limits) => result,
    };
    close(&mut socket).await;
    result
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
    /// visible until the replacement is confirmed.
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
                let snapshot = self.snapshot(confirmed, true);
                // A fragmented Smart revision can initially cover less than
                // the last completed activity. Commit the full revision at end.
                if snapshot.len() >= self.completed.len() {
                    *self.confirmed.lock() = snapshot;
                }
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
    mut audio: mpsc::Receiver<Vec<u8>>,
    text: &mut RecordingText,
    limits: Limits,
) -> Result<String> {
    let mut frames = stream::poll_fn(|cx| audio.poll_recv(cx)).peekable();
    let mut opened = Instant::now();
    let mut position = Duration::ZERO;
    let mut replay: Option<Vec<u8>> = None;
    loop {
        let mut turn = Activity::default();
        let retrying = replay.is_some();
        if let Some(pcm) = replay.take() {
            // Replay one entire activity on a fresh socket. The microphone queue
            // stays untouched, including a Stop received during reconnection.
            let mut retry = stream::iter(pcm.chunks(CHUNK_BYTES).map(<[u8]>::to_vec));
            turn.stream(socket, &mut retry, text, limits, position, true)
                .await?;
            if turn.interrupted || turn.audio.pcm.len() != pcm.len() {
                bail!("Gemini Live ended before all audio was transcribed");
            }
            if turn.transcript.final_text().is_empty() && !turn.audio.is_quiet() {
                bail!("Gemini Live returned no text for the replayed speech");
            }
        } else {
            turn.stream(socket, &mut frames, text, limits, position, false)
                .await?;
        }

        if turn.interrupted {
            if turn.audio.pcm.is_empty() {
                bail!("Gemini Live ended before receiving audio");
            }
            replay = Some(turn.audio.pcm);
        } else {
            let final_text = turn.transcript.final_text();
            if !final_text.is_empty() {
                text.completed = text.snapshot(final_text, true);
            }
            *text.confirmed.lock() = text.completed.clone();
            if retrying {
                text.publish(text.completed.clone())?;
            }
            // Stop at an exact boundary must not start another empty turn.
            if Pin::new(&mut frames).peek().await.is_none() {
                return Ok(std::mem::take(&mut text.completed));
            }
            position += duration(turn.audio.pcm.len());
        }

        if replay.is_some() || turn.renew || limits.renew_after(opened.elapsed()) {
            close(socket).await;
            *socket = timeout(CONNECT_TIMEOUT, connect(config))
                .await
                .context("Gemini Live setup timed out")??;
            text.prefix = text.completed.clone();
            position = Duration::ZERO;
            opened = Instant::now();
        } else {
            send(socket, protocol::activity(true)).await?;
        }
    }
}

/// A fresh activity owns its completion markers and late-final window.
#[derive(Default)]
struct Activity {
    audio: Audio,
    transcript: protocol::Transcript,
    interrupted: bool,
    renew: bool,
}

impl Activity {
    fn ready(&self) -> bool {
        self.transcript.can_finish(self.audio.is_quiet())
    }

    async fn stream(
        &mut self,
        socket: &mut transport::Socket,
        frames: &mut (impl Stream<Item = Vec<u8>> + Unpin),
        text: &RecordingText,
        limits: Limits,
        start: Duration,
        retrying: bool,
    ) -> Result<()> {
        let mut next_frame = Instant::now();
        let mut deadline = next_frame + limits.maximum;
        let mut draining = false;
        let mut quiet_deadline = None;
        loop {
            tokio::select! {
                biased;
                _ = sleep_until(deadline) => {
                    if draining {
                        if self.interrupted || self.renew {
                            self.interrupted |= !self.ready();
                            return Ok(());
                        }
                        bail!("Gemini Live transcription timed out before final text arrived");
                    }
                }
                message = socket.next() => {
                    if (self.renew || self.interrupted) && !self.ready()
                        && matches!(message, None | Some(Err(_) | Ok(Message::Close(_)))) {
                        self.interrupted = true;
                        return Ok(());
                    }
                    let message = message.context("Gemini Live disconnected before finalization")?
                        .map_err(|_| anyhow::anyhow!("Gemini Live receive failed"))?;
                    if let Message::Close(frame) = &message {
                        // Only a prior goAway makes a policy close an expected expiry.
                        let expected = frame.as_ref().is_none_or(|frame| frame.code == CloseCode::Normal
                            || (self.renew && frame.code == CloseCode::Policy));
                        if expected && draining && self.ready() {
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
                    if value["voiceActivity"]["type"] == "ACTIVITY_END" {
                        // An unsolicited end or a significant gap when Stop races
                        // the server means the last speech may have been cut.
                        let end = protocol::audio_offset(&value);
                        if !draining && !start.is_zero() && end.is_some_and(|t| t <= start) {
                            continue;
                        }
                        let sent = start + duration(self.audio.pcm.len());
                        self.interrupted |= !draining || end.is_some_and(|t| sent.saturating_sub(t) > END_TOLERANCE);
                        if !draining {
                            draining = true;
                            deadline = Instant::now() + FINISH_TIMEOUT;
                        }
                    }
                    if let Some(left) = protocol::time_left(&value) {
                        self.renew = true;
                        let expires = Instant::now() + left.min(FINISH_TIMEOUT);
                        if !draining {
                            self.transcript.begin_finish();
                            if !left.is_zero() {
                                send(socket, protocol::activity(false)).await?;
                            }
                            draining = true;
                            deadline = expires;
                        } else {
                            deadline = deadline.min(expires);
                        }
                    }
                    let changed = text.observe(&mut self.transcript, &value, retrying)?;
                    if draining {
                        if !self.ready() {
                            quiet_deadline = None;
                        } else if quiet_deadline.is_none() || changed {
                            quiet_deadline = Some(Instant::now() + TRANSCRIPT_QUIET_PERIOD);
                        }
                    }
                    continue;
                }
                _ = sleep_until(quiet_deadline.unwrap_or(deadline)), if quiet_deadline.is_some() => {
                    return Ok(());
                }
                frame = async {
                    sleep_until(next_frame).await;
                    frames.next().await
                }, if !draining => {
                    if let Some(pcm) = frame {
                        // Keep buffered sends paced without accumulating timer drift.
                        let now = Instant::now();
                        let span = duration(pcm.len());
                        if now.saturating_duration_since(next_frame) > span {
                            next_frame = now;
                        }
                        next_frame += span;
                        send(socket, protocol::audio(&pcm)).await?;
                        if !self.audio.push(&pcm, limits) {
                            continue;
                        }
                    }
                }
            }
            self.transcript.begin_finish();
            send(socket, protocol::activity(false)).await?;
            draining = true;
            deadline = Instant::now() + FINISH_TIMEOUT;
        }
    }
}

async fn close(socket: &mut transport::Socket) {
    // Flush a queued peer-close acknowledgement before opening another socket.
    let _ = timeout(Duration::from_secs(1), SinkExt::close(socket)).await;
}

async fn send(socket: &mut transport::Socket, message: Message) -> Result<()> {
    timeout(WRITE_TIMEOUT, socket.send(message))
        .await
        .context("Gemini Live write timed out")?
        .map_err(|_| anyhow::anyhow!("Gemini Live write failed"))
}
