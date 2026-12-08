# Linux first-batch host integration

## Implemented boundaries

- `host/src/session_lifecycle.rs` observes the system-bus login1 owner and the
  session returned by `GetSessionByPID` (or a UID-verified inherited
  `XDG_SESSION_ID` for desktop user-service scopes). It listens for `PrepareForSleep`,
  session `Lock`/`Unlock`, and property changes (including Seat.ActiveSession),
  and reconciles Session.Active, LockedHint and PreparingForSleep. Independent
  safety reasons cannot clear one another. Desktop startup stays fenced on
  transport errors, timeouts, missing sessions and failed property/UID validation
  until a newly bound owner/session/UID and complete snapshot are verified.
  Only headless startup with proven absence of both a running and activatable
  login1 can degrade without that snapshot; missing/broken transport is not
  proof of absence. Owner loss always fails closed. Rebinding never revives an
  old capture.
- The process-wide capture fence stops admitted microphone/pre-roll/meter
  streams and rejects new ones while unsafe. Web lifecycle handling revokes
  AT-SPI epochs, cancels Core voice/selection work, discards Voice Edit drafts
  and clears standalone Ask. It never calls stop/transcribe/insert on lock.
  Returning to an active unlocked session reprobes microphones and previously
  enabled accessibility observation, without restarting any old recording.
- Desktop capability discovery now advertises the Linux Voice Edit
  coordinator. Actual AT-SPI target availability remains a runtime check.
  Full-field replacement retains a verified postimage; `revert_voice_edit`
  compares the entire field and caret/selection before a single-use undo.
  Unknown write outcomes cannot be retried or automatically undone. The Linux
  panel exposes undo and listens for state/lifecycle changes.
- The standalone Ask HTTP commands use Core's StandaloneQaService, attachment
  registry, cancellation fence, and the existing Tauri wire encoder/settings
  store. Qt opens `ask-window/index.html?bridge=http` in a separate surface;
  the shared Ask client selects HTTP/SSE on Linux and retains Tauri transport
  elsewhere. Legacy QA remains separate and is not advertised as the new Ask.
- Ask covers current/new/end, snapshot/replay, submit/cancel, manual temporary
  references, picker/image-drop attachments, removal/preview, source opening,
  hide/expand and entry/context settings. Images use Core format/size checks;
  PDFs run in a separate self-exec worker with CPU/address-space limits and a
  wall-clock deadline. Only native-picker-returned paths may be read.
  Attachment jobs cannot republish into ended conversations. Provider errors
  use Tauri's redaction policy before crossing HTTP.
- Ask now has a Linux editor/voice coordinator. `ask_sync_editor` validates the
  conversation, mount/editor IDs, monotonic revision, caret and focus epoch;
  `ask_ack_voice` claims each matching transcription once. Core's dedicated
  Ask capture owns the microphone/ASR, archives nothing and never submits chat
  or inserts a dictation result itself. Early stop, cancelled startup, late
  handles, silence/fatal events and native-thread cleanup are fenced. Explicit
  voice retry revokes an unacknowledged old delivery after a lost connection,
  rather than leaving the microphone blocked or inserting a late duplicate.
- The QA shortcut opens standalone Ask, capturing an external target before Qt
  takes focus. Its auto-voice preference starts capture only after a current
  editable composer acknowledges readiness. Inside Ask, the normal dictation
  shortcut follows Toggle/Hold/Auto semantics and releases cannot fall through
  to ordinary dictation after focus loss. Capsule stop/cancel is session-bound.
- Qt supplies sequenced native focus heartbeats with a separate parent/child
  secret that is never injected into JavaScript. DOM editor claims alone cannot
  authorize voice or writeback. Blur, hide, session changes, expired heartbeats,
  shutdown and login lifecycle changes invalidate pending work.
- Explicit hotkey invocations capture a Fcitx or AT-SPI write target. Model
  output reaches only that frozen target after a current Core write claim.
  Fcitx `CaptureAskTarget` / `CommitAskTarget` compare native surrounding text
  and cursor/anchor, enforce sensitive-field barriers and consume the write
  permit before dispatch. `AskTargetStatus` must then observe the expected
  postimage; dispatch alone is not reported as Written. AT-SPI verifies the complete frozen field and performs one
  bounded, verified mutation. An unknown receipt is terminal, never retried or
  pasted elsewhere. The existing ordinary-dictation insertion contract is not
  weakened to implement Ask.

## Explicit remaining limits — not full platform parity

- Linux browser-tab/selection and voice-history context readers are not wired
  to invocation-scoped verified providers. Their grant interfaces return
  Unsupported rather than persisting false grants. App-context permission is
  stored, but without an external invocation capture the model receives an
  unavailable foreground-app fact, not the Ask window's metadata.
