# Fcitx5 hotkey freeze audit and blind-review P1 fixes

Local-only work on `feat/linux-compat-and-ask`. Root causes below are proven by
source inspection plus the C++/Rust contract tests in this branch; they are not a
claim that every field report has the same single cause.

## Fcitx5 "hotkeys stop working" / "freeze" findings

1. **Lost key-up after modifier release (reproduced).** The addon matched a
   release by re-comparing the *current* modifier mask. Pressing `Ctrl+Space`
   and releasing `Ctrl` first delivered a key-up with states without `Ctrl`, so
   the release never matched and the held/combined latch stayed set. Later
   presses were then treated as release/combined edges instead of new
   generations, which looks like "the shortcut stopped responding".
   Fix: `PressLatch` pairs the release to the **physical key id** of the press,
   independent of modifier state. Covered by `hotkey_match_contract`.
2. **Focus/IC change with a held trigger (reproduced).** `savedIc_`/latch state
   survived focus-out, so a trigger pressed in one window stayed latched after a
   focus switch. Fix: `InputContextFocusOut` cancels and releases the held
   dictation/translation generation, resets style latches and bumps a focus
   epoch. Covered by `input_target_contract` (stale ticket cannot commit).
3. **Synchronous D-Bus work on the Fcitx event thread (reproduced path).**
   The opt-in "synthetic copy" fallback forwarded Ctrl+C and then slept in
   15 ms steps while calling the clipboard addon. That runs inside the addon's
   event callback — the same thread that must deliver the clipboard reply. If the
   reply never arrived the compositor/IME loop stalled for the whole loop, which
   matches "freezes and loses keys". Fix: the blocking path is removed
   (`copySelectionFromClient` never blocks; selection capture uses surrounding
   text or PRIMARY only). Adding new blocking D-Bus here is now prevented by that
   contract test (`copySelectionFromClient` returns empty and never sleeps).
4. **Config parsing could throw inside the event loop (reproduced).**
   `std::stoul` throws `std::invalid_argument`/`std::out_of_range` on manual or
   corrupted `conf/openless.conf` values, and the exception crossed the Fcitx
   callback boundary. Fix: `openless_hotkeys::parseRaw` uses `from_chars`, bounds
   the input length to 10 chars, accepts only full matches, returns 0 otherwise.
   Style-pack counts/ids are clipped (≤128, ≤256 bytes). Covered by both
   contract tests.
5. **Hotkeys not re-registered after the addon restarts.** The listener
   reconnected, but registration state remained "already applied". Fix:
   `host/src/hotkeys.rs` polls the Fcitx owner every 2 s; when the unique name
   changes it re-applies the current `HotkeyRuntimeTarget` via
   `LinuxSettingsRuntime::reapply_hotkeys` (no preference write, no daemon
   restart). Owner loss also emits a `DictationCombined` cancel before the
   synthetic release so an Auto short-press cannot latch a recording.
6. **`commitDictationTarget` blind write.** It previously committed to the ticket's
   `InputContext` without re-checking. Now it re-verifies, before dispatch:
   ticket exists, the context still has focus, it is not
   `PasswordOrSensitive`, the focus epoch matches the capture epoch, and the text
   is bounded/UTF-8 valid. Any mismatch returns `false` (host maps to
   "target unavailable"), and the ticket is not redirected to another window.

Not changed: the matching table already normalised CapsLock/NumLock/Mod2/Mod3/
Mod5 bits and folded level-applied shifted symbols; the `PreInputMethod`
watcher phase and `isRelease()` handling remain, with releases now latched by
physical key.

## Blind-review P1 fixes

- **credentials.rs**: timed-out vault mutations no longer keep running detached.
  Writes/deletes run through `MutationBarrier` (serial), and a timed-out caller
  cancels its queued worker and reports `OutcomeUnknown` instead of a "locked,
  retry" message; newer values cannot be overwritten by a late old worker.
- **linux_access.rs**: explicit unlock now uses the standard
  `org.freedesktop.Secret.Service.Unlock(ao)` result, sends
  `Prompt("")` with the window-id argument, and the `Completed` match is pinned to
  the service owner and the returned prompt path. The collection is resolved from
  `ReadAlias` on the pinned owner (temporary vaults are rejected).
- **web/src/main.rs**: preference writes take one consistent
  `settings_snapshot()` (document + revision under the Core settings writer gate)
  instead of pairing a fresh document with a later snapshot revision. Same for
  style-pack hotkey saves, `get_settings_snapshot`, and the Linux field patch.
- **remote_input.rs**: at most 64 concurrent connections and 4 per source IP
  (permits are held for the whole TLS+websocket lifetime), TLS and the pre-auth
  hello are bounded by 5 s/15 s deadlines, message size is capped, and both are
  cancelled by the shutdown watch channel; the accept loop reaps finished
  connections and aborts all on shutdown.
- **qt/gtk**: the `/proc/*/exe` basename scan and SIGTERM sweep are removed. A
  failed backend start reports the real runtime socket path
  (`$XDG_RUNTIME_DIR/openless/openless-web.sock`, `/tmp/openless-<uid>/openless-web.sock`)
  and asks the user to stop the owning session with `openless ctl daemon stop`;
  no process or socket is killed or unlinked on a guess.

## xdg-activation-v1 and dynamic capability matrix

- `host/src/activation.rs` requests an `xdg_activation_v1` token (bounded 150 ms,
  `app_id=top.openless.OpenLess`) for explicit user launches and passes it as
  `XDG_ACTIVATION_TOKEN` to the desktop launcher; a native shell token, if
  supplied, is preferred and consumed once. Layouts that refuse a token without
  an input serial simply return none — no surface is faked.
- `host/src/portal_context.rs` accepts only validated parent handles
  (`x11:<hex>`, `wayland:<exported handle>`), is 3 s fresh, sequence-ordered and
  native-token authenticated. It is used for the FileChooser `parent_window`,
  `activation_token` option and GlobalShortcuts `parent_window`. Qt reports the
  real X11 window id and only an explicitly exported Wayland handle; GTK exports
  its toplevel through `gdk_wayland_toplevel_export_handle`.
- `host/src/capability_matrix.rs` (`get_linux_capability_matrix`) reports each
  capability as `compiled`, `discoverable`, `authorized`, `available` with
  `unknownMeansNotProbed`. Compilation never implies permission, and discovery
  never implies a live target; AT-SPI/RemoteDesktop need a current text target,
  sandbox secrets need an unlocked oo7 vault.

## CLI

Unchanged policy: recording presentation is external. `openless ctl events --json`
is the state stream for user hooks; there is no built-in terminal indicator and
the retired `ctl tui` entry only prints a usage error.

## Verification

```sh
cargo test --offline --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime
cd openless-all/app && npx tsc --noEmit
cmake --build openless-all/linux/fcitx5-plugin/build -j 2
ctest --test-dir openless-all/linux/fcitx5-plugin/build --output-on-failure
git diff --check
```

The GTK shell was also compiled locally (WebKitGTK 6.0 present) to catch the
deprecated-X11/`-Werror` issues; Qt6 is not installed here, so the Qt changes are
reviewed but not built in this environment. Real desktop acceptance (Fcitx5
restart with the addon loaded, Wayland activation, GNOME/KDE parents) remains
required; unit/contract tests prove the state machine and wire formats, not the
compositor behaviour.
