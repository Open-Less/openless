# Linux CLI Mode, Multi-API Fallbacks & Dual Frontends

## 1. Multi-API Fallback Chains

OpenLess on Linux no longer depends on a single input method or compositor protocol at runtime.

### Text Insertion (`LinuxTextInserter`)
1. **Fcitx5 focused ticket** (`CaptureFocusedDictationTarget` -> `CommitDictationTarget`) — zero clipboard interference, full Unicode, password-field safe.
2. **AT-SPI2 `EditableText`** (opt-in via Permissions -> Accessibility text targets) — verified editable text controls with stale-content rejection and full-field voice edit support.
3. **Session Clipboard Fallback** (`wl-copy` on Wayland -> `xclip` / `xsel` on X11/XWayland -> running Fcitx5) — returns `CopiedFallback` instead of dropping dictated text in terminals, GNOME/IBus, or non-AT-SPI apps.
4. **Terminal Direct Output** (`openless ctl dictate`) — prints recognized text straight to `stdout` for Zsh/Bash/Fish/tmux/Neovim cursor insertion.

### Global Hotkeys
1. **XDG GlobalShortcuts Portal** (Wayland/KDE/GNOME/wlroots, explicitly authorized; uses Freedesktop Shortcuts Spec XKB keysym triggers).
2. **Pure X11 `XGrabKey`** (automatically enabled on pure X11 sessions when Fcitx5 is unavailable; runtime `dlopen("libX11.so.6")` with zero compile-time X11 dependency).
3. **Fcitx5 Plugin** (within connected Fcitx5 input contexts).
4. **CLI / Unix Control Socket** (`openless ctl toggle|dictate`) — works in any window manager (Sway, Hyprland, i3, KDE, GNOME) and over TTY/SSH.

### Active Window Identity, Selection, Picker & Audio Fallbacks
- **Front App Detection (`active_window.rs`)**: use `printf '{}' | openless ctl config call get_active_app` for `appId`, `appName`, and nullable `windowTitle`. Resolution prefers Hyprland/Sway, native X11, or authorized GNOME Shell Introspect metadata, then an opted-in AT-SPI focus lease and the running Fcitx5 addon's focused program. KDE Wayland and GNOME sessions that deny Introspect use the latter sources; no compositor scripts or extensions are installed. XWayland's stale root focus is not used on Wayland. Window titles are read only by the explicit metadata command, not by dictation or app-style routing. If no source can verify the active app, the command returns `null`.
- **Selection Capture & Replacement (`selection.rs`, `qa.rs`, `text_access.rs`)**: `Fcitx5` -> `AT-SPI2` -> `PRIMARY selection (wl-paste --primary / xclip / xsel)`. AT-SPI compares the frozen field contents and selection, checks focus, and verifies the postimage after a direct replacement or revert. A lost reply or partial write returns non-retryable `outcome_unknown`; OpenLess does not automatically copy, recommit, or undo. Inspect the original field before capturing it again.
- **File & Directory Picker (`portal_picker.rs`, `system.rs`)**: `org.freedesktop.portal.FileChooser` D-Bus Portal first (native KDE/GNOME/wlroots dialogs) -> `kdialog` -> `zenity`.
- **Microphone Default Detection (`capabilities.rs`)**: `pactl` -> `wpctl inspect @DEFAULT_AUDIO_SOURCE@` (for minimal PipeWire systems without `pulseaudio-utils`).

---

## 2. Linux release editions and GUI frontends

Linux has two mutually exclusive package editions (they share the `openless`
command and the same user data):

| Edition | Package name | Contents |
| --- | --- | --- |
| **CLI-only** | `openless-cli` | Rust backend/CLI, launcher, version and edition metadata. No Qt, GTK, WebEngine, React assets, Fcitx5 addon, desktop entry or icons. No mandatory GUI/Fcitx5 package dependencies. |
| **UI** | `openless` | The same backend/CLI plus Qt6 and GTK4 shells, React assets, Fcitx5 addon and desktop integration. Qt is the default; GTK is the optional alternative. |

