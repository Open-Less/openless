# Linux P1 concurrency, revocation and bounded sleep shutdown

Implemented locally on `feat/linux-compat-and-ask`; no push or old-branch update
is part of this work. This document records the commit/revoke boundaries rather
than claiming that asynchronous native effects can be rolled back.

## 1. Voice Edit: state locks never span ASR/model/native IO

`web/src/voice_edit.rs` keeps only short local transitions under a synchronous
state mutex. It moves the active session into an operation, captures an epoch
and cancellation token, and exposes a pending snapshot while work runs outside
the lock. ASR, model planning, recording startup and blocking text writes cannot
hold the snapshot/revoke mutex.

Revoke advances the epoch and cancels pending work immediately. Cleanup of Core
recordings and selection tickets is queued, not awaited by the login1 observer.
Recording/selection leases also clean up late native startup handles and dropped
waiters. Each selection session owns an independent runtime: a late old capture
cannot overwrite the runtime of a new session.

Publication checks both the operation epoch and pending identity. Stale model
results cannot re-install a session or draft. A queued native operation must
claim its still-current generation before dispatch; AT-SPI checks this after
field/focus validation. Already-claimed native effects are not fictitiously
undone: cancellation reports OutcomeUnknown and never replays them elsewhere.
Cancel works even while another action is pending; initial capture without a
published session ID can also be revoked/closed safely.

Controlled tests pause work, request snapshots/revoke/cancel, deliver late results,
drop waiters and verify that new generations survive and old write claims fail.

## 2. RemoteDesktop: one serial grant commit protocol

Preparation only obtains a Portal session and an opaque candidate restore token.
It does not write the vault. Token persistence and session publication execute in
the same serial commit protocol used by forget/delete.

Suspend invalidates the generation under the publication state mutex and retires
the current session without waiting for vault IO. Publication checks that same
generation while holding the same state mutex. Thus revocation cannot fit between
a final check and installing the old live session.

Forget marks the protocol as draining, invalidates outstanding authorizations and
prevents another authorization from beginning until deletion completes. If an
old write was already admitted, it completes under the serial barrier, is rolled
back when its generation is stale, and precedes the final delete. Portal token
writes/deletes no longer use the detached credential timeout wrapper: returning
from that wrapper must not be confused with completion of its physical worker.
A revoked prepared session is closed through owned cleanup.

Tests pause token writes and publication, race suspend/forget with completion,
assert no session/token resurrection, and verify a fresh generation can proceed.
Tests use private fake token storage, not the user's Portal or wallet.

## 3. oo7 lock: immediate revocation plus a physical mutation barrier

The unlocked vault is paired with the ticket that authorized it. A new ticket
cannot accidentally bless an old Arc during lock cleanup. In-flight reads are
cancelled and their results undergo an epoch check at the serial completion
boundary; stale secret values are dropped, not returned.

Writes/deletes validate their ticket before entering the physical mutation and
remain under the barrier until oo7 has finished the operation/atomic rename.
`lock()` invalidates first, then drains mutations before dropping the vault and
returning. Queued old writes never execute. An already-admitted write may have
committed **before lock returns**; it cannot be rolled back by dropping a future.
Its caller receives OutcomeUnknown, not a misleading success or retry directive.
No admitted writer can silently land after the completed lock barrier.

Lifecycle code uses a movable lock drain: authority is revoked immediately, but
the observer does not wait on secure storage. New unlocks are refused while that
drain is pending. Late Secret Portal unlock results cannot republish the vault.

Tests cover paused physical writes, queued writes, late read/unlock completion,
barrier ordering and the existing encrypted-file/wrong-key protections.

## 4. Audio discovery subprocess limits

`capabilities.rs` uses the existing bounded process-group probe for all pactl/
wpctl calls. Each call has a 250 ms deadline. Output caps are 1 MiB for source
listing, 4 KiB for the default source and 64 KiB for wpctl inspection. Stderr is
not accumulated. Failure, overflow or timeout falls back to conservative unknown
metadata rather than removing unverified microphones.

The probe kills/reaps its process group, including descendants holding stdout
open. Tests cover hung commands, noisy stdout/stderr, inherited pipes, nonzero
exit and a valid result. These bounds apply to external commands, not a promise
that every vendor's native CPAL device-enumeration implementation is bounded.

## 5. Desktop-only logind sleep delay inhibitor

The desktop observer acquires an owner-pinned login1 `Inhibit` lease for sleep in
`delay` mode, without introducing an interactive authorization loop. Missing
logind, denied inhibition or unsupported properties are non-fatal. CLI observers
do not request an inhibitor or wait for desktop startup readiness.

On PrepareForSleep, admission is fenced and native stop flags are set first.
The inhibitor FD moves to an independent deadline worker before Host callbacks
run. It is retained while waiting for native stream-owner guards to confirm
closure, then released. A stop flag alone is **not** a close acknowledgement:
the guards live on the stream-owning threads and drop only after native stream
teardown. Microphone, provisional/meter capture and AEC reference threads are
covered.

The budget is at most two seconds and leaves 250 ms of the advertised logind
maximum; an unavailable maximum uses a conservative 500 ms budget. A stuck Host
callback cannot extend the FD lease. Timeout releases the inhibitor, reports the
missing acknowledgement and keeps capture fenced; it never falsely reports that
a stuck driver closed. Wake reacquires a lease for the next sleep. No old stream
is restarted.

ASR/models, secure storage, monitor joins and full Ask cleanup are not on this
native-close wait path. Delayed Core cancellations carry the captured session
ID; selection cleanup and recovery probes are generation-scoped. Ask admission
stays closed until its queued lifecycle cleanup drains.

Tests hold a native guard after stop, check close acknowledgement on guard drop,
observe FD lifetime, enforce timeout even without callback completion and check
server-budget limits. Existing private-bus owner-rebind tests remain enabled.

## CLI policy

Recording presentation is external. `openless ctl events --json` remains flushed
NDJSON for hooks; scripted control commands remain available. The legacy built-in
`ctl tui` dashboard and its launcher/help entry have been removed. A direct old
`tui` invocation returns a usage error pointing to the event stream. No terminal
recording meter, spinner or indicator is added.

## Verification

```sh
cargo test --offline --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime
cd openless-all/app && npx tsc --noEmit
# repository root:
git diff --check
```

Race tests use channels, cancellation notifications, fake storage and private
FDs, not live desktop permissions or secrets. Real suspend/driver/Portal/Flatpak
acceptance remains separate. No hard userspace deadline can guarantee a hung
kernel/vendor driver will tear down; the implementation distinguishes confirmed
closure from timeout and preserves the no-replay/no-restart safety boundary.