- Native voice/writeback currently requires the Qt focus-proof path. External
  diagnostic browsers and other shells without that proof stay read-only for
  these operations. Opening Ask from the main settings window does not guess
  an external target; invoke the QA shortcut from the intended application.
- Targets are single-use per external invocation. Reinvoke from the intended
  field for another native write. Changed text/caret, no accessible target, an
  old Fcitx addon lacking the new methods, or a denied claim retains the result
  in Ask. Fcitx Insert deliberately refuses an incidental selection rather than
  replacing it; AT-SPI can insert at the frozen caret without deleting it.
- Rebuild both Qt and the Fcitx addon for deployment, and reload the addon through
  the normal user-controlled desktop lifecycle. Tests never restart the user's
  IME or install the compiled addon.
- login1 owner/session rebind is implemented and tested on an isolated D-Bus.
  Desktop sleep delay inhibition and native close acknowledgements are now
  implemented; no automatic microphone restart occurs. See
  `p1-concurrency-safety.md` for deadlines, revocation and commit barriers.
- AT-SPI replacement/undo still depends on the target toolkit exposing a live,
  editable accessible field. There is no Ctrl+A/Ctrl+Z fallback.

## Verification

```sh
cargo test --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-web
cd openless-all/app && npx tsc --noEmit
# from repository root:
git diff --check
```

Rust tests cover independent sleep/lock/active fences, stream admission,
Unicode full-field undo, changed/revoked targets, unknown write outcomes,
stale Voice Edit commands, standalone Ask session turnover, transient reference
revocation, permission persistence/failure, attachment scope and wire privacy.
Additional Ask tests cover editor identity/revision rejection, bounded one-shot
readiness, transcription acknowledgement, routed key releases, stale capsule
commands, sequenced native focus, heartbeat expiry, Unicode native writes,
no-effect claims and unknown receipts. Fake engines exercise the real Core Ask
capture lifecycle, including early stop, hide during startup and cleanup from a
thread outside Tokio. No microphone, credentials, cloud service or user field
is touched. They do not replace desktop acceptance tests.

The Fcitx native input-context contract also exercises background delivery to
exactly the captured context, changed-range rejection, Insert/Replace separation
and single-use tickets:

```sh
cmake --build openless-all/linux/fcitx5-plugin/build -j 2
ctest --test-dir openless-all/linux/fcitx5-plugin/build --output-on-failure
```

Manual acceptance still required on GNOME/KDE, X11/Wayland:

1. Record, then lock/suspend/switch users: microphone closes, no ASR/writeback,
   old target and Ask/reference/attachment IDs become unusable.
2. Unlock/resume: device-change event arrives, fresh target capture works;
   no old stream or write is resumed. Repeat with no system bus/logind.
3. Capture Unicode AT-SPI field, speak an instruction, commit and undo. Change
   text/caret or lock before either write: it must refuse without replacement.
4. Open new Ask, send typed turns and image/PDF attachments, cancel/replay,
   replace/revoke a manual reference, hide transient sessions, open a source.
5. Build Qt with Qt6/WebEngine development files; verify Ask focus, hide and
   expansion on a real desktop. Invoke QA from an external field, speak into
   Ask, acknowledge the draft and submit. Test both native Insert/Replace and
   safe retained results when text/caret/focus changes. Test an unavailable or
   old addon, disabled AT-SPI, and a disconnected native focus heartbeat.
   A Rust or TypeScript pass is not Qt acceptance.

## Suggested subsequent slices

1. Complete real desktop acceptance for Ask/native writeback and add verified
   invocation-bound browser/history context providers independently. Also add
   private-bus login1 integration tests. The editor/voice ownership, guarded
   native writer and hotkey routing are implemented; hardware/compositor
   acceptance remains a release gate, not a reason to claim universal parity.
2. Voice Activation: separately deliver wake-model lifecycle/device ownership,
   suspend/lock privacy gating, bounded buffering and false-wake tests; only
   then add opt-in settings, background startup and soak/power tests.
3. IBus: explicit registration, arbitration and a guarded basic dictation
   commit bridge are now implemented (`modern-desktop-compat.md`). Extend real
   toolkit/preedit coverage and multi-application acceptance next. Do not have
   two IMEs own one insertion session.
4. Wallet-independent credentials: define the threat model and explicit storage
   choices first; add a passphrase-encrypted backend with atomic migration and
   rollback, then CLI unlock/lock and GUI prompts. Never silently fall back to
   plaintext when Secret Service/KWallet is unavailable.