The CLI edition still needs native audio and D-Bus **libraries** (ALSA, PipeWire,
libdbus), not a running desktop, session bus, Secret Service, Fcitx5, or AT-SPI.
Missing session services are nonfatal; their capabilities are unavailable, not
silently emulated. Cloud credentials still require an available credential vault;
headless operation does not bypass that requirement. Headless startup disables
tray registration and GUI presentation even if a desktop session bus is inherited.
`ctl status --json` reports `headless`, presentation, adapter and credential state.

With neither UI shell installed, `openless` (including `--frontend=auto`) starts
headless in the **foreground**, rather than failing on a missing Qt/GTK executable.
Use `openless ctl daemon start` for detached operation, `openless ctl --help` for
CLI commands, or `openless --help` for launcher help. Both editions support
`openless --headless` and every `openless ctl ...` command. Installing a UI shell
restores the normal graphical default.

### Building packages

```sh
# Set OPENLESS_LINUX_VERSION to the release version with the current
# openless-all/linux/host/package-revision suffix first.
bash openless-all/linux/scripts/package-linux-qt.sh --edition cli
bash openless-all/linux/scripts/package-linux-qt.sh --edition ui   # default, backward compatible
bash openless-all/linux/scripts/package-linux-qt.sh --edition all  # both in one output directory
bash openless-all/linux/scripts/verify-linux-host-packages.sh     # detects one or both editions
```

Existing `OPENLESS_*` binary/build overrides and `OPENLESS_PACKAGE_OUTPUT` remain
supported. CLI packaging never builds or requires the GUI shells, React dist or
Fcitx5 addon. UI artifact names retain `OpenLess-Linux-...`; CLI artifacts use
`OpenLess-CLI-Linux-...`, in deb/rpm format. `all` writes both pairs with a shared
`SHA256SUMS`; the verifier checks metadata, payloads and dependencies, including a
strict CLI payload allowlist. RPM creation requires `rpmbuild`; full verification
requires both deb and rpm artifacts. The editions conflict rather than overwrite
each other's shared files.

### Dual GUI frontends (UI edition)

```sh
openless                  # Default: Qt6 WebEngine (auto-falls back to GTK if Qt binary is absent)
openless --frontend=qt    # Explicit Qt6 WebEngine
openless --frontend=gtk   # Explicit GTK4 + WebKitGTK
openless --frontend=auto  # Automatic Qt -> GTK selection
```

Both shells share one singleton lock (`openless.lock`), one window handoff socket (`openless-host.sock`), one Rust backend (`openless-linux-web`), SSE auto-reconnect, render-process crash recovery, orphan-backend cleanup, and non-layer-shell fallback windows on GNOME Wayland and X11.

---

## 3. Headless & Command-Line Mode (`openless --headless` / `openless ctl`)

### Start & Manage Headless Daemon
```sh
openless --headless             # Run in foreground (for systemd or scripts)
openless ctl daemon start       # Start detached in background and wait until ready
openless ctl status             # Human-readable status (keyring, style, mic, adapters)
openless ctl status --json      # Machine-readable JSON status
openless ctl daemon stop        # Stop cleanly (alias: openless ctl quit)
```

### Quiet terminal recording and volume-based automatic stop

`openless ctl dictate --tty` uses the existing local volume-threshold detector,
not WebRTC/Silero VAD and not a cloud request. No new classifier, model download,
or VAD runtime dependency is needed. The policy is frozen for this terminal
session: ten seconds without crossing the threshold cancels; after sustained
above-threshold audio, fifteen seconds below the threshold requests stop and
processing. Noise can count as activity; this is not a claim of human-speech
recognition. Desktop/remote defaults and saved preferences are not changed.

