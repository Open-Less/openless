//! Native mobile recording mailbox. No web IPC. One bounded owner per opaque handle;
//! provider work is claimed once and runs outside the registry lock. Clocks are Core-owned.
use super::{Config, Evidence, PolishResult, PreeditLease, PreeditWrite, Presenter, SpeechSession};
use crate::{events::BackendEventKind, OpenLessBackend, SessionId, TranscriptAccumulator};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::Instant,
};

use crate::ime_speech as tx;

struct Owner {
    coordinator: tx::SpeechCoordinator,
    stamp: tx::Stamp,
    draft_only: bool,
    coordinator_settled: bool,
    timed_out: bool,
    cleanup: Vec<String>,
    sample_end: u64,
    pcm: std::collections::VecDeque<u8>,
    alignment: Option<crate::ports::TranscriptCoverage>,
    segments: Vec<std::ops::Range<u64>>,
    speech: SpeechSession,
    presenter: Presenter,
    backend_session: Option<SessionId>,
    accumulator: TranscriptAccumulator,
    sequence: u64,
    partial_revision: u64,
    started: Instant,
    last_advance: Instant,
    final_received: bool,
    final_source: Option<String>,
    claimed: bool,
    cancel_polish: Option<tokio::sync::oneshot::Sender<()>>,
    revoked: bool,
    suggestion: Option<String>,
    generation: u64,
    frame_sequence: u64,
    lease: Option<PreeditLease>,
    pending_write: Option<PreeditWrite>,
    nbest: Option<super::nbest::Nbest>,
    nbest_started: Instant,
    choice_revision: u64,
    provider_words: Option<(String, Vec<super::nbest::Word>)>,
}
impl Owner {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
    fn event(&mut self, event: tx::Event) {
        let actions = self.coordinator.reduce(self.stamp, self.now(), event);
        self.actions(actions);
    }
    fn actions(&mut self, actions: Vec<tx::Action>) {
        for action in actions {
            if matches!(action, tx::Action::CancelPolish) {
                self.cancel_polish.take();
            }
            if let tx::Action::TimedOut(stage) = action {
                self.timed_out = true;
                self.coordinator_settled = true;
                if stage == tx::Stage::Microphone {
                    self.revoked = true;
                }
            }
            if self.cleanup.len() < 32 {
                self.cleanup.push(format!("{action:?}"));
            }
        }
    }
    fn advance(&mut self) {
        let actions = self.coordinator.advance(self.now());
        self.actions(actions);
    }
    fn update(&mut self, text: &str) -> Result<(), String> {
        self.advance();
        if self.draft_only && (self.revoked || self.coordinator_settled) {
            return Err("terminal".into());
        }
        self.partial_revision += 1;
        if let Some(draft) = self
            .speech
            .partial(self.partial_revision, text)
            .map_err(|_| "partial")?
        {
            self.presenter.accept(&draft);
        }
        self.event(tx::Event::UnalignedHypothesis {
            text: self.speech.draft().text.clone(),
            final_result: false,
        });
        Ok(())
    }
    fn claim(&mut self) -> Result<String, String> {
        if !self.final_received || self.claimed {
            return Err("not_ready_or_claimed".into());
        }
        if let Some(draft) = self.speech.timeout(self.now()) {
            self.presenter.accept(&draft);
        }
        // A provider task queued beyond the UI deadline must not start a fresh network call.
        if self.speech.draft().settled {
            return Err("expired_or_empty".into());
        }
        if self.draft_only {
            self.advance();
            if self.coordinator_settled || self.revoked {
                return Err("expired_or_empty".into());
            }
            self.event(tx::Event::BeginPolish);
        }
        self.claimed = true;
        self.final_source.take().ok_or_else(|| "empty".into())
    }
    fn complete_coordinator_polish(&mut self, text: Option<&str>) {
        if !self.draft_only {
            return;
        }
        self.advance();
        if self.coordinator_settled || self.revoked {
            return;
        }
        if let Some(text) = text {
            self.event(tx::Event::PolishCompleted {
                base_revision: self.coordinator.revision(),
                text: text.into(),
            });
        } else {
            self.event(tx::Event::PolishEof);
        }
        self.coordinator_settled = true;
    }
    fn final_asr(&mut self, text: String) {
        if let Some(a) = self.alignment.take().filter(|a| {
            a.source == text
                && !a.ranges.is_empty()
                && a.ranges.len() <= 256
                && a.ranges
                    .iter()
                    .all(|r| r.start < r.end && r.end <= self.sample_end)
                && a.ranges.windows(2).all(|p| p[0].end <= p[1].start)
        }) {
            let revision = self.coordinator.revision();
            self.event(tx::Event::Hypothesis(tx::Hypothesis {
                source: tx::Source::Online,
                generation: self.stamp.online_generation,
                segment_revision: 1,
                base_revision: revision,
                coverage: a.ranges[0].start..a.ranges.last().unwrap().end,
                text: text.clone(),
                final_result: true,
            }));
            if self.coordinator.revision() != revision {
                self.segments = a.ranges;
                return;
            }
        }
        self.event(tx::Event::UnalignedHypothesis {
            text,
            final_result: true,
        });
    }
    fn audio_gaps(&self) -> Vec<std::ops::Range<u64>> {
        let mut gaps = Vec::new();
        let mut end = 0;
        for segment in &self.segments {
            if end < segment.start {
                gaps.push(end..segment.start);
            }
            end = segment.end;
        }
        if end < self.sample_end {
            gaps.push(end..self.sample_end);
        }
        gaps
    }
    fn nbest_text(&self) -> String {
        self.nbest
            .as_ref()
            .map(|n| n.text())
            .unwrap_or_else(|| self.presenter.shown().to_owned())
    }
    fn effective_settled(&self) -> bool {
        self.speech.draft().settled
            && !(self.lease.is_some() && self.nbest.as_ref().is_some_and(|n| n.active))
    }
    fn snapshot(&mut self) -> Value {
        self.advance();
        self.frame_sequence += 1;
        if self.draft_only {
            return json!({"ok":true,"revision":self.coordinator.revision().to_string(),
                "text":self.coordinator.text(),"target":self.coordinator.text(),"words":[],
                "settled":self.coordinator_settled,"final_received":self.final_received,
                "revoked":self.revoked,"suggestion":null,"generation":self.generation.to_string(),
                "frame":self.frame_sequence.to_string(),"writer":"draft_only","timed_out":self.timed_out,
                "coverage_known":!self.segments.is_empty(),"gaps":self.audio_gaps(),
                "coverage":self.segments,"source_generation":self.stamp.online_generation,
                "cleanup":std::mem::take(&mut self.cleanup)});
        }
        if let Some(draft) = self.speech.timeout(self.now()) {
            self.presenter.accept(&draft);
        }
        if self
            .nbest
            .as_ref()
            .is_some_and(|n| n.raw() != self.speech.draft().text || self.revoked)
        {
            self.nbest = None;
        }
        if self.nbest_started.elapsed().as_secs() >= 30 {
            if let Some(n) = &mut self.nbest {
                n.active = false;
            }
        }
        let draft = self.speech.draft();
        if self.last_advance.elapsed().as_millis() >= 24 {
            self.presenter.advance(draft.revision, 2);
            self.last_advance = Instant::now();
        }
        json!({"ok":true,"revision":(draft.revision + self.choice_revision).to_string(),"text":self.nbest_text(),
            "words":if draft.settled {self.nbest.as_ref().map(|n|n.words()).unwrap_or(&[])} else {&[]},
            "target":self.nbest.as_ref().map(|n|n.text()).unwrap_or_else(||draft.text.clone()),"settled":self.effective_settled(),"final_received":self.final_received,
            "revoked":self.revoked,"suggestion":self.suggestion,"generation":self.generation.to_string(),"frame":self.frame_sequence.to_string()})
    }
}
fn owners() -> &'static Mutex<BTreeMap<String, Owner>> {
    static OWNERS: OnceLock<Mutex<BTreeMap<String, Owner>>> = OnceLock::new();
    OWNERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}
