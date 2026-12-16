# Modern Linux compatibility: input, clipboard, sandbox and packaging

Implemented on `feat/linux-compat-and-ask` (PR #1540). These APIs are
capability-gated, not claims that every
GNOME/COSMIC/Wayland application supports safe automatic insertion.

## Clipboard: ext first, wlr fallback

The native worker tries `ext-data-control-v1`, then `wlr-data-control-v1` during
initialization. Pure X11 still uses the X11 selection adapter. A native Wayland
session does not silently substitute the last XWayland clipboard/focus.

The selected stack is fixed for that worker generation. It never switches stacks
to replay a dispatched write. Existing generation-tagged receipts, monotonic
observations, reconnect throttling and OutcomeUnknown behavior remain in place.
PRIMARY selection is not collected. Both Wayland backends support the existing
text/image/file-URI transfer bounds and ownership markers.

## Bluetooth/HFP audit

- `capabilities.rs` enumerates device/configuration metadata; it does not build
  microphone streams. Startup and idle device discovery do not arm recording.
- Provisional capture belongs only to an accepted physical recording generation
  and is stopped on discard, cancel, lifecycle invalidation and Drop.
- AEC/reference capture is owned by an actual recording, not an idle watcher.
- The microphone menu is the only non-recording meter. It starts on demand and
  now has a renewable five-second lease, not a sixty-second unattended stream.
  The Linux UI renews only while the menu is open and closes it on blur/hidden
  visibility. Stop, expiry or lifecycle revocation cannot be renewed into a new
  stream. The recorder drops the native stream after the stop flag is set.
- PipeWire microphone meters and AEC/reference monitors set `node.passive=true`.
  A clone-local CPAL 0.18.2 patch exposes this property without process-global
  environment mutation. Actual recording streams remain active. A passive meter
  cannot force a sleeping device into HFP merely to display a level; it may show
  zero until hardware is otherwise active. The older Windows CPAL fork is untouched.
- `pw-metadata --monitor --name default` observes native default-source changes;
  `pactl subscribe` observes source/server/card hotplug and profile changes,
  including PipeWire-Pulse. `/dev/snd` inotify and five-second reconciliation
  remain fallbacks when optional helpers are missing, fail, or daemons restart.
  Subscriptions never capture audio, discard unrelated client events, bound their
  input buffers and are reaped when dropped. No additional system-library version
  is required.

Actual Bluetooth profile transitions still need WirePlumber/headset acceptance;
unit tests prove lifecycle policy, not radio behavior.

## Flatpak Secret Portal and cache policy

Inside a real Flatpak sandbox (`/.flatpak-info`), provider and sync credentials
use **oo7 0.5's encrypted file backend directly**. Secret Portal retrieval occurs
only through explicit Wallet unlock. We deliberately do not use oo7's automatic
PortalNotFound-to-host-wallet fallback: that could silently select a different
credential namespace. No plaintext fallback, empty-vault overwrite, unsafe
broken-item cleanup or automatic migration is introduced.

The decrypted keyring handle is process memory, cleared on lifecycle lock and
shutdown. Status and locked reads do not retrieve a portal secret; concurrent
unlock attempts are single-flight. Native session diagnostics are cached for
five seconds, including negative results, and explicit unlock invalidates the
cache. Actual native Secret Service reads retain the existing passive/no-Unlock
contract. Cached status is not used as permission to read a secret.

Tests exercise encrypted file round-trip, 0600 permissions, incorrect-key
rejection without file mutation, cached/locked states and explicit invalidation.
They do not access the user's vault or Secret Portal.

## ext-foreign-toplevel-list-v1

`get_linux_window_inventory` exposes bounded, completed `identifier`/`appId`
records through `active_window.rs`. Titles are ignored, closed handles removed,
and protocol probing is deadline-bound. Records have deterministic identifier
ordering; incomplete/invalid updates are excluded and removed globals invalidate
the inventory. Excess handles are destroyed. No inventory is cached as active focus.

**This protocol has no activated/focused state.** A single window, `done` event
or list order cannot prove focus. COSMIC/wlroots inventory is supported, but
active-window routing still needs compositor IPC, AT-SPI or a verified IME.
When those are absent it remains Unknown. This is a protocol boundary, not an
excuse to label an arbitrary listed window as the typing target.

## RemoteDesktop Portal v2

Linux input settings now offer explicit keyboard authorization and revoke/forget
controls. Backends expose:

- `get_linux_remote_desktop_status`: memory-only status, never opens a dialog;
- `enable_linux_remote_desktop`: version >= 2, keyboard capability, explicit
  CreateSession/SelectDevices/Start; only one attempt, no consent retry loop;
- `disable_linux_remote_desktop`: close the session and remove the local grant.

`SelectDevices` requests `persist_mode=2` (until explicitly revoked) and passes
any validated saved `restore_token`. The token returned by **Start** (not
SelectDevices, whose response is empty) replaces the previous single-use token.
A grant with no valid replacement removes the stale saved token. Tokens are
reused on the next explicit enable, including after restarting the app; startup
status probes never create sessions or risk displaying a permission dialog.
The compositor remains free to reject persistence or require consent again.

A returned restore token is saved only in the existing secure native vault or
the unlocked oo7 sandbox vault. It never enters provider metadata, sync exports,
logs, browser state or plaintext files. If the vault is unavailable, the current
session may work without persistence and status reports `restoreTokenStored=false`.
Unlock the vault before authorizing if persistence is required. An invalid grant
is not silently retried without a token; use the explicit forget/re-authorize
flow. OS-side permission can also be revoked in desktop settings.

Data-plane calls pin the portal's unique owner. Owner changes, Closed, cancel,
lock and shutdown revoke the session. Authorization cancellation closes a pending
session. Keyboard fallback comes after Fcitx/AT-SPI/IBus and still requires a
live, editable, non-sensitive, readable AT-SPI text/caret proof. A portal grant
alone is not a field identity. No AT-SPI proof means copied/retained output, not
blind GNOME injection.

The adapter sends printable Unicode keysyms, not evdev keycodes, modifiers,
Ctrl+V, terminal commands or ydotool. Control characters and oversized payloads
are rejected before dispatch. Each dispatched key is released even on failure;
the operation is bounded and checks focus/owner/cancellation. The final field
postimage must match before reporting Inserted. Missing/partial receipts are
OutcomeUnknown and are never replayed through another backend. Newer desktops
requiring another injection mechanism may safely reject this path; libei is not
implemented by this batch.

## IBus registration, arbitration and basic commits

The optional GI helper uses the real `IBus.Engine`/`IBus.Factory` API instead of
pretending that InputContext.CommitText is a public method. `enable_linux_ibus`
registers a dynamic OpenLess component; the user must manually select it, for
example with `ibus engine openless`. No global engine is selected automatically.
Linux input settings expose registration/disable and verified-context status.

The helper requires `/usr/bin/python3`, PyGObject and the IBus 1.0 typelib. UI
packages recommend those dependencies; the ordinary Fcitx/AT-SPI/clipboard paths
still work without them. The component passes ordinary physical keys through;
it is a basic OpenLess commit engine, not a replacement Chinese IME/preedit stack.

Fcitx remains first. If a usable Fcitx addon is present, a failed capture does not
redirect to another IME's retained context. AT-SPI is an independent live-field
proof; IBus is eligible only without the competing Fcitx adapter. Do not run two
input managers expecting both to own the same insertion.

IBus commits require this engine's enabled, focused context, known non-sensitive
content type and bounded surrounding/caret snapshot. Password/PIN/terminal,
private/hidden text, selections, stale epochs and multiple focused contexts are
refused. Tickets are single-use and generation-bound. CommitText dispatch is
followed by a surrounding-text receipt; without that receipt the result is
Unknown, never a duplicate fallback. Helper exit/restart cannot redirect an old
ticket to a replacement engine. Private pipes carry content; stderr is not logged.
This first IBus bridge covers ordinary dictation. Ask selection replacement and
full-field edits still require their Fcitx/AT-SPI target contracts and otherwise
retain results; they do not reinterpret an IBus caret as a selection target.

## Packaging and default injection

Every deb/rpm staging root is checked by `check-system-libs.sh` before archiving.
System shared libraries (including libdbus/libpipewire and disguised symlinks)
are rejected; the project-owned Fcitx addon is allowed. Build-host libraries must
remain distribution dependencies, not copied runtime ABI replacements. No
`/dev/uinput`, root/input-group grant or default ydotool path is introduced.

## Automated checks and acceptance boundary

```sh
cargo test --offline --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime
cd openless-all/app && npx tsc --noEmit
# repository root:
git diff --check
```

Rust tests cover stack selection/no replay, meter expiry, sandbox encryption and
cache rules, inventory-vs-focus semantics, keyboard/token validation, IBus proof
state and arbitration, and staged package rejection. Existing isolated D-Bus,
write-unknown, lifecycle, Ask and clipboard tests remain enabled. The IBus proof
self-test uses no real daemon or user field. Real GNOME/COSMIC, Flatpak permission
revocation, headset HFP changes and distro packaging are separate acceptance
matrix items; no blanket all-desktop compatibility claim is made.
