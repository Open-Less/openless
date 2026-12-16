# P1 concurrency/safety validation

Branch: `feat/linux-compat-and-ask`. Local-only work; no push and no changes to
`feat/linux-qt-host`. Network interruption checkpoints are retained rather than
rewritten. Implementation boundaries: `p1-concurrency-safety.md`.

Final commands executed successfully:

- `cargo test --offline --manifest-path openless-all/app/Cargo.toml -p openless-linux-host -p openless-linux-runtime`
  - Host unit suite: 256 passed, 5 ignored.
  - Host integration suites: 8 passed, 4 ignored.
  - Web suite: 82 passed, none ignored.
  - Total top-level cases: **346 passed, 0 failed, 9 ignored**. Private-bus child
    fixture output is not double-counted. Ignored cases retain their existing
    hardware/network/desktop requirements; none were newly disabled for this work.
- `npx tsc --noEmit` from `openless-all/app`: passed.
- `npx tsx src/lib/httpBridge.test.ts`: passed.
- `npx tsx src/lib/ipc/voice-edit-session.test.ts`: passed.
- Fcitx addon build and `ctest --test-dir openless-all/linux/fcitx5-plugin/build --output-on-failure`: 2 passed.
- `bash -n openless-all/linux/scripts/openless`: passed.
- `git diff --check`: passed.

Controlled race coverage includes:

1. Voice Edit pending work/snapshot/revoke/cancel, late result vs. new generation,
   dropped waiter and revoked native dispatch claims.
2. RemoteDesktop pause-before-publication and pause-during-token-write vs.
   suspend/forget, deletion drain ordering and fresh-generation admission.
3. Secret read/unlock completion after lock; queued vs. admitted writes;
   synchronous lock drain and unknown outcome for already-admitted mutation.
4. Hung/noisy pactl/wpctl-style processes, descendants retaining pipes, nonzero
   exit, bounded output and successful metadata output.
5. Native stream guard vs. mere stop flag, close-ack wakeup, inhibitor FD lifetime,
   deadline release independently of Host callback completion and logind budget.

CLI recording presentation remains external: `ctl events --json` is the hook
surface; no built-in recording/transcribing indicator or `ctl tui` implementation
remains. Explicit scripted control commands are unchanged in purpose.

No test claimed real kernel-driver/suspend/Portal/Flatpak acceptance. A native
mutation already dispatched cannot be rolled back by cancelling its waiter, and
a stuck driver cannot be made to acknowledge close by a userspace timeout. The
implementation reports these boundaries instead of silently replaying effects or
restarting old recordings.