The quiet capture path does not print recording/status prompts, change termios,
or consume terminal keys. It returns only the explicit result on stdout, for a
shell widget to insert. A pre-capture tone completes before the microphone starts;
completion/cancel/error have best-effort tones. If the start tone cannot play,
recording does not start unless `--no-cues` was explicitly selected. The existing
native CPAL audio path is reused. `--manual` selects the old interactive path;
TTY detection defaults to quiet mode when stdin is a terminal and neither DISPLAY
nor WAYLAND_DISPLAY is set. Generated shell/editor bindings explicitly use
`--tty`. Recording presentation is supplied only by an external event consumer.

Client disconnect cancels its owned session. Five seconds without capture
progress cancels as an audio fault, not silence; a thirty-minute session deadline
also cancels. Text is never injected into an arbitrary terminal. Automatic
terminal stop is handled only for the owned generation, with no uncertain replay.
The tmux snippet no longer draws a popup or automatically pastes into a potentially
changed program: it records into a named `openless-<pane-id>` buffer for explicit
paste. Fully verified automatic tmux delivery remains follow-up work.

### External recording-state hooks (`openless ctl events --json`)

**OpenLess does not ship built-in terminal recording-indicator UI.** Quiet terminal
capture remains quiet; users may build an indicator in their own shell, tmux status
line, bar or notification service using this opt-in stream. There is no built-in
recording dashboard or transient recording/transcribing redraw.

```sh
openless ctl events --json
# Example first line (actual IDs, sequence and time vary):
# {"schema_version":1,"event":"snapshot","seq":17,"timestamp_ms":1790000000000,"session_id":null,"phase":"idle"}
```

The command connects to the private same-user Unix control socket and emits
**NDJSON**: one JSON object per line, flushed immediately, until disconnect or
backend shutdown. The first line is a snapshot; subsequent transition objects
have the following schema:

| Field | Meaning |
| --- | --- |
| `schema_version` | Integer `1`. |
| `event` | `snapshot`, or the new phase: `starting`, `recording`, `processing`, `completed`, `cancelled`, `failed`, `idle`. Also `lagged` as described below. |
| `seq` | Backend-instance event sequence/watermark, not a persistent ID. Transition sequences increase but need not be consecutive; unrelated backend events also consume sequence numbers. Snapshot/lag notices may repeat a watermark. Resets on daemon restart. |
| `timestamp_ms` | Unix wall-clock milliseconds when the hook object is emitted; not a monotonic clock. |
| `session_id` | Session UUID string, or JSON `null` when no session is associated. |
| `phase` | One of the seven phases above. Transcribing, polishing and inserting are coalesced into `processing`; repeated phase/identity updates are suppressed. |
| `error` | Optional sanitized error classification; clients must tolerate its absence, including on `failed`. Raw provider errors are not forwarded. |

Objects are built from an explicit field allowlist: **no transcript text,
credentials, document content, snapshot messages or raw provider error text**.
This is a recording-state hook, not a transcript/history/credential export.

Each connection consumes a bounded backend broadcast channel and has a bounded
socket-write timeout. A slow/dead subscriber cannot stall the recorder or listener.
If events are dropped, a notice with `event: "lagged"` and a positive `dropped`
count is emitted, followed by a fresh `snapshot` resynchronization. The count
covers dropped backend events, not only recording transitions; a lag notice's
phase may be stale. Consumers should adopt the following snapshot, not infer
missing transitions. A subscriber stalled beyond the write timeout is disconnected
and must reconnect for a new initial snapshot. There is no durable replay promise.
The normal same-user socket protections and concurrent-client limit still apply.

Example **user-owned** Bash/tmux indicator (requires `jq`, tmux and a running
backend). Save as `~/.local/bin/my-openless-indicator`, run it inside tmux, and
add `#{@openless_recording}` to your existing `status-right` configuration:

