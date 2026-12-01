# Capture-time Android insertion

`insertion::make_inserter()` returns the Core `TextInserter`. Its `capture_target` freezes an opaque Java token before Core context/credential awaits. Even failed capture returns a frozen failing adapter: `begin` never recaptures a new focus. Preparation is deferred to stop and is final-only; streaming, composition and clipboard copy are unavailable. MAIN and IME must keep `insert_text=false`; ordinary overlay uses `true` and `Undecided`, while quick-note Core finalization does not insert.

## Parent integration

- Declare `pub mod insertion` and install `deps.text_inserter = insertion::make_inserter()`.
- Keep JNI class/method names for `com.openless.app.mainui.capture.NativeCapturedInsertion`.
- Register `NativeCapturedInsertionReceiver` non-exported with **the same `:accessibility` process as the existing accessibility service**. Never export it or add a public action filter.
- No new context/JNI helper or Cargo dependency is required. Calls reuse `context::{reject_main_thread,with,class}`.

`capture(): String` returns only an opaque UUID; `finish(token,text): String` returns `success` only after the existing accessibility replacement verifies the resulting field; `abort(token)` removes the token without writing. These are worker-only IPC client methods. Field source text remains in the accessibility process and is never Rust host context, LLM prompt or log data.

## Target safety

The service captures a node plus generation/package/window/focus/value/selection. Native strict capture additionally requires a known input type, editable node, non-password node/type and a non-application target. Final replacement repeats strict checks and the existing complete fingerprint/node match immediately before `ACTION_SET_TEXT`. It does not move focus, paste into a newly focused editor or write the clipboard. Shizuku is not used.

A Rust RAII token lease spans the frozen adapter, never-polled `begin`, insertion session, never-polled `finish`, and any submitted blocking worker. Last-owner Drop schedules UUID abort through the captured Tokio Handle, never synchronous UI-thread IPC. Cleanup submissions are bounded to64; failed/no-runtime/shutdown scheduling uses the Java TTL fallback. Explicit abort is idempotent; a blocking finish retains its lease until the platform effect returns, so dropping an awaiter cannot clear/retry an in-flight write.

The opaque table is bounded to64 entries. Production installs a main-Looper deadline for each five-minute TTL; expiry actively removes the entry and releases the matching strict service generation even when no later capture occurs. Abort, clear and every finish outcome likewise cancel timers and release the underlying captured node/source references. Release is bound to the originally observed service instance and exact strict generation, never the current global service, so an old UUID cannot clear a new target. Service interrupt/unbind/destroy notifies a native-only optional shared cleanup seam; shared legacy builds retain null without any dependency on native UI classes. Both process restart and service-instance replacement make old tokens unusable, including when the service's numeric generation restarts. JVM reference release does not claim secure physical memory overwrite; OS process suspension or a blocked main Looper can delay deadline execution. Every token is consumed before an attempted replacement. Timeout/rejection/unknown outcome never triggers a second write or fallback. Abort before finalization performs no editor action. A submitted platform write cannot be rolled back by canceling a waiting Rust future.

The existing selection helper replaces an entire field when the captured selection is a caret. For ordinary insertion, the adapter sends `captured-prefix + dictated-text + captured-suffix` in that case. For a nonempty captured selection it sends only the dictated text, allowing the existing service to preserve the rest of the field. UTF-16 boundaries are checked and split surrogate pairs rejected.

## Validation boundary

Nine Rust fake-target tests exercise frozen failed capture, single-shot/concurrent finish, abort/no-write, failed/unknown outcome no retry, no streaming, no clipboard fallback, and asynchronous cleanup for dropped frozen targets, never-polled begin futures and abandoned sessions/finish futures. Fifteen Kotlin fake-platform tests exercise caret/selection preservation, emoji boundaries, malformed targets, field type/password rejection, expiry/capacity, abort, service replacement and failure consumption, plus idle scheduled expiry, underlying release, old-generation/late-timer isolation, lifecycle clear and failed-finish cleanup. Parent runs Kotlin/full Cargo/Android validation after module/manifest integration. No device, permission, actual editor, clipboard, accessibility action, provider request or OEM atomicity is claimed by these tests. Accessibility offers no general cross-process transactional edit; a destination can change after the last observable check, and unsuccessful post-action verification is deliberately an error/unknown rather than a success or retry.
