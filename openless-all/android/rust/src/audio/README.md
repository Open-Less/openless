# Native Android recorder port (task 36)

This module is not an end-to-end recording, ASR or overlay acceptance result.
It only provides the Core `AudioRecorder` / `ActiveRecording` /
`RecordingArchive` adapter. The actual `AudioRecord` branch must be compiled for
Android by the parent host and exercised on a permitted real-device session in
later validation. `readyForDistribution` must remain false while other required
ports are unimplemented.

## Parent contract

```rust
make_recorder(
    data_root: PathBuf, // Context.filesDir/OpenLess, NOT Context.cacheDir
    authorize: Arc<dyn Fn(SessionId) -> Result<(), BackendError> + Send + Sync>,
    fault: Arc<dyn Fn(SessionId, BackendError) + Send + Sync>,
    released: Arc<dyn Fn(SessionId, Result<(), BackendError>) + Send + Sync>,
    unopened: Arc<dyn Fn(SessionId) + Send + Sync>,
) -> Arc<NativeRecorder> // Implements Core AudioRecorder; coerce to Arc<dyn AudioRecorder> as needed.
```

There is no default successful authorization callback. The host must bind the
real originating user/session identity and microphone foreground-service
eligibility before enabling a voice UI action. A simple permission bit does not
prove while-in-use eligibility: Android's documentation explicitly warns that
`checkSelfPermission` can return granted even though a background microphone
foreground service cannot be created. The module additionally checks
`RECORD_AUDIO` at its actual JNI dispatch, but never asks for permissions or
starts an Activity/service itself.

The fifth mandatory `unopened(session)` callback is direct recorder evidence of
**no native object construction**, for the host's exact no-resource settlement
path. It is never inferred from a generic Core error, no started frame or stop
request. `StartReceipt` atomically excludes it from the typed resource-release
receipt for the same attempt:

| Start outcome | Receipt |
|---|---|
| Invalid plan/root or early authorizer rejection | unopened once |
| Actual recorder future dropped before its first poll | unopened once; no worker exists |
| Pending future canceled before worker claims opening | unopened once; later claim/open is blocked |
| Worker canceled at known preconstruction check | unopened once; no later allocation |
| Record::open failed before attempting the SDK constructor | unopened once |
| SDK constructor invoked but throws/yields no confirmed cleanup | typed released Err/quarantine, not unopened |
| Record::open returned any acquired/partial object | typed released Ok/Err only |
| Blocking open still unresolved | no early unopened; wait for actual outcome |
| Claimed setup panicked and allocation/cleanup state is unknown | typed released Err/quarantine, not unopened |
| Returned ActiveRecording stopped or timed out | no unopened; real cleanup result only |

An independent acquired flag makes missing/poisoned cleanup state after object
construction an unknown typed error, not a false no-resource proof. The async
start future owns the whole cancellation guard even when never polled; once a
worker has claimed OPENING, cancellation alone cannot assert no allocation.
Callbacks are panic-contained and one-shot, not automatically retried.

`NativeRecorder` exposes `acknowledge_host_settled(session)` for the parent to
call **after its registry actually settled the exact unopened or SDK-release-Ok
receipt**. The parent may retain a Weak recorder handle. The ledger never holds
a lock across a callback, so acknowledging reentrantly is supported. Until that
host acknowledgment, active/unknown identities remain pinned. A typed release
error is not eligible for acknowledgment or recycling.

Confirmed, host-settled identities move to a 256-entry completed tombstone cache;
only that cache is pruned. A separate 256-entry active limit fails closed when
owners really remain unsettled, rather than accumulating infinite memory. Normal
settled sessions can run indefinitely beyond the tombstone limit; they do not
permanently exhaust a 4096-recording quota. Duplicate active/unknown/retained
completed sessions reject **without** issuing another resource receipt that could
settle the first attempt. Core/host session IDs must never be reused. After an old
completed tombstone is pruned, the authoritative parent admission authorizer must
still reject that old ID, and a late unopened event must not mutate an already
terminal parent session or another owner's lease.

