# Linux desktop sessions, voice editing and Ask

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
  streams and rejects new ones while unsafe. The runtime revokes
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

## Native desktop and command socket

[The Linux bootstrap](../../openless-all/desktop/linux/main.rs) connects [the desktop runtime](../../openless-all/linux/runtime/src/desktop.rs) to GPUI over a bounded channel. The command-line client uses the local control socket. Desktop launch, session locking and tray commands share the same backend and storage namespace.

The selection shortcut invokes ordinary polish when voice instructions are disabled. With voice instructions enabled, press again to finish recording. The Ask conversation can apply an edit to a retained selection or keep the prior preview. A full-field Voice Edit commit or undo requires the original text field to regain focus during the countdown.

The native Ask composer accepts PNG, JPEG and text PDFs. Attachment scopes, source validation and entry settings live in [openless-ask-host](../../openless-all/app/crates/openless-ask-host/src/). The [CLI adapter](../../openless-all/linux/runtime/src/ask.rs) keeps the existing command names for local clients. The desktop and CLI use separate conversations and revoke outstanding work on session changes.

## Verification

Run `./build check linux --no-package` on Linux. The [desktop smoke check](../../.github/actions/smoke-desktop/action.yml) starts an installed DEB under private X11 and Wayland sessions and checks the capsule position, accessibility, Ask input, closing and reopening. Run `./build linux` to produce distribution packages. See [the Linux guide](../linux-cli-and-fallbacks.md) for the available input methods and fallback order.
