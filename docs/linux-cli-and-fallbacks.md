# Linux CLI and desktop fallbacks

## Packages

Install one edition at a time. Both provide the `openless` command and use the same local data and backend.

| Package | Contents |
| --- | --- |
| `openless` | GPUI app, backend, CLI, Fcitx5 addon, and desktop integration |
| `openless-cli` | Headless daemon, backend, launcher, and CLI |

Running `openless` in the CLI edition starts the daemon in the foreground. Use `openless --headless` to do the same in the UI edition. Headless mode disables the tray and graphical presentation. It still needs native audio and D-Bus libraries. Secret Service, AT-SPI, and Fcitx5 depend on the services available in the session.

### Build packages

See [building packages](development/building.md#packages) for the normal build entry point. To package a single Linux edition on a host with the package tools, run these commands from the repository root.

```sh
export OPENLESS_LINUX_VERSION="$(node --input-type=module -e 'import {readLinuxPackageVersion} from "./scripts/cicd/lib/platforms/linux.mjs"; console.log(readLinuxPackageVersion())')"
bash platforms/linux/scripts/package-linux.sh --edition cli
bash platforms/linux/scripts/verify-linux-host-packages.sh --edition cli
```

Use `--edition ui` for the desktop edition or `--edition all` for both. Set `OPENLESS_PACKAGE_OUTPUT` to choose the output directory. The UI package can use a prebuilt `OPENLESS_DESKTOP_BINARY`. The CLI package can use `OPENLESS_HOST_BINARY` and skips GPUI and Fcitx5 builds. The verifier checks metadata, dependencies, and package contents.

## Headless daemon

```sh
openless ctl daemon start       # Start in the background and wait for readiness
openless ctl status             # Show the microphone, credential vault, and adapters
openless ctl status --json      # Show machine-readable status
openless ctl daemon stop        # Request a graceful stop
openless ctl --help
```

`openless --headless` starts the daemon in the foreground. `openless ctl quit` is an alias for `openless ctl daemon stop`. The stop reply acknowledges the request. Cleanup can still be running when the command returns.

SIGTERM, SIGINT, SIGHUP, tray quit, and the stop command use the same shutdown path. OpenLess refuses new operations, revokes desktop access, cancels recording and processing, and releases microphone monitoring and shortcuts. Cleanup has a ten-second deadline. A failure or timeout exits nonzero. A completed write or remote request remains effective. After SIGKILL, the next start checks for stale sockets before taking ownership.

## Dictate from a terminal

```sh
openless ctl dictate --manual             # Enter or Space to finish, Esc or Ctrl+C to cancel
openless ctl dictate --tty --auto-start   # Quiet capture, stop by volume
openless ctl dictate --tty --no-cues      # Quiet capture without audio cues
openless ctl dictate --raw                # Print the recognition text before polishing
openless ctl dictate --translate          # Use the configured target language
openless ctl dictate --note               # Save as a quick note
openless ctl dictate --copy               # Copy the result to the session clipboard
openless ctl dictate --json               # Return a JSON result
openless ctl toggle                       # Trigger the backend's recording shortcut
```

`dictate` returns the text on stdout for the caller to insert. `--auto-start` starts a headless daemon if needed. With terminal stdin and no `DISPLAY` or `WAYLAND_DISPLAY`, quiet capture is the default. Use `--manual` for interactive capture. The CLI has no chat or compose command.

Quiet capture reads volume locally. Ten seconds without sustained audio above the threshold cancels recording. After sustained audio, fifteen seconds below threshold requests a stop. Noise can count as activity. The start tone finishes before the microphone starts. If it fails, capture cancels unless you passed `--no-cues`. Completion, cancellation, and failure cues are best effort.

Quiet capture leaves terminal keys and settings alone. A client disconnect cancels its recording. An audio stall of five seconds or a thirty-minute deadline also cancels the owned session. OpenLess only stops the session associated with the caller and never replays an uncertain edit.

### Generate shell and editor bindings

Use the commands below to generate bindings. Review the generated code before adding it to your configuration.

| Target | Command | Default binding |
| --- | --- | --- |
| Zsh | `openless ctl init zsh` | Alt+V |
| Bash | `openless ctl init bash` | Alt+V |
| Fish | `openless ctl init fish` | Alt+V |
| tmux | `openless ctl init tmux` | Prefix + v |
| Neovim | `openless ctl init nvim` | Alt+V |

Add the output to your shell startup file, tmux config, or Neovim plugin directory. Use `--key` to supply a binding in the target's notation. OpenLess rejects control characters and syntax that could inject a shell or Lua command.

The bindings use `--tty`. Shell bindings insert the result literally and preserve the original buffer on failure. Bash bindings account for character cursor offsets in Bash 5 and byte offsets in older versions. tmux stores the result in the named `openless-<pane-id>` buffer for you to paste.

To start a headless daemon with your user systemd service, generate the unit and enable it.

```sh
mkdir -p ~/.config/systemd/user
openless ctl init systemd > ~/.config/systemd/user/openless-headless.service
systemctl --user enable --now openless-headless.service
```

## Local speech recognition

The Linux GPUI app and headless daemon support CPU inference with Sherpa-ONNX on x86-64 and AArch64. Preparing the engine or activating a Sherpa model installs the pinned, SHA-256-verified Sherpa-ONNX and ONNX Runtime libraries on demand. Startup does not download or link these libraries. The Sherpa catalog includes ONNX Whisper models. Foundry and Apple or MLX engines are available on their respective platforms.

In the app, open **AI & models → Local models** and prepare a model. Add a **Sherpa-ONNX** ASR channel in **Traditional** mode. In a running headless daemon, use the same configuration API to list models or prepare the engine libraries.

```sh
printf '{}\n' | openless ctl config call sherpa_onnx_asr_catalog
printf '{}\n' | openless ctl config call sherpa_engine_prepare
```

The second command can download the engine libraries. For a custom build, pass `-p openless-linux-runtime --no-default-features` to Cargo to omit native local inference and the X11 clipboard adapter. Enable `x11-clipboard` separately if you need the adapter.

## Recording state hooks

```sh
openless ctl events --json
```

Use this stream for a recording indicator in your shell, tmux status line, or notification service. The command attaches to a running daemon over the same-user control socket. It sends one flushed JSON object per line, starting with a snapshot. The stream reports state only and carries no audio, transcript, credentials, document content, or provider error text. It does not start a daemon or capture session.

| Field | Meaning |
| --- | --- |
| `schema_version` | Integer `1`. |
| `event` | `snapshot`, a phase transition, or `lagged`. |
| `seq` | Sequence watermark for this daemon instance. Other backend events can create gaps, and snapshots can repeat a watermark. |
| `timestamp_ms` | Unix wall-clock milliseconds when the object was emitted. |
| `session_id` | Session UUID, or `null` if no session is associated. |
| `phase` | `starting`, `recording`, `processing`, `completed`, `cancelled`, `failed`, or `idle`. Transcribing, polishing, and inserting use `processing`. |
| `dropped` | Number of skipped backend events. Present on `lagged` only. |

Each connection has a bounded subscription and write timeout. After `lagged`, use the next `snapshot` to resynchronize. Reconnect after a disconnect for a new snapshot. There is no durable replay. A slow or disconnected subscriber cannot stall the recorder, start capture, or finalize audio.

For example, run this Bash script inside tmux with `jq` installed and add `#{@openless_recording}` to your `status-right` setting.

```bash
#!/usr/bin/env bash
set -euo pipefail
trap 'tmux set-option -gu @openless_recording 2>/dev/null || true' EXIT
openless ctl events --json |
	jq --unbuffered -r 'select(.schema_version == 1) | if .event == "lagged" then "unknown" else .phase end' |
	while IFS= read -r phase; do
		case "$phase" in
			starting|recording) label='[MIC]' ;;
			processing) label='[processing]' ;;
			failed) label='[failed]' ;;
			unknown) label='[resync]' ;;
			*) label='' ;;
		esac
		tmux set-option -g @openless_recording "$label"
	done
```

## Configure a headless profile

```sh
openless ctl config get
printf '%s' '{"/autoUpdateCheck":false}' | openless ctl config set
printf '%s' '{"kind":"asr"}' | openless ctl config call list_channels
openless ctl styles
openless ctl style "pack-id"
openless ctl mics
openless ctl mic default
openless ctl history --limit 10
```

`config set` takes a JSON object mapping JSON pointers to edited values. Use the preference names from `config get`. `config call COMMAND` invokes the same backend dispatcher used by the application. It can change settings or delete data, and its output can contain sensitive information. Both commands read up to 48 KiB of JSON from stdin. Use a protected input source for secrets and keep them out of command arguments, shell history, and logs.

### Unlock the credential vault

```sh
openless ctl wallet status
openless ctl wallet unlock
```

Status and credential reads are passive. A locked Secret Service collection or item returns retryable `VaultLocked` without a prompt. `wallet unlock` explicitly requests the standard Secret Service unlock dialog. The desktop's `desktop_ready` command can request the same unlock in a graphical session. Unlock runs on a background worker, has a 120-second deadline, and dismisses the prompt on cancellation, failure, or timeout.

### Credential storage

The GUI and CLI share the local credential store. The profile's `credential-backend` file binds provider, encrypted sync, and Sign in with ChatGPT secrets to one backend. The binding survives restarts and deletion of the last secret. If that backend becomes unavailable, operations return an error. Keep the file in place and migrate credentials explicitly while OpenLess is stopped to change backends. Existing credential data without a binding can block startup of credential storage until it is migrated.

- **Secret Service** is used when available, including when its wallet is locked or activatable. Unlock or repair the bound wallet if it is unavailable.
- **systemd machine-key credentials** can be used by an existing machine-bound profile. A new profile uses them only after successful session bus queries confirm that Secret Service has neither an owner nor an activatable service and a pipe-only host-key encryption preflight succeeds. OpenLess checks Secret Service availability again before binding. The systemd version must support user-scoped host-key credentials, and an administrator must provision the machine key. The helper exchanges secrets through pipes, then stores ciphertext under `credentials.encrypted/`. Protect the original machine key for recovery. The encrypted files are tied to the machine and user.

OpenLess has no plaintext, master-password, environment variable secret, or cloud-password fallback. Cloud backups cannot replace the local configuration or credential store.

For systemd services without a session bus, provision a **new** service profile with a `credential-backend` file containing the single line `systemd-creds` and a final newline. Keep an existing Keyring binding and migrate its credentials offline before switching. Use `LoadCredentialEncrypted=NAME:/path/to/ciphertext` with the store's `openless-<sha256>` filename as `NAME`, the service's matching `User=`, and user-scoped encryption. OpenLess reads the protected `$CREDENTIALS_DIRECTORY/NAME` mount. The provisioned credential is read-only for that invocation. Replace the encrypted service credential and restart to update it.

### Profile and socket permissions

The data directory defaults to `$XDG_DATA_HOME/OpenLess` or `~/.local/share/OpenLess`. A custom `OPENLESS_DATA_DIR` must be an absolute, private, user-owned directory without a symlink at its root. OpenLess creates new data directories with mode `0700` and opens a private `.backend.lock`. You can run separate profiles if each has a separate runtime socket and data directory. Two backends cannot write to the same profile at once.

The desktop and headless daemon use a same-user Unix control socket, normally `$XDG_RUNTIME_DIR/openless/openless-ctl.sock`. They use `openless-web.sock` as the backend singleton in the same runtime directory. If `XDG_RUNTIME_DIR` is unset, the directory defaults to `openless-<uid>` in the system temporary directory. The socket parent must be a private directory owned by the current user. This also applies to an `OPENLESS_CTL_SOCKET` override. If an older installation left the temporary directory public, verify its ownership and set mode `0700` before reuse.

OpenLess sets the socket to `0600`, checks the peer UID, and holds a per-path lock. It can replace only an owned stale socket that refused a connection. Cleanup removes only the inode the listener created. The control transport accepts newline-terminated UTF-8 requests up to 64 KiB, with a ten-second request deadline and 32 concurrent clients. Normal replies are capped at 4 MiB. The CLI gives status and ping replies three seconds.

## Desktop fallbacks

### Text insertion and selection

OpenLess tries to capture the original input target when recording starts.

1. A focused Fcitx5 ticket binds insertion to the input context. A focus change or sensitive field invalidates the ticket.
2. Enable **Accessibility text targets** in the permissions section of Settings to allow AT-SPI2 `EditableText`. OpenLess restores the saved permission when the desktop session becomes active again.
3. When Fcitx5 is unavailable and IBus access is enabled, the dynamic IBus engine can commit to a verified, non-password field.
4. An authorized RemoteDesktop portal can enter printable Unicode at a target whose text and caret can be verified with AT-SPI. OpenLess checks the text after insertion.
5. Without a captured insertion target, OpenLess can attempt the session clipboard using `wl-copy`, then `xclip` or `xsel`, then a running Fcitx5 addon, depending on the session.

Selection capture checks Fcitx5, then authorized AT-SPI, then the primary selection. For AT-SPI edits and reverts, OpenLess checks the captured text, focus, range, and resulting contents. An uncertain write reports `outcome_unknown`. Inspect the original field before retrying. OpenLess does not paste the result or retry the edit after an uncertain outcome.

In Geany, Fcitx5 inserts a single line through the input method. For multiline dictation, grant text access before recording and keep the editor focused. OpenLess waits for the final text and uses one verified AT-SPI edit to avoid Geany's automatic indentation on each input-method newline. If the focused program or original range cannot be verified, OpenLess stops the edit. Check the editor and History before retrying.

### Shortcuts and desktop services

| Feature | Linux behavior |
| --- | --- |
| Global shortcuts | Wayland can use the XDG GlobalShortcuts portal. Fcitx5 can handle shortcuts from connected input contexts. Pure X11 can use `XGrabKey` when Fcitx5 is unavailable. You can also bind `openless ctl toggle` in your window manager. |
| File and directory picker | The XDG FileChooser portal is tried first, followed by `kdialog` and `zenity`. |
| Microphone inventory | OpenLess probes the local PipeWire graph with `pw-dump`, then PulseAudio with `pactl`, then physical ALSA inputs if present. |

Saving Fcitx5 bindings does not activate an absent input method. Check the running adapter status to confirm registration.

### Active app and adapter status

```sh
printf '{}' | openless ctl config call get_active_app
printf '{}' | openless ctl config call get_linux_window_inventory
printf '{}' | openless ctl config call get_linux_runtime_status
```

The explicit active-app call returns `appId`, `appName`, and an optional `windowTitle`, or `null` if the active app cannot be verified. OpenLess uses available Hyprland, Niri, Sway, native X11, or authorized GNOME Shell metadata, then AT-SPI focus or the running Fcitx5 addon's focused program. The Wayland toplevel list provides window inventory only. Dictation and app-style routing do not read window titles.

Runtime status reports the same adapter details as `openless ctl status --json`. `clipboardFallback` lists the candidate clipboard backends in order. `adapters.clipboardBackendStatus` shows whether the corresponding tool or service is present. A present tool can still lack access to the display or clipboard.
