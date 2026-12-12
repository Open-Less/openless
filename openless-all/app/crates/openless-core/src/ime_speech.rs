//! Single-writer, draft-only speech reducer. Run on one serial coordinator; execute returned
//! actions AFTER reducing. Times are host monotonic milliseconds, samples are original capture
//! coordinates (never SDK frame numbers). No timeout, EOF, trim or ASR event authorizes a write.
pub mod postprocess;
use std::ops::Range;

const MAX_TEXT: usize = 512 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    pub session: u64,
    pub capture_epoch: u64,
    pub editor_epoch: u64,
    pub draft_token: u64,
    pub online_generation: u64,
    pub offline_generation: u64,
}
/// One continuous resampling/VAD/replay piece. Each discontinuity needs a new origin;
/// changing microphone format requires a new capture epoch, not splicing coordinate domains.
#[derive(Clone, Copy, Debug)]
pub struct SampleMap {
    pub capture_epoch: u64,
    pub local_origin: u64,
    pub capture_origin: u64,
    pub local_rate: u32,
    pub capture_rate: u32,
}
impl SampleMap {
    /// Conservatively round the ending sample up. Reject wrong epoch, invalid rates/ordering,
    /// underflow and overflow. Replay uses its original capture_origin, never the live cursor.
    pub fn original(&self, epoch: u64, local: Range<u64>) -> Option<Range<u64>> {
        if epoch != self.capture_epoch
            || self.local_rate == 0
            || self.capture_rate == 0
            || local.start >= local.end
        {
            return None;
        }
        let start =
            u128::from(local.start.checked_sub(self.local_origin)?) * u128::from(self.capture_rate);
        let end =
            u128::from(local.end.checked_sub(self.local_origin)?) * u128::from(self.capture_rate);
        let rate = u128::from(self.local_rate);
        Some(
            self.capture_origin
                .checked_add(u64::try_from(start / rate).ok()?)?
                ..self
                    .capture_origin
                    .checked_add(u64::try_from(end.div_ceil(rate)).ok()?)?,
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Online,
    Offline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub enum Stage {
    Microphone,
    AsrDrain,
    PolishFirst,
    PolishTotal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Deadline {
    pub stamp: Stamp,
    pub stage: Stage,
    pub id: u64,
    pub at_ms: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    Starting,
    Recording,
    Closed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asr {
    Streaming,
    Draining,
    Ready,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polish {
    Disabled,
    WaitingFirst,
    Streaming,
    Completed,
    Fallback,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    DraftOnly,
    Pending,
    Applying,
    Verified,
    Rejected,
    Unknown,
    Detached,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    StopCapture,
    CancelAsr,
    CancelPolish,
    Unlock,
    TimedOut(Stage),
}
/// Offsets are Unicode scalars. Platform adapters must convert to their editor offset domain,
/// revalidate ALL fields immediately before dispatch, and refuse unverifiable replacements.
#[derive(Clone, PartialEq, Eq)]
pub struct EditorLease {
    pub editor_epoch: u64,
    pub connection_token: u64,
    pub context_revision: u64,
    pub range: Range<usize>,
    pub selection: Range<usize>,
    pub expected_source: String,
}
pub struct HostEffect {
    /// Execute outside reducer locks, before attempting the platform write.
    pub cleanup: [Action; 4],
    pub operation_id: u64,
    pub stamp: Stamp,
    pub base_revision: u64,
    pub lease: EditorLease,
    pub text: String,
}
/// A full-source hypothesis, not a suffix. No text-length heuristic or cross-source concatenation.
/// A provider without trustworthy timestamps must report uncovered audio as a gap.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hypothesis {
    pub source: Source,
    pub generation: u64,
    pub segment_revision: u64,
    /// Draft revision when recognition began. ASR may evolve across provider-only revisions;
    /// any user edit revokes ASR publication entirely. Polish uses an exact base revision instead.
    pub base_revision: u64,
    pub coverage: Range<u64>,
    pub text: String,
    pub final_result: bool,
}
#[derive(serde::Deserialize)]
#[serde(
    tag = "event",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Event {
    /// Native recording admission, without inventing sample coordinates.
    CaptureStarted,
    /// Legacy providers have no trustworthy sample timestamps. Preserve a draft but never
    /// claim coverage; gaps remain explicit until a timestamped Hypothesis is available.
    UnalignedHypothesis {
        text: String,
        final_result: bool,
    },
    Pcm {
        samples: Range<u64>,
    },
    Stop,
    Hypothesis(Hypothesis),
    UserEdit(String),
    BeginPolish,
    PolishDelta {
        base_revision: u64,
        text: String,
    },
    PolishCompleted {
        base_revision: u64,
        text: String,
    },
    PolishEof,
    EditorChanged,
    Cancel,
    Timeout(Deadline),
}

pub struct SpeechCoordinator {
    stamp: Stamp,
    revision: u64,
    user_edited: bool,
    raw_asr: String,
    postprocess: postprocess::Options,
    text: String,
    polish_preview: String,
    capture: Capture,
    asr: Asr,
    polish: Polish,
    host: Host,
    lease: Option<EditorLease>,
    timers: Vec<Deadline>,
    timer_id: u64,
    sample_end: u64,
    coverage: Range<u64>,
    source_revisions: [u64; 2],
    source_final: [bool; 2],
    enabled_sources: [bool; 2],
    hypotheses: [Option<Hypothesis>; 2],
    source_coverage_end: [u64; 2],
    selected_final: bool,
    publishing: bool,
    operation: Option<u64>,
    last_now: u64,
}
impl SpeechCoordinator {
    pub fn new(stamp: Stamp, lease: Option<EditorLease>, now_ms: u64) -> Self {
        let lease = lease.filter(|l| Self::valid_lease(stamp, l));
        let mut s = Self {
            stamp,
            revision: 0,
            user_edited: false,
            raw_asr: String::new(),
            postprocess: postprocess::Options::default(),
            text: String::new(),
            polish_preview: String::new(),
            capture: Capture::Starting,
            asr: Asr::Streaming,
            polish: Polish::Disabled,
            host: Host::DraftOnly,
            lease,
            timers: vec![],
            timer_id: 0,
            sample_end: 0,
            coverage: 0..0,
            source_revisions: [0; 2],
            source_final: [false; 2],
            enabled_sources: [true; 2],
            hypotheses: [None, None],
            source_coverage_end: [0; 2],
            selected_final: false,
            publishing: true,
            operation: None,
            last_now: now_ms,
        };
        s.arm(Stage::Microphone, now_ms, 1500);
        s
    }
    /// Configure before capture; disabled by default, never changes user edits or confirmed text.
    pub fn with_postprocess(mut self, options: postprocess::Options) -> Self {
        self.postprocess = options;
        self
    }
    pub(crate) fn restart_online(&mut self) -> Option<Stamp> {
        if !self.publishing || self.user_edited || self.selected_final || self.asr == Asr::Ready {
            return None;
        }
        self.stamp.online_generation = self.stamp.online_generation.checked_add(1)?;
        for deadline in &mut self.timers {
            deadline.stamp = self.stamp;
        }
        self.source_revisions[0] = 0;
        self.source_coverage_end[0] = 0;
        self.source_final[0] = false;
        self.hypotheses[0] = None;
        Some(self.stamp)
    }
    pub fn raw_asr(&self) -> &str {
        &self.raw_asr
    }
    fn asr_text(&mut self, raw: &str, final_block: bool) {
        let output = postprocess::process(raw, self.postprocess, final_block, &[])
            .expect("admitted bounded ASR text");
        self.raw_asr = output.raw;
        self.text = output.text;
    }
    /// Declare the active ASR sources before feeding audio.
    pub fn with_sources(mut self, online: bool, offline: bool) -> Self {
        self.enabled_sources = [online, offline];
        self
    }
    fn sources_done(&self) -> bool {
        self.enabled_sources
            .iter()
            .zip(self.source_final)
            .all(|(on, done)| !on || done)
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn preview(&self) -> &str {
        &self.polish_preview
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn states(&self) -> (Capture, Asr, Polish, Host) {
        (self.capture, self.asr, self.polish, self.host)
    }
    pub fn deadlines(&self) -> &[Deadline] {
        &self.timers
    }
    pub fn gaps(&self) -> Vec<Range<u64>> {
        let mut gaps = vec![];
        if self.coverage.start > 0 {
            gaps.push(0..self.coverage.start);
        }
        if self.coverage.end < self.sample_end {
            gaps.push(self.coverage.end..self.sample_end);
        }
        gaps
    }
    fn arm(&mut self, stage: Stage, now: u64, duration: u64) {
        self.disarm(stage);
        self.timer_id += 1;
        self.timers.push(Deadline {
            stamp: self.stamp,
            stage,
            id: self.timer_id,
            at_ms: now.saturating_add(duration),
        });
    }
    fn disarm(&mut self, stage: Stage) {
        self.timers.retain(|d| d.stage != stage);
    }
    /// The route may not be known until credentials are resolved. The total
    /// deadline is never moved; streaming first-event time includes setup.
    pub(crate) fn provider_streaming(&mut self, streaming: bool) {
        if self.polish != Polish::WaitingFirst {
            return;
        }
        if !streaming {
            self.disarm(Stage::PolishFirst);
        } else if let Some(total) = self.timers.iter().find(|d| d.stage == Stage::PolishTotal) {
            self.arm(Stage::PolishFirst, total.at_ms.saturating_sub(4000), 1200);
        }
    }
    fn fallback(&mut self) {
        self.polish = Polish::Fallback;
        self.polish_preview = String::new();
        self.disarm(Stage::PolishFirst);
        self.disarm(Stage::PolishTotal);
    }
    fn revoke(&mut self) {
        self.publishing = false;
        self.timers.clear();
        self.capture = Capture::Closed;
        self.asr = Asr::Ready;
        if matches!(self.polish, Polish::WaitingFirst | Polish::Streaming) {
            self.fallback();
        }
    }
    /// Poll with the SAME monotonic clock used for events. Fixed deadlines never extend on delta.
    pub fn advance(&mut self, now: u64) -> Vec<Action> {
        let now = now.max(self.last_now);
        self.last_now = now;
        let due: Vec<_> = self
            .timers
            .iter()
            .copied()
            .filter(|d| d.at_ms <= now)
            .collect();
        let mut actions = vec![];
        for d in due {
            actions.extend(self.timeout(d, now));
        }
        actions
    }
    fn timeout(&mut self, d: Deadline, now: u64) -> Vec<Action> {
        if d.stamp != self.stamp || now < d.at_ms || !self.timers.contains(&d) {
            return vec![];
        }
        self.disarm(d.stage);
        let mut out = vec![Action::TimedOut(d.stage), Action::Unlock];
        match d.stage {
            Stage::Microphone => {
                self.revoke();
                out.extend([Action::StopCapture, Action::CancelAsr]);
            }
            Stage::AsrDrain => {
                self.asr = Asr::Ready;
                out.push(Action::CancelAsr);
            }
            Stage::PolishFirst | Stage::PolishTotal => {
                self.fallback();
                out.push(Action::CancelPolish);
            }
        }
        out
    }
    pub fn reduce(&mut self, stamp: Stamp, now: u64, event: Event) -> Vec<Action> {
        if stamp != self.stamp {
            return vec![];
        }
        let mut out = self.advance(now);
        if let Event::Timeout(d) = event {
            out.extend(self.timeout(d, self.last_now));
            return out;
        }
        // Host observations use acknowledge(), never provider events.
        if !self.publishing {
            if matches!(
                event,
                Event::Cancel | Event::EditorChanged | Event::UserEdit(_)
            ) {
                self.lease = None;
                if self.host == Host::Pending {
                    self.host = Host::Detached;
                }
            }
            return out;
        }
        match event {
            Event::CaptureStarted if self.capture == Capture::Starting => {
                self.capture = Capture::Recording;
                self.disarm(Stage::Microphone);
            }
            Event::UnalignedHypothesis { text, final_result }
                if self.asr != Asr::Ready
                    && !self.user_edited
                    && !self.selected_final
                    && !text.is_empty()
                    && text.len() <= MAX_TEXT =>
            {
                self.asr_text(&text, final_result);
                self.revision += 1;
                self.selected_final = final_result;
                if final_result {
                    self.source_final = [true; 2];
                    if self.capture == Capture::Closed {
                        self.asr = Asr::Ready;
                        self.disarm(Stage::AsrDrain);
                    }
                }
            }
            Event::Pcm { samples }
                if self.capture != Capture::Closed
                    && samples.start == self.sample_end
                    && samples.end > samples.start =>
            {
                self.sample_end = samples.end;
                self.capture = Capture::Recording;
                self.disarm(Stage::Microphone);
            }
            Event::Stop if self.capture != Capture::Closed => {
                self.capture = Capture::Closed;
                self.disarm(Stage::Microphone);
                if self.sources_done() {
                    self.asr = Asr::Ready;
                    out.push(Action::Unlock);
                } else {
                    self.asr = Asr::Draining;
                    self.arm(Stage::AsrDrain, self.last_now, 3000);
                }
                out.push(Action::StopCapture);
            }
            Event::Hypothesis(h) if self.asr != Asr::Ready && !self.user_edited => {
                let (i, generation) = match h.source {
                    Source::Online => (0, self.stamp.online_generation),
                    Source::Offline => (1, self.stamp.offline_generation),
                };
                if self.enabled_sources[i]
                    && h.generation == generation
                    && h.segment_revision > self.source_revisions[i]
                    && !self.source_final[i]
                    && h.base_revision <= self.revision
                    && h.coverage.start < h.coverage.end
                    && h.coverage.end <= self.sample_end
                    && h.coverage.end >= self.source_coverage_end[i]
                    && h.text.capacity() <= MAX_TEXT
                    && !h.text.is_empty()
                {
                    self.source_revisions[i] = h.segment_revision;
                    self.source_final[i] = h.final_result;
                    self.source_coverage_end[i] = h.coverage.end;
                    // A lower-quality late partial must not displace an available final.
                    if (self.coverage.is_empty()
                        || (h.coverage.start <= self.coverage.start
                            && h.coverage.end >= self.coverage.end))
                        && (h.final_result || !self.selected_final)
                    {
                        self.selected_final = h.final_result;
                        self.asr_text(&h.text, h.final_result);
                        self.coverage = h.coverage.clone();
                        self.revision += 1;
                    }
                    self.hypotheses[i] = Some(h);
                    // One source final does not prove all audio or sources complete.
                    if self.sources_done() && self.capture == Capture::Closed {
                        self.asr = Asr::Ready;
                        self.disarm(Stage::AsrDrain);
                    }
                }
            }
            Event::UserEdit(text) if text.capacity() <= MAX_TEXT => {
                self.text = text;
                self.revision += 1;
                self.user_edited = true;
                self.fallback();
                self.lease = None;
                out.push(Action::CancelPolish);
            }
            Event::BeginPolish
                if self.asr == Asr::Ready
                    && !self.user_edited
                    && self.polish == Polish::Disabled
                    && !self.text.is_empty() =>
            {
                self.polish = Polish::WaitingFirst;
                self.arm(Stage::PolishFirst, self.last_now, 1200);
                self.arm(Stage::PolishTotal, self.last_now, 4000);
            }
            Event::PolishDelta {
                base_revision,
                text,
            } if base_revision == self.revision
                && matches!(self.polish, Polish::WaitingFirst | Polish::Streaming)
                && !text.is_empty()
                && text.capacity() <= MAX_TEXT.saturating_sub(self.text.capacity()) =>
            {
                self.disarm(Stage::PolishFirst);
                self.polish = Polish::Streaming;
                self.polish_preview = text;
            }
            Event::PolishCompleted {
                base_revision,
                text,
            } if base_revision == self.revision
                && matches!(self.polish, Polish::WaitingFirst | Polish::Streaming) =>
            {
                if text.trim().is_empty() || text.capacity() > MAX_TEXT {
                    self.fallback();
                } else {
                    self.text = text;
                    self.revision += 1;
                    self.polish = Polish::Completed;
                    self.polish_preview = String::new();
                    self.disarm(Stage::PolishFirst);
                    self.disarm(Stage::PolishTotal);
                }
                out.push(Action::Unlock);
            }
            Event::PolishEof if matches!(self.polish, Polish::WaitingFirst | Polish::Streaming) => {
                self.fallback();
                out.push(Action::Unlock);
            }
            Event::EditorChanged | Event::Cancel => {
                self.revoke();
                self.lease = None;
                // Applying remains Applying until an observation (possibly Unknown).
                if self.operation.is_none() {
                    self.host = Host::Detached;
                }
                out.extend([
                    Action::StopCapture,
                    Action::CancelAsr,
                    Action::CancelPolish,
                    Action::Unlock,
                ]);
            }
            _ => {}
        }
        out
    }
    fn valid_lease(stamp: Stamp, lease: &EditorLease) -> bool {
        lease.editor_epoch == stamp.editor_epoch
            && lease.range.start <= lease.range.end
            && lease.selection.start <= lease.selection.end
            && lease.expected_source.capacity() <= MAX_TEXT
            && lease.range.end - lease.range.start == lease.expected_source.chars().count()
    }
    /// Trusted HostEditor adapter ONLY, on a fresh explicit confirmation gesture, after reading
    /// and validating the original target. Allows edited drafts to use a new context lease without
    /// restoring old SDK authority or rebinding an old session to a different editor.
    pub fn renew_lease_for_confirmation(
        &mut self,
        stamp: Stamp,
        revision: u64,
        lease: EditorLease,
    ) -> bool {
        if !self.publishing
            || self.operation.is_some()
            || stamp != self.stamp
            || revision != self.revision
            || !Self::valid_lease(stamp, &lease)
        {
            return false;
        }
        self.lease = Some(lease);
        true
    }
    /// Explicit user confirmation only. This prepares, but does NOT authorize platform dispatch.
    /// Adapter must revalidate the lease and call begin_effect immediately before the host call.
    /// Once prepared, even Rejected/Unknown cannot be retried in this session. No Send exists.
    pub fn confirm(
        &mut self,
        operation_id: u64,
        revision: u64,
        current: &EditorLease,
    ) -> Option<HostEffect> {
        if !self.publishing
            || self.operation.is_some()
            || revision != self.revision
            || self.text.is_empty()
            || self.lease.as_ref() != Some(current)
        {
            return None;
        }
        let effect = HostEffect {
            cleanup: [
                Action::StopCapture,
                Action::CancelAsr,
                Action::CancelPolish,
                Action::Unlock,
            ],
            operation_id,
            stamp: self.stamp,
            base_revision: revision,
            lease: current.clone(),
            text: self.text.clone(),
        };
        self.revoke();
        self.operation = Some(operation_id);
        self.host = Host::Pending;
        Some(effect)
    }
    /// Claim the prepared operation at most once on the serialized host-edit queue, after live
    /// lease validation. Cancel/editor change before this boundary revokes dispatch. Cancellation
    /// after it cannot undo a platform call; acknowledge its actual/unknown result instead.
    pub fn begin_effect(&mut self, operation: u64, current: &EditorLease) -> bool {
        if self.operation != Some(operation)
            || self.host != Host::Pending
            || self.lease.as_ref() != Some(current)
        {
            return false;
        }
        self.host = Host::Applying;
        true
    }
    /// An accepted platform call is NOT Verified: use Unknown unless the original target was
    /// actually observed. After process death recover text only, never replay this effect.
    pub fn acknowledge(&mut self, operation: u64, result: Host) -> bool {
        if self.operation != Some(operation)
            || self.host != Host::Applying
            || !matches!(result, Host::Verified | Host::Rejected | Host::Unknown)
        {
            return false;
        }
        self.host = result;
        true
    }
}

#[cfg(test)]
mod tests;