```bash
#!/usr/bin/env bash
set -euo pipefail
trap 'tmux set-option -gu @openless_recording 2>/dev/null || true' EXIT
# --unbuffered keeps jq from delaying updates when its output is piped.
openless ctl events --json |
  jq --unbuffered -r 'select(.schema_version == 1) | if .event == "lagged" then "unknown" else .phase end' |
  while IFS= read -r phase; do
    case "$phase" in
      starting|recording) label='[MIC]' ;;
      processing)         label='[processing]' ;;
      failed)             label='[failed]' ;;
      unknown)            label='[resync]' ;;
      *)                  label='' ;;
    esac
    tmux set-option -g @openless_recording "$label"
  done
```

This changes only a user-defined tmux status variable; it does not inject text,
consume recording keys, draw popups or modify OpenLess recording behavior. It
clears the variable on exit. Restart the script after a daemon restart/disconnect;
add your own supervised reconnect policy if desired. Never `eval` event data.

### Shell compatibility and generated bindings

Bash 5+ reports Readline cursor positions in characters; older Bash reports byte
offsets. Generated bindings use the matching slicing/counting behavior, preserve
the caller's locale, and append text literally, never `eval` it. A nonzero
dictation exit leaves the original command buffer unchanged. Real interactive
Bash 5 and private-tmux tests cover Chinese, emoji and multiline results; legacy
Bash, Fish and Zsh still need their own installed-version acceptance tests.
Custom binding notation is validated before generating shell/Lua configuration:
quoting, command substitutions, control characters and tmux/Fish command or
redirection injection are rejected. This is not support for arbitrary shell code
in `--key`.

### Backend exit and cancellation

SIGTERM, SIGINT (Ctrl+C), SIGHUP, the tray quit action and `ctl daemon stop` share
one bounded shutdown path. New control/HTTP dispatcher operations are refused,
accessibility targets are revoked, and Core shuts down recording/processing rather
than finishing/transcribing it. Microphone monitoring and authorized shortcut
sessions are released. Cleanup has a ten-second budget; a failure/timeout exits
nonzero, never retries or replays uncertain text. Signals are registered before
readiness is published. Normal completion removes only the owned runtime socket
inodes and releases the data writer lock, so the same profile can restart.

`ctl daemon stop` acknowledges a **shutdown request**, not proof that cleanup has
already completed. A signal cannot retract a write or remote request completed
before shutdown. SIGKILL cannot perform graceful cleanup; the next start still
uses the existing safe stale-socket checks. These paths do not require systemd.

### Recording state events and external hooks (no built-in indicator UI)

```sh
openless ctl events --json
```

The CLI exposes flushed NDJSON state events to external consumers. It does not
render a recording indicator, meter or terminal dashboard. The previous `ctl tui`
entry has been retired; it returns a usage error pointing to the event stream.
Existing explicit/scripted recording and configuration commands remain available.
A status consumer does not start capture or launch a daemon, and disconnecting a
hook does not finalize or replay audio. Presentation belongs to the user's
external hook, not the backend process.

### Local control transport safeguards

The control socket parent must be a non-symlink directory owned by the current
user with private permissions (normally `$XDG_RUNTIME_DIR/openless`, mode `0700`). A new
fallback directory is created private; an existing public directory is rejected
rather than silently changing administrator/user-selected permissions. If an
older headless installation created `/tmp/openless-<uid>` as `0755`, inspect its
ownership and change it to `0700` explicitly before using the new control socket.
The same private-parent requirement applies to `OPENLESS_CTL_SOCKET` overrides.

The socket uses mode `0600`, a held per-path lock and kernel peer-UID checks.
Startup refuses active sockets, symlinks and regular files; only an owned,
connection-refused stale socket can be replaced. Stale checks are nonblocking,
and cleanup only removes the socket inode created by that listener. The lock
file is intentionally retained to avoid unlink/recreate lock races.

Requests require newline-terminated UTF-8, are limited to 64 KiB with a ten-second
whole-request deadline, and at most 32 clients are served concurrently. Normal
CLI replies are capped at 4 MiB; status/ping replies have a three-second deadline.
Existing Ask streaming has its separate transport path and is not covered by
that single-reply cap. This is local same-user IPC, not a remote API.

