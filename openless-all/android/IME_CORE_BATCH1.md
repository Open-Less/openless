# Android IME core repair — P1-01 through P1-09

## Behavior

- Tool admission uses a session-local feature override, never a settings write to `ime_actor_enabled` or `ime_actor_pro`. Ordinary actor sessions do not inherit the stored translation capability as an active translation mode. Closing a tool immediately disables translation semantics and invalidates translation/AI work. Temporary tool owners drain/destroy before releasing basic input ownership. Uncommitted tool drafts are exported to the clipboard with an explicit visible notification, rather than silently inserted into the host.
- Loss of editor verification before a write closes the actor safely and returns basic input. The user is told to retry the failed/queued keys and notified about any exported draft. Unknown write outcomes remain quarantined: no automatic replay, fallback write, or duplicate insertion. Editor verification restrictions are unchanged.
- Ordered input no longer competes for 32 lossy permits. Decoder prediction is asynchronous and epoch-checked instead of blocking the write actor for three seconds. A separate accessible error label remains visible even when candidate/tool visibility changes. Diagnostic logs contain exception class/state, not input text.
- Header voice timers have explicit pointer ownership and cancellation. Refresh, panel/session changes, window hide, detach and multi-pointer interruption revoke delayed starts and cancel active hold recordings exactly once.
- T9 repeat has an externally owned cancellation callback that clears pointer, repeat, swipe preview and pending-layout state. Full keyboard repeat checks visibility and cancels on multi-pointer interruption. The service cancels interactions synchronously when hiding or switching pages, before asynchronous window callbacks.
- Canceling legacy swipe deletion restores the original selection direction, only while the same connection/document still match. It is not a post-deletion undo operation.
- Emoji/literal insertion always serializes through the legacy Pinyin controller (including when its UI snapshot is behind queued keystrokes). Composition commits before the literal; engine/editor state is reconciled by the existing commit/ack path.
- A same-target `restartInput` finishes the visible editor composition before invalidating the old decoder session. This batch chooses **clean confirmation of the visible preedit**, not reconstruction of unconfirmed Rime candidates. Restart across an uncertain target never clears composing text through a newly wrapped connection.

## Verification (2026-12-09)

- Host JNI: `cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml -j 2`, using the inherited `CARGO_TARGET_DIR` unchanged.
- Android: `:app:testDebugUnitTest :app:assembleDebug :app:compileReleaseKotlin` passed. **116 classes / 914 tests, zero failures, errors or skips**. `IME_LIVE_JNI_LIBRARY` pointed at the newly built host JNI library.
- Added behavior regressions cover the real Header and panel, delayed/active/multi-pointer voice cancellation, both delete layouts through service hide/window hide, closing translation, immutable normal-engine preferences, independent error visibility, 96 queued keystrokes, loss of editor capability, reversed-selection cancellation, emoji through the real panel/service/controller/editor pipeline, and actual same-target input restart. The Pinyin controller test substitutes only its native request boundary; the real controller queue and editor writes run.
- APK packaging reused the existing verified native stage (this batch changes no native sources), with the existing explicit local-debug-acceptance gate. Debug acceptance is not a production readiness claim.
- Direct streamed install to `192.168.1.24:5555` succeeded with `adb ... install -r`. The first attempt correctly rejected a different local default debug key; rebuilding with the existing `ANDROID_USER_HOME=/data-win/openless-cache/android-user` key matched the installed application. No uninstall or app-data reset.
- No AOCI invocation, no `CARGO_TARGET_DIR` override, and no APK copied into `/data/`.
- Installation is verified; this does not claim a manual on-device keyboard interaction acceptance run.