An active-table capacity rejection occurs before a new StartReceipt/worker and
carries a narrow native-port source marker. Only RootObservedRecorder may use
`NativeRecorder::rejected_before_attempt(&error)` on the **direct error from this
NativeRecorder.start** to settle a rejected fresh admission. It is not a generic
Core error classifier, cannot be inferred by message strings and must never scan
provider/Core errors. Duplicate or poisoned-ledger rejection deliberately lacks
that proof. This avoids pretending a duplicate active session has no resource.

The `fault` callback must route to that session's Core
`report_recording_fault`, not cancel a global unrelated recording.

The mandatory `released` callback is a separate session-owned lifecycle signal,
carrying `Result<(), BackendError>` rather than an unconditional completion bit.
For an opened record it fires at most once after actual teardown calls return.
`Ok(())` requires every owned Android effect and AudioRecord SDK `release` call
to succeed; only then does the owner gate clear. A JNI exception or unavailable
JVM yields `Err`, and the process-wide gate remains **quarantined even after the
Rust owner is dropped**, blocking new capture. The parent must not demote a
microphone foreground service on that error. Missing cleanup confirmation also
fails closed. This is SDK-confirmed release, not proof of physical OEM hardware.

A stop request, three-second stop timeout or blocked OEM release cannot issue a
success signal. Platform-open errors carry a distinct partial-cleanup result:
when a native object was acquired, that typed lifecycle callback is delivered
before startErr; errors before object construction do not pretend an object was
acquired/released. Initial preflight/authorization rejections likewise have no
resource-release callback; they use the separate exact unopened callback. Abandoned startup still cleans only its own archives, and
emits the verified teardown outcome rather than inferring release from Core's
terminal state. Failed GlobalRef setup explicitly clears the pending exception
only to clean the owned local object; a failed cleanup remains an error/quarantine. Progress uses
Core's existing `RecordingProgressSink` and genuine normalized PCM level. It
never fabricates silence, samples, a waveform, ASR completion or successful
permission state.

## Dependencies and platform integration

Uses the already-present `jni`, `openless-core`, `futures-util`, `tokio`,
`serde_json` (only the narrow rejection marker) and Rust standard library. No Tauri, Coordinator, cpal, a second JNI context registry or
new UI protocol. JNI uses `crate::context::with` and its Application/JVM; the
parent owns context registration and background dispatch. `hound` was considered
but is not used by this implementation; the parent can remove it if no other
port needs it.

The native read loop uses mono PCM16 at 48 kHz, 960-sample nonblocking reads and
real session-scoped Android AEC/noise-suppressor/AGC settings, matching the legacy
Android capture path. It enforces the legacy five-second first-PCM and three-second
subsequent-PCM deadlines rather than synthesizing zeros for an inactive source.
Authorization and RECORD_AUDIO are rechecked immediately before startRecording,
after potentially slow effect construction; the system remains the final authority. A separate bounded 32-frame queue feeds processing;
overflow is a fatal error rather than unbounded allocation or silent sample
loss. Processing uses Core `AudioProcessor` to produce canonical 16 kHz mono
signed-16 little-endian PCM. Its terminal tail is delivered before finalization.

A process-wide capture owner remains held through actual AudioRecord/effect
release, including slow OEM teardown. Cancelling a pending startup sets a stop
flag through an async-lifetime guard even when a blocking constructor is still
running. Because the blocking startup receiver can outlive the async future, an
explicit acceptance handshake is required before PCM delivery: cancelling the
future drops its unique acceptance sender, and the worker removes only its own
unaccepted processed/raw archives. A handoff timeout likewise cleans those owned
files. Once an ActiveRecording has been returned, ordinary stop is not treated as
an abandoned startup and does not delete its archive.

Dropping/consuming an active handle requests stop. `stop` awaits the worker off
the UI thread with a bounded three-second wait; a timeout reports pending teardown
and does not pretend the microphone resource was released. Runtime read/processing
faults reach a session-bound, atomic-once fault route before potentially blocked
OEM release; the same error cannot publish duplicate callbacks after finalization.

## Archive compatibility

Existing paths are preserved:

- `OpenLess/recordings/<session UUID>.wav`
- `OpenLess/quick-notes/recordings/<session UUID>.wav` for quick-note/undecided
- `<session UUID>.raw.wav` only when retaining both processed and raw versions