/// Independent monotonic timer: no provider/network/poll event is needed to leave waiting.
/// This worker only reduces state, never performs editor writes or provider I/O under locks.
fn start_deadline_worker() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::Builder::new()
            .name("ime-speech-deadlines".into())
            .spawn(|| {
                let lock = Mutex::new(());
                let wake = std::sync::Condvar::new();
                loop {
                    let delay = {
                        let mut map = owners().lock().unwrap_or_else(|e| e.into_inner());
                        let mut delay = 100u64;
                        for o in map.values_mut().filter(|o| o.draft_only) {
                            o.advance();
                            for d in o.coordinator.deadlines() {
                                delay = delay.min(d.at_ms.saturating_sub(o.now()).max(1));
                            }
                        }
                        delay
                    };
                    let _ = wake.wait_timeout(
                        lock.lock().unwrap(),
                        std::time::Duration::from_millis(delay),
                    );
                }
            })
            .expect("speech deadline worker");
    });
}
fn fail(message: &str) -> Value {
    json!({"ok":false,"error":message})
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    enabled: bool,
    generation: u64,
    #[serde(default = "default_draft_only")]
    draft_only: bool,
    #[serde(default)]
    replacements: Vec<(String, String)>,
    #[serde(default)]
    postprocess: tx::postprocess::Options,
}
fn default_draft_only() -> bool {
    true
}
/// Called only by native JNI/C ABI recording owners. Renderer text is never write authority.
pub fn call(operation: &str, handle: &str, payload: &str) -> String {
    start_deadline_worker();
    if payload.len() > 32768 {
        return fail("limit").to_string();
    }
    let value = (|| -> Result<Value, String> {
        let mut map = owners().lock().map_err(|_| "lock")?;
        // Bound retention even if a killed native owner never gets a destroy callback.
        map.retain(|_, o| o.started.elapsed().as_secs() < 600);
        if operation == "speech_create" {
            let c: Create = serde_json::from_str(payload).map_err(|_| "config")?;
            // Legacy writer is retained for unit contract tests only. No production JSON flag
            // can enable it. New writer needs a separately reviewed HostEditor adapter.
            if (!c.draft_only && !cfg!(test)) || !c.enabled || c.generation == 0 || map.len() >= 16
            {
                return Err("disabled_or_busy".into());
            }
            let nonce = uuid::Uuid::new_v4();
            let id = nonce.to_string();
            let speech = SpeechSession::new(
                c.generation,
                Config {
                    enabled: true,
                    replacements: c.replacements,
                },
            )
            .map_err(|_| "config")?;
            let stamp = tx::Stamp {
                // Exact JSON-number round trips on both mobile JS bridges; combined nonce
                // domains remain independent of a reused editor generation.
                session: ((nonce.as_u128() as u64) & ((1u64 << 53) - 1)).max(1),
                capture_epoch: (((nonce.as_u128() >> 64) as u64) & ((1u64 << 53) - 1)).max(1),
                editor_epoch: c.generation,
                draft_token: ((nonce.as_u128() as u64) & ((1u64 << 53) - 1)).max(1),
                online_generation: 1,
                offline_generation: 1,
            };
            map.insert(
                id.clone(),
                Owner {
                    coordinator: tx::SpeechCoordinator::new(stamp, None, 0)
                        .with_sources(true, false)
                        .with_postprocess(c.postprocess),
                    stamp,
                    draft_only: c.draft_only,
                    coordinator_settled: false,
                    timed_out: false,
                    cleanup: Vec::new(),
                    sample_end: 0,
                    pcm: Default::default(),
                    alignment: None,
                    segments: Vec::new(),
                    speech,
                    presenter: Presenter::default(),
                    backend_session: None,
                    accumulator: TranscriptAccumulator::default(),
                    sequence: 0,
                    partial_revision: 0,
                    started: Instant::now(),
                    last_advance: Instant::now(),
                    final_received: false,
                    final_source: None,
                    claimed: false,
                    cancel_polish: None,
                    revoked: false,
                    suggestion: None,
                    generation: c.generation,
                    frame_sequence: 0,
                    lease: None,
                    pending_write: None,
                    nbest: None,
                    nbest_started: Instant::now(),
                    choice_revision: 0,
                    provider_words: None,
                },
            );
            return Ok(json!({"ok":true,"handle":id,"stamp":stamp,
                "writer":if c.draft_only {"draft_only"} else {"legacy_test_only"}}));
        }
        if operation == "speech_destroy" {
            map.remove(handle);
            return Ok(json!({"ok":true}));
        }
        let o = map.get_mut(handle).ok_or("destroyed")?;
        let args: Value = serde_json::from_str(payload).map_err(|_| "payload")?;
        // DraftOnly snapshots expose neither preedit writes nor legacy word alternatives.
        // Reject both command families before they can mutate the hidden legacy session.
        if o.draft_only
            && (operation.starts_with("speech_lease_") || operation.starts_with("speech_nbest_"))
        {
            return Err("draft_only".into());
        }
        match operation {
            "speech_stop" => {
                o.event(tx::Event::Stop);
            }
            "speech_event" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Frame {
                    stamp: tx::Stamp,
                    event: tx::Event,
                }
                let frame: Frame = serde_json::from_str(payload).map_err(|_| "speech_event")?;
                let actions = o.coordinator.reduce(frame.stamp, o.now(), frame.event);
                o.actions(actions);
            }
            "speech_bind" => {
                if o.backend_session.is_some() {
                    return Err("already_bound".into());
                }
                o.backend_session =
                    Some(serde_json::from_value(args["session"].clone()).map_err(|_| "session")?);
                o.event(tx::Event::CaptureStarted);
            }
            // Also used for non-streaming providers' final ASR fallback. Trusted native-only
            // callers must pass the raw stop result, never a second pipeline polish result.
            "speech_final" => {
                if !o.final_received {
                    // A failed/empty final ASR must not erase a useful on-screen partial.
                    if let Some(text) = args["text"].as_str().filter(|t| !t.is_empty()) {
                        let _ = o.update(text); // Invalid/over-budget final retains valid local draft.
                    }
                    if o.draft_only {
                        let text = o.coordinator.text().to_owned();
                        o.final_asr(text);
                        o.event(tx::Event::Stop);
                    }
                    o.final_received = true;
                    // Flush recording-end animation, but leave the generation open for the
                    // single final polish. Settled only means timeout/provider completion.
                    let d = o.speech.draft();
                    for _ in 0..128 {
                        o.presenter.advance(d.revision, 32);
                    }
                    o.final_source = o.speech.release(o.now(), 2500);
                    // No alignment heuristics: local smoothing/correction invalidates raw offsets.
                    if o.speech.raw_text == o.speech.draft().text {
                        let provider_words = o
                            .provider_words
                            .take()
                            .filter(|(raw, _)| raw == &o.speech.raw_text)
                            .map(|(_, words)| words);
                        o.nbest = serde_json::from_value::<Vec<super::nbest::Word>>(
                            args["words"].clone(),
                        )
                        .ok()
                        .filter(|words| !words.is_empty())
                        .or(provider_words)
                        .and_then(|words| super::nbest::Nbest::new(&o.speech.raw_text, words));
                        o.nbest_started = Instant::now();
                    }
                }
            }
            // Native local/provider adapters may execute work outside this mailbox, just like
            // the built-in auxiliary route. The capability is consumed by the same flag.
            "speech_claim" => {
                return Ok(json!({"ok":true,"source":o.claim()?}));
            }
            "speech_result" => {
                if !o.claimed {
                    return Err("unclaimed".into());
                }
                o.complete_coordinator_polish(args["text"].as_str());
                match o.speech.polish(o.now(), args["text"].as_str()) {
                    PolishResult::Replace(draft) => {
                        o.presenter.accept(&draft);
                    }
                    PolishResult::Suggestion(text) => {
                        o.suggestion = Some(text);
                    }
                    PolishResult::Ignored => {
                        o.presenter.accept(o.speech.draft());
                    }
                }
            }
            "speech_partial" => {
                if o.backend_session.is_some() {
                    return Err("use_native_event_stream".into());
                }
                o.update(args["text"].as_str().ok_or("text")?)?;
            }
            "speech_nbest_choose" => {
                if o.revoked
                    || !o.speech.draft().settled
                    || o.pending_write.is_some()
                    || o.nbest_started.elapsed().as_secs() >= 30
                    || args["revision"].as_str()
                        != Some(&(o.speech.draft().revision + o.choice_revision).to_string())
                {
                    return Err("stale_nbest".into());
                }
                if let Some(lease) = &mut o.lease {
                    let e: Evidence =
                        serde_json::from_value(args["evidence"].clone()).map_err(|_| "evidence")?;
                    if !lease.owns(&e) {
                        lease.revoke();
                        o.revoked = true;
                        o.speech.revoke();
                        return Err("owned_range".into());
                    }
                } else if args["preview_only"].as_bool() != Some(true) {
                    return Err("owned_range".into());
                }
                let n = o
                    .nbest
                    .as_mut()
                    .filter(|n| n.raw() == o.speech.draft().text)
                    .ok_or("nbest")?;
                let word =
                    usize::try_from(args["word"].as_u64().ok_or("word")?).map_err(|_| "word")?;
                let alternative =
                    usize::try_from(args["alternative"].as_u64().ok_or("alternative")?)
                        .map_err(|_| "alternative")?;
                if !n.choose(word, alternative) {
                    return Err("choice".into());
                }
                o.choice_revision += 1;
            }
            "speech_nbest_finish" => {
                if let Some(n) = &mut o.nbest {
                    n.active = false;
                }
            }
            "speech_revoke" => {
                o.event(tx::Event::Cancel);
                o.coordinator_settled = true;
                o.revoked = true;
                o.speech.revoke();
                if let Some(lease) = &mut o.lease {
                    lease.revoke();
                }
                o.pending_write = None;
            }
            "speech_lease_acquire" => {
                if o.revoked || o.lease.is_some() {
                    return Err("lease_terminal".into());
                }
                let e: Evidence =
                    serde_json::from_value(args["evidence"].clone()).map_err(|_| "evidence")?;
                if e.editor_generation != o.generation {
                    return Err("generation".into());
                }
                o.lease = Some(PreeditLease::acquire(e).map_err(|_| "lease")?);
            }
            "speech_lease_plan" => {
                if o.revoked || o.pending_write.is_some() {
                    return Err("lease_terminal".into());
                }
                let e: Evidence =
                    serde_json::from_value(args["evidence"].clone()).map_err(|_| "evidence")?;
                let text = args["text"].as_str().ok_or("text")?;
                let finish = args["finish"].as_bool().ok_or("finish")?;
                // Only the latest Core-rendered draft can authorize a native write. Old
                // queued UI frames or a suggestion are never replacement authority.
                if text != o.nbest_text() || (o.effective_settled() != finish) {
                    return Err("stale_frame".into());
                }
                let write = o
                    .lease
                    .as_mut()
                    .ok_or("lease")?
                    .plan(&e, text, finish)
                    .map_err(|_| "lease")?;
                o.pending_write = Some(write);
            }
            "speech_lease_ack" => {
                let e: Evidence =
                    serde_json::from_value(args["evidence"].clone()).map_err(|_| "evidence")?;
                let write = o.pending_write.take().ok_or("write")?;
                if !o.lease.as_mut().ok_or("lease")?.acknowledge(&write, e) {
                    return Err("readback".into());
                }
            }
            "speech_poll" => {}
            _ => return Err("operation".into()),
        }
        Ok(o.snapshot())
    })()
    .unwrap_or_else(|e| fail(&e));
    value.to_string()
}
/// Accepted external capture PCM is 16kHz mono signed 16-bit. Use original capture samples,
/// never provider SDK frames or guessed transcript durations. Late/cancelled owners ignore it.
#[cfg(test)]
pub fn accepted_pcm(session: SessionId, byte_count: usize) {
    capture_pcm(session, &vec![0; byte_count]);
}
pub(crate) fn capture_pcm(session: SessionId, pcm: &[u8]) {
    const LIMIT: usize = 16000 * 2 * 8;
    let byte_count = pcm.len();
    if byte_count == 0 || !byte_count.is_multiple_of(2) {
        return;
    }
    if let Ok(mut map) = owners().lock() {
        for o in map
            .values_mut()
            .filter(|o| o.backend_session == Some(session) && !o.revoked)
        {
            if o.final_received || o.coordinator_settled {
                continue;
            }
            let start = o.sample_end;
            let tail = &pcm[pcm.len().saturating_sub(LIMIT)..];
            o.pcm
                .drain(..(o.pcm.len() + tail.len()).saturating_sub(LIMIT));
            o.pcm.extend(tail);
            if let Some(end) = start.checked_add((byte_count / 2) as u64) {
                o.event(tx::Event::Pcm {
                    samples: start..end,
                });
                o.sample_end = end;
            }
        }
    }
}

