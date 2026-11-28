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
) -> Arc<dyn AudioRecorder>
```

There is no default successful authorization callback. The host must bind the
real originating user/session identity and microphone foreground-service
eligibility before enabling a voice UI action. A simple permission bit does not
prove while-in-use eligibility: Android's documentation explicitly warns that
`checkSelfPermission` can return granted even though a background microphone
foreground service cannot be created. The module additionally checks
`RECORD_AUDIO` at its actual JNI dispatch, but never asks for permissions or
starts an Activity/service itself.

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
release callback. Abandoned startup still cleans only its own archives, and
emits the verified teardown outcome rather than inferring release from Core's
terminal state. Failed GlobalRef setup explicitly clears the pending exception
only to clean the owned local object; a failed cleanup remains an error/quarantine. Progress uses
Core's existing `RecordingProgressSink` and genuine normalized PCM level. It
never fabricates silence, samples, a waveform, ASR completion or successful
permission state.

## Dependencies and platform integration

Uses the already-present `jni`, `openless-core`, `futures-util`, `tokio` and Rust
standard library. No Tauri, Coordinator, cpal, a second JNI context registry or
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
without calling the Android branch on host. Twenty tests cover canonical header
and range bounds, collision/traversal rejection, processed/raw relocation, latched
write failure, actual PCM normalization/zero-vs-nonzero level, required archive
policy, unsupported options, denied authorization, cancellation/acceptance/timeout
ownership, first/subsequent PCM deadlines, concurrent fault-once/session routing,
blocked native Drop-before-release-callback ordering, release-session isolation,
SDK-release failure retaining the production owner gate, missing-confirmation
failure, successful gate release and rejection-before-acquisition gate recovery.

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