Raw-only retention stores raw canonical PCM in the primary `.wav`, as documented
by legacy `ArchiveTargets`. It does not leave a primary filename missing merely
because processing retention was disabled. A required archive must have its
canonical primary enabled or start fails; optional debug archive creation failure
returns no archive capability rather than inventing an available file.

The writer creates canonical 44-byte RIFF PCM16 mono/16 kHz WAV files. This
matches Core `canonical_archive_pcm_len` and
`read_canonical_archive_pcm_range`, used by legacy `TauriRecordingArchive` for
range reads. Headers are refreshed under the same lock as PCM writes so live
range reads can validate current file size. This is **not a general WAV parser**:
legacy arbitrary imported WAVs with extra chunks/other sample formats still
need Core's appropriate general decode/import path. The module does not enumerate
or rewrite existing archives, and does not claim imported-float-WAV compatibility.

New file creation is exclusive and rejects non-UUID-shaped path components.
Promote/demote use non-overwriting link/unlink inside the same data root; reads,
writes, relocation and discard share a lock. It does not delete another existing
session on collision. Discard is repeatable, stops accepting archive writes and
removes only the exact owned processed/raw paths. Core range helpers reject
unaligned or beyond-EOF ranges rather than silently clamp.

## Explicit remaining limits

- Named input-device selection, playback mute guard and far-end/output-reference
  capture are not ported. Requests for these features fail `Unsupported`; they
  are not silently ignored. Android's own selected hardware AEC is independent.
- This module does not implement ASR/model dispatch, insertion, keyboard/overlay
  control or provisional desktop hotkey capture. Core's default provisional path
  remains Unsupported, as in legacy Android.
- Archive retention/count pruning is not ported here. No task execution or test
  deleted user archives; a future host-wide lease-aware prune must avoid active
  files and permanent quick-note recordings before distribution readiness.
- No real microphone, AudioRecord construction, foreground service, user files,
  device, permission request or playback was exercised by task 36.

## Evidence

The isolated scratch harness includes the real production module and Core,
without calling the Android branch on host. Thirty-seven tests cover canonical header
and range bounds, collision/traversal rejection, processed/raw relocation, latched
write failure, actual PCM normalization/zero-vs-nonzero level, required archive
policy, unsupported options, denied authorization, cancellation/acceptance/timeout
ownership, first/subsequent PCM deadlines, concurrent fault-once/session routing,
blocked native Drop-before-release-callback ordering, release-session isolation,
SDK-release failure retaining the production owner gate, missing-confirmation
failure, successful gate release and rejection-before-acquisition gate recovery.
The no-resource extension adds real recorder-future never-polled/early-failure
checks, pending cancellation versus late opening, unknown blocking open,
preconstruction cancellation, uncertain partial-cleanup classification,
concurrent mutually exclusive receipts, setup panic quarantine and callback panic
no-retry cases. Per-recorder duplicate/ledger tests also cover concurrent single
claim, constructor-MayAcquire failure, explicit host-ack retirement, 768 settled
recordings through the 256-entry completed cache, retained active/quarantined IDs,
source-specific before-attempt rejection and callback reentrant acknowledgment.
Host mock tests do not exercise actual JNI permission or AudioRecord. Latest
combined task47 output is `task47-tests.log` in the scratch harness directory.

Scratch location:
`/data-win/openless-cache/agent/scratch/android-audio-native-port-tests`

Actual Android-target compile/check belongs to the parent integration after
`mod audio` is connected; host mocks alone do not validate JNI signatures or
Android runtime behavior.

## Authoritative sources

- https://developer.android.com/reference/android/media/AudioRecord
  (`READ_NON_BLOCKING = 1`, `RECORD_AUDIO`, recording-state lifecycle)
- https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
- https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions

Existing code inspected: `src-tauri/src/recorder/android_capture.rs`,
`recorder.rs` (`ArchiveTargets` and WAV writer), `core_adapters.rs`
(`AudioRecorder` / `RecordingArchive`) and Core `audio.rs`, `ports.rs`,
`dictation_context.rs`. The new code extracts that Android contract rather than
copying the entire desktop app or introducing a fake Tauri shim.