### User/profile isolation and simultaneous login sessions

The backend singleton uses `$XDG_RUNTIME_DIR/openless/openless-web.sock`, or a private
`/tmp/openless-<uid>/openless-web.sock` fallback, never a global `/tmp` socket.
It uses the same secure bind/lease mechanism as the control transport. An owned
runtime parent such as mode `0711` is allowed if other users cannot write it;
OpenLess creates only its own `0700` child and never chmods the shared runtime
parent. A live older backend at the former socket path is detected and refused,
not killed or unlinked. Separate
Linux users normally have separate HOME/XDG data directories and runtime sockets.
Data defaults to `$XDG_DATA_HOME/OpenLess` (`~/.local/share/OpenLess`).

Before Core opens data, the backend rejects a foreign, symlink, relative or
non-private data root and acquires `.backend.lock` there. New directories are
created `0700`; existing directories must be reviewed and made private explicitly.
The lock is `0600`, no-follow, user-owned, and held for the backend lifetime.
Different profiles can run concurrently; even with different runtime directories,
two login sessions cannot write the same data directory concurrently. The second
fails clearly rather than corrupting history or credentials. This is not yet
support for two independent desktop sessions sharing one profile live.

CLI-only `--headless` startup does not create an HTTP listener: all CLI management
uses the same-UID Unix socket. Graphical mode still has its HTTP surface; the UID
checks on the control socket must **not** be described as authenticating that
separate surface. Full cross-user graphical HTTP isolation remains follow-up work.
No claim is made that audio devices support concurrent capture by multiple users.

### Configuration and Wallet management without a GUI

```sh
openless ctl config get
printf '%s' '{"/autoUpdateCheck":false}' | openless ctl config set
printf '%s' '{"kind":"asr"}' | openless ctl config call list_channels
openless ctl wallet status       # passive; never asks to unlock
openless ctl wallet unlock       # explicit consent: may open a system dialog
```

`config set` accepts a JSON object mapping **JSON pointers** to edited values,
using the exact preference names returned by `config get`. Core validates the
result and applies its existing settings transaction/runtime effects. `config
call COMMAND` is a same-user administrative API escape hatch for channels,
credentials, vocabularies, styles, sync and other backend configuration commands;
it deliberately reuses the existing dispatcher and validation, not a separate
configuration implementation. Both read at most 48 KiB of JSON from stdin.
Never put secrets/passwords in shell command arguments or a shell-history literal;
use a protected input source or a future dedicated hidden prompt. Advanced calls
can expose sensitive output and perform destructive operations: they are not a
read-only status interface, and their output must not be logged casually.

Credential reads now use bounded Secret Service `SearchItems`/`OpenSession`/
`GetSecrets` calls without `Unlock`, `Prompt`, collection creation or implicit
keyring-library unlock. Locked collections/items, including an item locking
between search and read, return retryable `VaultLocked` immediately after the
passive lock check. `plain` is the standard authenticated local-bus session
algorithm, not a plaintext-disk fallback. Startup and initial credential reads
never initialize the keyring adapter or show a dialog. After the native desktop
document loads, one fire-and-forget worker may request the standard
`Secret.Service.Unlock(ao)` for the persistent default collection. Explicit
`wallet unlock` uses the same asynchronous worker. Both have bounded D-Bus calls,
a 120-second dialog deadline and prompt dismissal on cancellation/error/timeout;
no UI thread or HTTP startup waits for a user. Writes/removals retain their
keyring adapter, mutation barrier and passive persistent-vault guard.