pub(crate) fn provider_coverage(session: SessionId, coverage: crate::ports::TranscriptCoverage) {
    if let Ok(mut map) = owners().lock() {
        if let Some(o) = map.values_mut().find(|o| {
            o.backend_session == Some(session)
                && !o.revoked
                && !o.final_received
                && !o.coordinator_settled
        }) {
            o.alignment = Some(coverage);
        }
    }
}
/// A retry may replace the entire draft, never guess how to join a truncated tail.
pub(crate) fn restart_pcm(session: SessionId, bytes: u64) -> Option<Vec<u8>> {
    let mut map = owners().lock().ok()?;
    let o = map.values_mut().find(|o| {
        o.backend_session == Some(session)
            && o.draft_only
            && !o.revoked
            && !o.final_received
            && !o.coordinator_settled
    })?;
    if bytes == 0 || bytes != o.pcm.len() as u64 || bytes != o.sample_end.checked_mul(2)? {
        return None;
    }
    o.stamp = o.coordinator.restart_online()?;
    o.alignment = None;
    o.provider_words = None;
    o.accumulator = TranscriptAccumulator::default();
    Some(o.pcm.iter().copied().collect())
}
/// Native-only recovery. Never splice guesses or return a truncated interval as complete.
#[cfg(test)]
pub(crate) fn replay_pcm(
    session: SessionId,
    generation: u64,
    samples: std::ops::Range<u64>,
) -> Option<Vec<u8>> {
    let map = owners().lock().ok()?;
    let o = map.values().find(|o| {
        o.backend_session == Some(session)
            && o.stamp.online_generation == generation
            && !o.revoked
            && !o.coordinator_settled
    })?;
    let base = o.sample_end.checked_sub(o.pcm.len() as u64 / 2)?;
    if samples.start < base || samples.end > o.sample_end || samples.is_empty() {
        return None;
    }
    Some(
        o.pcm
            .range((samples.start - base) as usize * 2..(samples.end - base) as usize * 2)
            .copied()
            .collect(),
    )
}
/// Provider metadata side channel, scoped solely to an already-bound experimental mobile
/// owner. No new retention, UI behavior or output changes for the legacy dictation path.
pub fn publish_provider_words(session: SessionId, raw: &str, words: Vec<super::nbest::Word>) {
    if super::nbest::Nbest::new(raw, words.clone()).is_none() {
        return;
    }
    if let Ok(mut map) = owners().lock() {
        for o in map
            .values_mut()
            .filter(|o| o.backend_session == Some(session) && !o.final_received && !o.revoked)
        {
            o.provider_words = Some((raw.into(), words.clone()));
        }
    }
}
/// Snapshot local user rules once at native recording admission; never send dictionary/editor
/// contents to the final-polish model. Wildcard rules remain on the existing final ASR path.
pub fn create_backend(backend: &OpenLessBackend, generation: u64) -> Result<Value, String> {
    let prefs = backend.get_preferences();
    if crate::shared_types::effective_pipeline_mode(
        prefs.multimodal_pipeline_enabled,
        prefs.pipeline_mode,
    ) != crate::shared_types::PipelineMode::Traditional
    {
        return Err("streaming speech requires a separate ASR channel".into());
    }
    let mut replacements: Vec<(String, String)> = backend
        .list_correction_rules()
        .map_err(|_| "rules")?
        .into_iter()
        .filter(|r| {
            r.enabled
                && !r.pattern.contains("{num}")
                && !r.pattern.is_empty()
                && r.pattern.len() <= 128
                && r.replacement.len() <= 128
        })
        .take(96)
        .map(|r| (r.pattern, r.replacement))
        .collect();
    for phrase in backend
        .enabled_vocabulary_phrases()
        .into_iter()
        .filter(|p| p.is_ascii() && p.len() <= 128)
        .take(32)
    {
        let lower = phrase.to_ascii_lowercase();
        if lower != phrase {
            replacements.push((lower, phrase));
        }
    }
    serde_json::from_str(&call(
        "speech_create",
        "",
        &json!({"enabled":true,"generation":generation,"replacements":replacements}).to_string(),
    ))
    .map_err(|_| "create".into())
}
/// Consume actual backend ASR deltas, including offset rewrites, with strict session isolation.
/// Polling coalesces renderer traffic, not ASR/model requests; replay truncation never fabricates
/// a guessed accumulator. The final raw stop result can still recover a preview in that case.
pub fn poll_backend(backend: &OpenLessBackend, handle: &str) -> Result<Value, String> {
    let mut map = owners().lock().map_err(|_| "lock")?;
    let o = map.get_mut(handle).ok_or("destroyed")?;
    let session = o.backend_session.ok_or("unbound")?;
    let replay = backend.replay_events_after(o.sequence);
    if replay.truncated {
        o.accumulator = TranscriptAccumulator::default();
    }
    for event in replay.events {
        o.sequence = o.sequence.max(event.sequence);
        if event.session_id != Some(session) || o.final_received || o.claimed {
            continue;
        }
        if let BackendEventKind::TranscriptDelta(delta) = event.kind {
            if delta.text.len() > 4096 || delta.offset > 4096 {
                continue;
            }
            if o.accumulator.apply(&delta).is_ok() {
                let text = o.accumulator.text().to_owned();
                // Provider final is still an ASR event; final admission waits for native stop
                // completion (audio drain), never starts a model while capture is running.
                let _ = o.update(&text);
            }
        }
    }
    o.sequence = o.sequence.max(replay.latest_sequence);
    Ok(o.snapshot())
}
/// Provider admission consumes the only release capability. Source comes from the Core draft,
/// not command arguments. 2500ms is a UI deadline; the bounded provider may return later as a
/// suggestion. No retry on failed provider calls and no second generation on duplicate release.
struct ProviderStream {
    handle: String,
    generation: u64,
    base_revision: u64,
    next: Mutex<u64>,
}
impl ProviderStream {
    fn with_owner(&self, action: impl FnOnce(&mut Owner)) {
        if let Ok(mut map) = owners().lock() {
            if let Some(o) = map.get_mut(&self.handle) {
                o.advance();
                if o.generation == self.generation
                    && o.coordinator.revision() == self.base_revision
                    && !o.revoked
                    && !o.coordinator_settled
                    && o.cancel_polish.is_some()
                {
                    action(o);
                }
            }
        }
    }
}
impl crate::ports::TextStreamSink for ProviderStream {
    fn streaming_started(&self) {
        self.with_owner(|o| {
            o.coordinator.provider_streaming(true);
            o.advance();
        });
    }
    fn publish(
        &self,
        chunk: crate::ports::TextStreamChunk,
    ) -> Result<(), crate::errors::BackendError> {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        if chunk.offset == *next && chunk.text.len() <= 4096 {
            *next += chunk.text.chars().count() as u64;
            if !chunk.text.trim().is_empty() {
                self.with_owner(|o| {
                    o.event(tx::Event::PolishDelta {
                        base_revision: self.base_revision,
                        text: chunk.text,
                    })
                });
            }
        }
        Ok(())
    }
}
pub fn claim_provider(handle: &str) -> Result<(String, crate::auxiliary::SpeechControl), String> {
    let mut map = owners().lock().map_err(|_| "lock")?;
    let o = map.get_mut(handle).ok_or("destroyed")?;
    let source = o.claim()?;
    let (sender, cancel) = tokio::sync::oneshot::channel();
    o.cancel_polish = Some(sender);
    o.coordinator.provider_streaming(false);
    let sink = std::sync::Arc::new(ProviderStream {
        handle: handle.into(),
        generation: o.generation,
        base_revision: o.coordinator.revision(),
        next: Mutex::new(0),
    });
    Ok((source, crate::auxiliary::SpeechControl { sink, cancel }))
}
pub fn claim_polish(handle: &str) -> Result<String, String> {
    let mut map = owners().lock().map_err(|_| "lock")?;
    let o = map.get_mut(handle).ok_or("destroyed")?;
    o.claim()
}
pub fn finish_polish(handle: &str, text: Option<&str>) -> Result<Value, String> {
    let mut map = owners().lock().map_err(|_| "lock")?;
    let o = map.get_mut(handle).ok_or("destroyed")?;
    o.cancel_polish.take();
    o.complete_coordinator_polish(text);
    match o.speech.polish(o.now(), text) {
        PolishResult::Replace(draft) => {
            o.presenter.accept(&draft);
        }
        PolishResult::Suggestion(text) => {
            o.suggestion = Some(text);
        }
        PolishResult::Ignored => {
            if o.speech.draft().settled {
                o.presenter.accept(o.speech.draft());
            }
        }
    }
    Ok(o.snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_retry_requires_complete_session_and_rotates_generation() {
        let frame: Value = serde_json::from_str(&call(
            "speech_create",
            "",
            &json!({"enabled":true,"generation":889}).to_string(),
        ))
        .unwrap();
        let h = frame["handle"].as_str().unwrap();
        let id = SessionId::new();
        call("speech_bind", h, &json!({"session":id}).to_string());
        capture_pcm(id, &[1, 2, 3, 4]);
        assert!(restart_pcm(id, 2).is_none());
        assert_eq!(restart_pcm(id, 4), Some(vec![1, 2, 3, 4]));
        assert!(replay_pcm(id, 1, 0..2).is_none());
        call("speech_revoke", h, "{}");
        assert!(restart_pcm(id, 4).is_none());
        call("speech_destroy", h, "{}");
    }
    #[test]
    fn controlled_provider_first_delta_preserves_total_and_cancel_releases_waiter() {
        let frame: Value = serde_json::from_str(&call(
            "speech_create",
            "",
            &json!({"enabled":true,"generation":888}).to_string(),
        ))
        .unwrap();
        let h = frame["handle"].as_str().unwrap();
        call("speech_final", h, r#"{"text":"draft"}"#);
        let (_, mut c) = claim_provider(h).unwrap();
        let deadlines = || {
            owners().lock().unwrap()[h]
                .coordinator
                .deadlines()
                .iter()
                .map(|d| (d.stage, d.at_ms))
                .collect::<Vec<_>>()
        };
        let total = deadlines();
        assert_eq!(total.len(), 1);
        c.sink.streaming_started();
        assert_eq!(deadlines().len(), 2);
        c.sink
            .publish(crate::ports::TextStreamChunk {
                offset: 1,
                text: "late".into(),
            })
            .unwrap();
        assert_eq!(deadlines().len(), 2);
        c.sink
            .publish(crate::ports::TextStreamChunk {
                offset: 0,
                text: "first".into(),
            })
            .unwrap();
        assert_eq!(deadlines(), total);
        call("speech_revoke", h, "{}");
        assert!(matches!(
            c.cancel.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed)
        ));
        call("speech_destroy", h, "{}");
    }
    #[test]
    fn independent_worker_expires_all_four_stages_without_poll_or_network_events() {
        let mut handles = Vec::new();
        for (i, stage) in [
            tx::Stage::Microphone,
            tx::Stage::AsrDrain,
            tx::Stage::PolishFirst,
            tx::Stage::PolishTotal,
        ]
        .into_iter()
        .enumerate()
        {
            let created: Value = serde_json::from_str(&call(
                "speech_create",
                "",
                &json!({"enabled":true,"generation":800+i as u64}).to_string(),
            ))
            .unwrap();
            let h = created["handle"].as_str().unwrap().to_owned();
            {
                let mut map = owners().lock().unwrap();
                let o = map.get_mut(&h).unwrap();
                let stamp = o.stamp;
                if stage != tx::Stage::Microphone {
                    o.coordinator.reduce(stamp, 0, tx::Event::CaptureStarted);
                    o.coordinator
                        .reduce(stamp, 0, tx::Event::Pcm { samples: 0..10 });
                    if stage != tx::Stage::AsrDrain {
                        o.coordinator.reduce(
                            stamp,
                            0,
                            tx::Event::UnalignedHypothesis {
                                text: "draft".into(),
                                final_result: true,
                            },
                        );
                    }
                    o.coordinator.reduce(stamp, 0, tx::Event::Stop);
                    if stage != tx::Stage::AsrDrain {
                        o.coordinator.reduce(stamp, 0, tx::Event::BeginPolish);
                        if stage == tx::Stage::PolishTotal {
                            o.coordinator.reduce(
                                stamp,
                                0,
                                tx::Event::PolishDelta {
                                    base_revision: o.coordinator.revision(),
                                    text: "preview".into(),
                                },
                            );
                        }
                    }
                }
                let at = o
                    .coordinator
                    .deadlines()
                    .iter()
                    .find(|d| d.stage == stage)
                    .unwrap()
                    .at_ms;
                o.started = Instant::now() - std::time::Duration::from_millis(at + 1);
            }
            handles.push(h);
        }
        // Await the timer worker, not a provider or mailbox operation. Inspect reducer state
        // directly afterwards: calling speech_poll here would hide a missing timer worker.
        std::thread::park_timeout(std::time::Duration::from_millis(300));
        let mut map = owners().lock().unwrap();
        for h in handles {
            let o = map.remove(&h).unwrap();
            assert!(o.timed_out);
            assert!(o.coordinator_settled);
            assert!(o.cleanup.iter().any(|a| a.starts_with("TimedOut")));
        }
    }
    fn call_json(op: &str, h: &str, mut p: Value) -> Value {
        // Explicit test-only coverage for the retired preedit implementation.
        if op == "speech_create" {
            p["draft_only"] = json!(false);
        }
        serde_json::from_str(&call(op, h, &p.to_string())).unwrap()
    }
    #[test]
    fn nbest_owned_range_revision_polish_and_no_provider_fabrication() {
        let created = call_json("speech_create", "", json!({"enabled":true,"generation":57}));
        let h = created["handle"].as_str().unwrap();
        let initial = json!({"editor_generation":57,"speech_session":1,"document":"前后","selection":[1,1],"owned_range":[1,1],"native_owned":false});
        assert_eq!(
            call_json("speech_lease_acquire", h, json!({"evidence":initial}))["ok"],
            true
        );
        let frame = call_json(
            "speech_final",
            h,
            json!({"text":"北京北京","words":[{"start":2,"end":4,"original":"北京","alternatives":["背景","北平市"]}]}),
        );
        assert!(frame["words"].as_array().unwrap().is_empty());
        call_json("speech_claim", h, json!({}));
        let frame = call_json("speech_result", h, json!({"text":null}));
        assert_eq!(frame["words"].as_array().unwrap().len(), 1);
        assert_eq!(
            call_json(
                "speech_lease_plan",
                h,
                json!({"evidence":initial,"text":"北京北京","finish":false})
            )["ok"],
            true
        );
        let owned = json!({"editor_generation":57,"speech_session":1,"document":"前北京北京后","selection":[5,5],"owned_range":[1,5],"native_owned":true});
        assert_eq!(
            call_json("speech_lease_ack", h, json!({"evidence":owned}))["ok"],
            true
        );
        let revision = frame["revision"].clone();
        assert_eq!(
            call_json(
                "speech_nbest_choose",
                h,
                json!({"revision":revision,"word":0,"alternative":2,"preview_only":true})
            )["ok"],
            false
        );
        let chosen = call_json(
            "speech_nbest_choose",
            h,
            json!({"revision":revision,"word":0,"alternative":2,"evidence":owned}),
        );
        assert_eq!(chosen["text"], "北京北平市");
        assert_eq!(
            call_json(
                "speech_nbest_choose",
                h,
                json!({"revision":revision,"word":0,"alternative":1,"evidence":owned})
            )["ok"],
            false
        );
        assert_eq!(
            call_json(
                "speech_lease_plan",
                h,
                json!({"evidence":owned,"text":"北京北平市","finish":false})
            )["ok"],
            true
        );
        let after = json!({"editor_generation":57,"speech_session":1,"document":"前北京北平市后","selection":[6,6],"owned_range":[1,6],"native_owned":true});
        assert_eq!(
            call_json("speech_lease_ack", h, json!({"evidence":after}))["ok"],
            true
        );
        let changed = call_json("speech_revoke", h, json!({}));
        assert!(changed["words"].as_array().unwrap().is_empty());
        assert_eq!(
            call_json(
                "speech_nbest_choose",
                h,
                json!({"revision":changed["revision"],"word":0,"alternative":1,"evidence":after})
            )["ok"],
            false
        );
        call_json("speech_revoke", h, json!({}));
        call_json("speech_destroy", h, json!({}));
        let created = call_json("speech_create", "", json!({"enabled":true,"generation":58}));
        let h = created["handle"].as_str().unwrap();
        assert!(
            call_json("speech_final", h, json!({"text":"没有provider词级数据"}))["words"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        call_json("speech_destroy", h, json!({}));
    }
    #[test]
    fn nbest_preview_only_and_terminal_revoke_never_authorize_editor_writes() {
        let created = call_json("speech_create", "", json!({"enabled":true,"generation":59}));
        let h = created["handle"].as_str().unwrap();
        let frame = call_json(
            "speech_final",
            h,
            json!({"text":"你好","words":[{"start":0,"end":2,"original":"你好","alternatives":["您好"]}]}),
        );
        assert!(frame["words"].as_array().unwrap().is_empty());
        call_json("speech_claim", h, json!({}));
        let frame = call_json("speech_result", h, json!({"text":null}));
        let frame = call_json(
            "speech_nbest_choose",
            h,
            json!({"revision":frame["revision"],"word":0,"alternative":1,"preview_only":true}),
        );
        assert_eq!(frame["text"], "您好");
        assert_eq!(
            call_json(
                "speech_lease_plan",
                h,
                json!({"text":"您好","finish":false})
            )["ok"],
            false
        );
        call_json("speech_revoke", h, json!({}));
        assert_eq!(
            call_json(
                "speech_nbest_choose",
                h,
                json!({"revision":frame["revision"],"word":0,"alternative":0,"preview_only":true})
            )["ok"],
            false
        );
        call_json("speech_destroy", h, json!({}));
    }
    #[test]
    fn provider_metadata_handoff_is_bound_to_exact_session_and_final_source() {
        for (generation, right_session, source, want) in [
            (62, false, "你好", 0),
            (63, true, "您好", 0),
            (64, true, "你好", 1),
        ] {
            let created = call_json(
                "speech_create",
                "",
                json!({"enabled":true,"generation":generation}),
            );
            let h = created["handle"].as_str().unwrap();
            let session = SessionId::new();
            call_json("speech_bind", h, json!({"session":session}));
            publish_provider_words(
                if right_session {
                    session
                } else {
                    SessionId::new()
                },
                source,
                vec![super::super::nbest::Word {
                    start: 0,
                    end: 2,
                    original: source.into(),
                    alternatives: vec!["你号".into()],
                }],
            );
            call_json("speech_final", h, json!({"text":"你好"}));
            call_json("speech_claim", h, json!({}));
            let frame = call_json("speech_result", h, json!({"text":null}));
            assert_eq!(frame["words"].as_array().unwrap().len(), want);
            call_json("speech_destroy", h, json!({}));
        }
    }
    #[test]
    fn nbest_polish_structure_changes_and_smoothing_drop_offsets() {
        for (generation, text) in [(60, "你好"), (61, "你好,世界")] {
            let created = call_json(
                "speech_create",
                "",
                json!({"enabled":true,"generation":generation}),
            );
            let h = created["handle"].as_str().unwrap();
            call_json(
                "speech_final",
                h,
                json!({"text":text,"words":[{"start":0,"end":2,"original":"你好","alternatives":["您好"]}]}),
            );
            call_json("speech_claim", h, json!({}));
            let changed = call_json("speech_result", h, json!({"text":"结构改变。"}));
            assert!(changed["words"].as_array().unwrap().is_empty());
            assert_eq!(
                call_json(
                    "speech_nbest_choose",
                    h,
                    json!({"revision":changed["revision"],"word":0,"alternative":1,"preview_only":true})
                )["ok"],
                false
            );
            call_json("speech_destroy", h, json!({}));
        }
    }
    #[tokio::test]
    async fn actual_audio_pipeline_partials_raw_stop_then_exactly_one_auxiliary_polish() {
        use crate::{credentials::*, testing::*};
        use std::sync::Arc;
        let root = std::env::temp_dir().join(format!("speech-pipeline-{}", uuid::Uuid::new_v4()));
        let credentials = Arc::new(InMemoryCredentialStore::default());
        credentials
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("ark".into()),
                    LLM_API_KEY_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("isolated-fixture"),
            )
            .await
            .unwrap();
        let asr = Arc::new(FixtureTranscriptionEngine::successful(
            "你好Rust,世界",
            1000,
        ));
        let polisher = Arc::new(FixtureTextPolisher::successful("你好 Rust，世界。"));
        let mut deps = crate::BackendDependencies::unsupported();
        deps.credential_store = credentials;
        deps.services
            .configure_auxiliary_runtime(polisher.clone(), asr.clone());
        deps.dictation_engine = Arc::new(crate::PipelineDictationEngine::new(
            Arc::new(crate::ExternalAudioRecorder::with_recordings_directory(
                root.join("recordings"),
            )),
            asr.clone(),
            polisher.clone(),
        ));
        let backend = crate::OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            deps,
        )
        .unwrap();
        backend.start().await.unwrap();
        backend
            .add_correction_rule("Rust".into(), "OpenLess".into())
            .unwrap();
        let created = create_backend(&backend, 999).unwrap();
        let h = created["handle"].as_str().unwrap();
        let session = backend
            .start_external_dictation_with_options(crate::DictationStartOptions {
                insert_text: false,
                ..Default::default()
            })
            .await
            .unwrap();
        call_json("speech_bind", h, json!({"session":session}));
        backend
            .feed_external_pcm(session, &vec![1u8; 32000])
            .unwrap();
        let partial = poll_backend(&backend, h).unwrap();
        assert_eq!(partial["target"], "你好 OpenLess,世界");
        assert!(polisher.inputs().is_empty());
        let result = backend
            .stop_dictation_session_with_options(
                Some(session),
                crate::DictationStopOptions {
                    raw_requested: Some(true),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        assert!(polisher.inputs().is_empty());
        let frame = call_json("speech_final", h, json!({"text":result.raw_text}));
        assert_eq!(frame["text"], "你好 OpenLess,世界");
        let source = claim_polish(h).unwrap();
        assert!(claim_polish(h).is_err());
        let output = backend
            .services()
            .auxiliary
            .ime_speech_polish(source)
            .await
            .unwrap();
        let final_frame = finish_polish(h, Some(&output)).unwrap();
        assert_eq!(final_frame["settled"], true);
        assert_eq!(final_frame["text"], "你好 Rust，世界。");
        assert_eq!(polisher.inputs(), vec!["你好 OpenLess,世界"]);
        assert_eq!(asr.pcm().len(), 32000);
        call_json("speech_destroy", h, json!({}));
        drop(backend);
        let _ = crate::fs_ops::remove_dir_all(root);
    }
    #[tokio::test]
    async fn actual_backend_deltas_are_session_scoped_and_offset_rewrites_are_local() {
        let root = std::env::temp_dir().join(format!("speech-backend-{}", uuid::Uuid::new_v4()));
        let backend = crate::OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();
        let c = call_json(
            "speech_create",
            "",
            json!({"enabled":true,"generation":777}),
        );
        let h = c["handle"].as_str().unwrap();
        let session = SessionId::new();
        assert_eq!(
            call_json("speech_bind", h, json!({"session":session}))["ok"],
            true
        );
        let publish = backend.event_publisher();
        publish.publish(
            Some(SessionId::new()),
            BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
                text: "其他录音".into(),
                offset: 0,
                is_final: false,
            }),
        );
        publish.publish(
            Some(session),
            BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
                text: "你好Rust🙂".into(),
                offset: 0,
                is_final: false,
            }),
        );
        assert_eq!(poll_backend(&backend, h).unwrap()["target"], "你好 Rust🙂");
        assert!(claim_polish(h).is_err());
        publish.publish(
            Some(session),
            BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
                text: "👨‍👩‍👧‍👦".into(),
                offset: 2,
                is_final: false,
            }),
        );
        assert_eq!(poll_backend(&backend, h).unwrap()["target"], "你好👨‍👩‍👧‍👦");
        publish.publish(
            Some(session),
            BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
                text: "过期坏偏移".into(),
                offset: 999,
                is_final: false,
            }),
        );
        assert_eq!(poll_backend(&backend, h).unwrap()["target"], "你好👨‍👩‍👧‍👦");
        assert_eq!(
            call_json("speech_partial", h, json!({"text":"不能伪造"}))["ok"],
            false
        );
        let flushed = call_json("speech_final", h, json!({"text":"最终ASR,草稿"}));
        assert_eq!(flushed["text"], "最终 ASR,草稿");
        assert_eq!(claim_polish(h).unwrap(), "最终 ASR,草稿");
        assert!(claim_polish(h).is_err());
        assert_eq!(
            finish_polish(h, Some("最终润色。")).unwrap()["text"],
            "最终润色。"
        );
        call_json("speech_destroy", h, json!({}));
        drop(backend);
        let _ = crate::fs_ops::remove_dir_all(root);
    }
    #[test]
    fn timeout_and_reordered_frames_do_not_replace_or_retry() {
        let c = call_json(
            "speech_create",
            "",
            json!({"enabled":true,"generation":778}),
        );
        let h = c["handle"].as_str().unwrap();
        call_json("speech_final", h, json!({"text":"超时本地"}));
        claim_polish(h).unwrap();
        {
            let mut map = owners().lock().unwrap();
            map.get_mut(h).unwrap().started -= std::time::Duration::from_secs(3);
        }
        let settled = call_json("speech_poll", h, json!({}));
        assert_eq!(settled["settled"], true);
        assert_eq!(settled["text"], "超时本地");
        let late = finish_polish(h, Some("迟到润色")).unwrap();
        assert_eq!(late["suggestion"], "迟到润色");
        assert_eq!(late["text"], settled["text"]);
        assert!(
            late["frame"].as_str().unwrap().parse::<u64>().unwrap()
                > settled["frame"].as_str().unwrap().parse::<u64>().unwrap()
        );
        assert!(claim_polish(h).is_err());
        call_json("speech_destroy", h, json!({}));
    }
    #[test]
    fn native_mailbox_final_admission_revoke_and_destroy() {
        let c = call_json("speech_create", "", json!({"enabled":true,"generation":42}));
        let h = c["handle"].as_str().unwrap();
        assert_eq!(
            call_json("speech_partial", h, json!({"text":"我用Rust"}))["target"],
            "我用 Rust"
        );
        assert_eq!(
            call_json("speech_final", h, json!({"text":"你好,世界"}))["text"],
            "你好，世界"
        );
        assert_eq!(claim_polish(h).unwrap(), "你好，世界");
        assert!(claim_polish(h).is_err());
        call_json("speech_revoke", h, json!({}));
        let v = finish_polish(h, Some("润色")).unwrap();
        assert_eq!(v["suggestion"], "润色");
        assert_eq!(v["target"], "你好，世界");
        call_json("speech_destroy", h, json!({}));
        assert!(finish_polish(h, Some("迟到")).is_err());
    }
}
