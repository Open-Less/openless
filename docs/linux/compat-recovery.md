# Linux compatibility recovery and desktop APIs

This batch follows the independent Linux API audit. It extends existing host
adapters rather than adding input-device privileges or synthetic text injection.
The local branch is `feat/linux-compat-and-ask`, based on fetched `origin/beta`
`df1f4e47` (including PR #1446). The preceding lifecycle/Voice Edit/Ask work is
preserved in local commit `7b6e2f33`. Nothing is pushed by this workflow.

## P0 recovery boundaries

### login1

- Watch the bus's `NameOwnerChanged` and periodically verify the pinned owner.
  Old owners that remain connected cannot continue supplying session authority.
- On loss, stop capture and revoke text targets/Ask/voice work. Reconnect the bus,
  resolve this process's session (or UID-verified inherited session), subscribe
  to the new owner and verify a complete snapshot before clearing the loss gate.
- Sleep, lock and inactive-session reasons remain independent. Rebinding to a
  locked/inactive session stays fenced. Old recorder stop flags and old target
  generations remain revoked after a successful unlocked rebind.
- An initially absent login1 remains non-fatal for headless installations. The
  observer keeps retrying; status events distinguish unavailable/recovering.
- A private-bus test replaces the login1 owner while the former owner stays
  connected, then verifies lock/unlock and that only a new capture is admitted.

### Clipboard

- Cache a recoverable worker, not `OnceLock<Option<Service>>`. Initialization
  failures and exited workers permit another connection attempt, throttled to
  once per second. A live generation is reused rather than repeatedly spawned.
- Receipt tokens carry a worker generation. Ownership checks/restores cannot
  apply a prior worker's receipt to a replacement session. Observed revisions
  use a process-monotonic clock so a restarted native revision cannot hide a
  new external clipboard change from the references collector.
- Requests are never replayed into a new generation. A dispatched mutation with
  no verified receipt returns OutcomeUnknown, not permission to try another
  writer. Native Wayland/X11 availability and toolkit restrictions still apply;
  this batch does not add a GNOME background clipboard privilege. The subsequent
  dual-stack implementation prefers ext-data-control; see `modern-desktop-compat.md`.

### GlobalShortcuts Portal

- Monitor owner loss, transport loss, Closed and ShortcutsChanged. Bounded owner
  reconciliation also catches lost signals; authorization requests reject stale
  owners instead of waiting out the full consent timeout or accepting old replies.
- Invalidation cancels a held dictation generation before releasing it, releases
  held translation state exactly once and makes the old session stop claiming
  ownership of accelerators. Stale activations are not replayed.
- Status reports `reauthorizationRequired` and a recovery reason. With no Portal
  restore-token contract implemented, reauthorization is deliberately an explicit
  user action through the existing enable API, not a repeated background dialog.
  Normal user-requested shortcut-capture suspend/resume keeps its existing flow.
- Shortcut capture is refused while either Core dictation or standalone Ask
  owns a recording, so discarding capture-mode events cannot lose its release.

## P1 additions

### MPRIS2

- A recording owns a lightweight media lease. The capture path only queues the
  lease; all service discovery, properties and methods run in a bounded worker.
  A missing session bus/player or unsupported player never blocks recording.
- Enumerate at most 16 MPRIS names, pin unique owners and use Pause (never
  PlayPause) only for Playing players supporting pause/play. Shared leases keep
  overlapping capture ownership from restoring media prematurely. Microphone
  meters do not acquire media leases.
- Only an acknowledged Pause with an observed Paused post-state can permit a
  later Play. Restore requires the same
  name owner, current Paused state, no observed user/track/seek/property change,
  no active recording lease and a safe login lifecycle. Bus failure, owner
  replacement, unknown acknowledgement or user activity abandons restoration.
- MPRIS provides no action transaction ID: an idempotent user Pause that emits
  no event cannot be distinguished from no action. The policy is conservative
  for all observable changes; no playback position/track metadata is logged.

### Niri

- If `NIRI_SOCKET` is present, probe `niri msg -j focused-window` with the same
  250 ms / 1 MiB process bounds as the existing compositor probes.
- Use trusted app-id/PID metadata for routing. Titles are opt-in, never used as
  application identity. Null, malformed, explicitly unfocused, generic or own
  application results return Unknown; no previous window is cached as current.
- This is a focused-window snapshot adapter, not a Niri event-stream cache.

### Notifications

- Reuse `desktop.rs` and `org.freedesktop.Notifications.Notify`. Replacement
  handles are pinned to the notification server's unique owner; IDs are not
  carried across server restarts.
- Wire audio startup/runtime failures, Portal authorization/owner failures,
  copied-only dictation completions and unknown delivery results to static
  notification topics. No transcript, provider error body, key or window title
  can be accepted by the topic API. Native callbacks only enqueue notices.
- The queue is bounded, repeated topics are throttled, absent notification
  services are non-fatal and no service is activated just to send a notice.
  Actions/notification-button business flows are outside this batch.

## Validation and remaining acceptance

```sh
cargo test --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime
cd openless-all/app && npx tsc --noEmit
# repository root:
git diff --check
```

Rust tests cover rebind authority, private D-Bus owner replacement, capture
revocation, recoverable clipboard factories/generations/revisions, ambiguous
clipboard receipts, interrupted shortcut holds, media ownership/restore policy,
Niri parsing and privacy-safe owner-scoped notification replacement.

Hardware/compositor acceptance remains separate: test GNOME/KDE, Niri,
Hyprland/Sway, pure X11 and no-bus/headless installations. Restart login1,
Portal and the compositor/clipboard worker; interrupt a held shortcut; unplug
an active microphone; exercise MPRIS players with manual play/pause/seek and
notification-server restart. Verify that no old recording resumes, no old target
is written, no consent dialog loops and no notification contains private text.
Qt native-window acceptance still requires the Qt6 development/runtime setup.
