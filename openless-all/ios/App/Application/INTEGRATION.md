# Application bootstrap contract

Keep one `ApplicationServices` instance for each open `CoreBridge`. Construct it after the
mailbox and Core open, then await `activate()`. The facade owns the Core voice callbacks;
do not run the legacy AppController voice observer/callbacks alongside it. Legacy stores
and view symbols remain present so frontend migration does not create duplicate types.
Await `shutdown()` before replacing or closing Core (including developer-mode/account
connection changes); it cancels active work, releases capture/models, stops PiP and flushes
the deletion journal before closing the mailbox.

- Forward voice deep links to `handleVoiceDeepLink(_:)` before legacy handling. Staged
  audio handoffs must consume their existing processing command, never start a new mic.
- Forward foreground/background transitions to `handleScenePhaseChanged(isForeground:)`.
  Background deletion flushes use a finite UIKit assertion and an atomic durable journal.
- Bind provider edits to `providers`, content pages to each independent channel's `state`,
  and account UI to `account`. Device flow polling belongs to AccountSyncUseCase; remove
  the old AccountSettingsView Timer subscription when that frontend is replaced.
- `KeyboardVoiceCoordinator.swift` is automatically in the Keyboard target (`sources:
  Keyboard`). AppTests/KeyboardVoiceCoordinatorSource.swift links to that same source,
  so the injected-port tests are included by `sources: AppTests` without extending the
  extension target's dependencies. The coordinator uses Foundation, UIKit and
  OpenLessShared, not WebKit or helpers.
- The temporary `voice.audio.staged.v1` envelope contains session ID, exact UUID `.pcm`
  filename, byte count, sample rate and creation time. PCM lives in `ipc/staged-audio`;
  no API keys or audio-sized SQLite values cross the mailbox. The notification command
  uses `processAudio` when available, otherwise `processTranscript` with no rawText.
  Track A's shared staged-audio contract can replace this local envelope in both adapters.
- The `voice.provider.runtime.v1` companion contains only active provider IDs, types,
  models, pipeline choice and the capability revision. It is written before the capability
  notification and explicitly marks host processing as required, without exporting keys.

The old KeyboardVoiceController remains compiled for compatibility but KeyboardViewController
constructs the new coordinator. Before shipping that wiring, install the new host bootstrap
above; the legacy host does not understand staged audio.

Public AVKit controls playback and the system's PiP window. This implementation requests
a compact capsule and keeps a valid host-clock timebase without idle frame rendering.
AVKit has no public method to force a side-stash gesture; minimal source geometry is not
proof that PiP is hidden. Side stashing, orange-dot release with an active playAndRecord
session, background survival, and ten successive cross-app captures require CI plus device
verification; source inspection cannot establish those system behaviors.