CLI and GUI share the **standard local configuration and credential store**.
Cloud backup settings are not a CLI configuration source or credential fallback.
The configuration directory's `credential-backend` file durably binds all
provider, E2EE and SIWC secret operations to one backend. This identity survives
restart and deletion of the last secret. A temporarily unreachable bound backend
returns an error; a different startup environment never silently selects another
store. Backend changes require an explicit offline credential migration, not
removal of the binding as a troubleshooting step. See
[PR #1540 review fixes](linux/pr1540-review-fixes.md) for legacy-store handling.
The only local credential routes are:

- **Secret Service / system Keyring** when present, including a locked wallet.
  A locked, temporary, missing-default or malfunctioning wallet does not switch
  to a different store. Unlock/repair the existing wallet instead.
- **systemd machine-key credentials** for an already bound machine store, or
  an unbound new store only when successful Session Bus queries confirm neither
  an owner nor an activatable Secret Service, and user-scoped host-key encryption
  and decryption pass a pipe-only preflight. Availability is rechecked after the
  preflight before binding. An idle activatable or delayed-starting wallet stays
  on Keyring. Failed Session Bus connections/queries or failed machine encryption
  are errors, not permission to pin an unusable fallback.
  `systemd-creds encrypt --user --with-key=host` and `decrypt --user`
  exchange secrets only through stdin/stdout pipes. Ciphertext is atomically
  stored under the profile's `credentials.encrypted/` directory. The installed
  systemd version must support user-scoped host-key credentials; the machine key
  must be provisioned by the administrator (see `systemd-creds setup` and the
  local systemd manual). Missing tools, unsupported versions, inaccessible
  machine keys, corrupt ciphertext and five-second helper timeouts are explicit
  storage errors, never a plaintext downgrade. This route requires no memorized
  password and ciphertext is bound to its account name and local machine/user.

For systemd services, `LoadCredentialEncrypted=NAME:/path/to/ciphertext` can
provision credentials instead. Provision a new service profile's
`credential-backend` with the single line `systemd-creds` (and a final newline)
before its first launch if there is no Session Bus. Do not overwrite an existing
Keyring binding: migrate its secrets explicitly while hosts are stopped. `NAME` is the `openless-<sha256>` filename created
by the local machine-key store (service and account identities are length-prefixed
before hashing). Use the same name when encrypting/provisioning it, and a
matching `User=`/user-scoped encryption policy. OpenLess reads the resulting
systemd-managed `$CREDENTIALS_DIRECTORY/NAME` runtime mount without copying it
to an application file. Loaded credentials are read-only for that invocation:
change the encrypted service credential and restart to replace/remove one.
The environment variable identifies only systemd's protected directory; it never
contains a key or password. The encrypted profile files are machine-bound, not a
portable backup; retain access to the original machine key when recovering them.

No master-password vault, environment-variable secrets, application-owned
plaintext credential files (including mode 0600), or cloud-password fallback are
supported. No automatic migration between Keyring and machine credentials is
performed; provider credentials and sync/SIWC secrets use the same routing policy.

Fcitx hotkey configuration does not auto-activate an absent IME. When the addon is
unavailable, desired settings can still be persisted; this does not mean those
hotkeys are registered. Automatic replay after a later service restart remains a
separate recovery concern.

### Bounded compositor metadata probes

Optional `hyprctl activewindow -j` and `swaymsg -r -t get_tree` probes have a
250 ms budget per command and a 1 MiB stdout cap. Missing tools, nonzero exits,
invalid UTF-8, excessive output and timeouts leave identity unavailable so the
existing fallback path can proceed. Timed-out probe process groups are killed
and the direct child is reaped; no desktop or IME process is restarted.
These limits do not claim to bound all other adapters (for example X11 calls).
Raw compositor output, including unrelated tree metadata, is never logged.

### Shared desktop adapter reliability (independent of GUI toolkit)

The same Rust adapters are used by the current graphical host, CLI and future
iced integration; these changes do not require maintaining Qt/GTK UI code.

- Clipboard helper writes and PRIMARY reads have a two-second budget per tool
  and a 4 MiB text/output cap. A stalled writer is terminated and reaped instead
  of blocking the application indefinitely. Missing/failed tools can fall back;
  a timeout after delivery has started returns `OutcomeUnknown` and does **not**
  blindly try another clipboard API. Successful clipboard-owner daemons remain
  alive normally. Definite empty Wayland PRIMARY does not fall through to a
  potentially stale X11 PRIMARY selection.
- `clipboardFallback` in control status remains the ordered **candidate** list
  for compatibility. New `adapters.clipboardBackendStatus` entries report
  `backend` and `toolPresent`; executable/service presence is not proof of
  permission, a working compositor connection, or successful clipboard delivery.
  Human CLI status labels this `clipboardTools` rather than claiming readiness.
  Missing optional `xclip`/`xsel` is reported honestly; nothing is auto-installed.
- HTTP invoke command `get_linux_runtime_status` returns the same runtime status
  as `openless ctl status --json`. It grants no permissions, reads no document
  text and contains no credential values. It is available for new native UI
  integration without modifying the old graphical frontends.
- Fcitx hotkey signals must originate from the owner of `org.fcitx.Fcitx5` at
  `/openless`. A private-bus regression verifies that other senders, wrong paths
  and former owners are ignored. Owner replacement releases the held generation
  and assigns the next press a fresh ID; it does not invent a new toggle press or
  restart/switch the user's IME. This does not claim that every desktop adapter
  can automatically reauthorize or reapply all settings after a service outage.
- FileChooser Portal errors are classified: absent/unsupported API may fall
  back to `kdialog`/`zenity`; access denial, ambiguous method timeout and request
  failure do not open a second dialog. Explicit cancellation remains distinct
  from a timed-out request, which is closed and reported as failure.

### Dictation (CLI chat excluded; help-me-write deferred)
```sh
openless ctl dictate                      # Press Enter/Space to finish, Esc/Ctrl+C to cancel; prints text to stdout
openless ctl dictate --copy               # Also copy result to system clipboard
openless ctl dictate --raw                # Raw ASR output without polish
openless ctl dictate --translate          # Dictate with translation enabled
openless ctl dictate --note               # Save directly as a quick note
openless ctl dictate --json --auto-start  # Auto-start daemon & output JSON
openless ctl toggle                       # Toggle recording (ideal for WM/DE shortcuts)
```

### Headless Management (No GUI Required)
```sh
openless ctl styles              # List output style packs (* = active)
openless ctl style <pack-id>     # Switch active style pack
openless ctl mics                # List microphones (* = selected, d = default)
openless ctl mic "<device>"      # Select microphone (`default` resets to system default)
openless ctl history --limit 10  # Print recent dictation history
```

### Terminal Shortcut & Systemd Integration
```sh
# Zsh (default Alt+V; override with --key '^G')
eval "$(openless ctl init zsh)"

# Bash (default Alt+V)
eval "$(openless ctl init bash)"

# Fish (default Alt+V)
openless ctl init fish | source

# tmux (default Prefix + v)
openless ctl init tmux >> ~/.tmux.conf

# Neovim (default Alt+V)
openless ctl init nvim > ~/.config/nvim/plugin/openless.lua

# systemd --user service for headless auto-start
mkdir -p ~/.config/systemd/user
openless ctl init systemd > ~/.config/systemd/user/openless-headless.service
systemctl --user enable --now openless-headless.service
```

---

## 4. Bundled Fcitx5 Wayland Protocol XML

`openless-all/linux/fcitx5-plugin/protocols/ext-data-control-v1.xml` is copied verbatim from `staging/ext-data-control/ext-data-control-v1.xml` in **wayland-protocols 1.49** (MIT; md5 `dbce6a71086f0a2eb675db5b84d9fd43`). It is vendored so `wayland-scanner` can generate `ext_data_control_manager_v1` glue for compositor-side PRIMARY selection inspection without requiring the host system to install `wayland-protocols` (only `wayland-scanner` and `wayland-client` headers/libs are required). When upgrading, replace the XML from a newer `wayland-protocols` release, update the version/md5 above, and re-run `openless-all/linux/fcitx5-plugin/build.sh` and the contract tests.
