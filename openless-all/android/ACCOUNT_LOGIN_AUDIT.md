# Native Android account login audit

Authority: `docs/design/mobile-ui-wireframe.html` (`renderAccountScreen`, `accountSyncPass`, `accountSyncServer`, `accountSyncRestore`), Core Marketplace OAuth, Android native source. No WebView or Tauri login path is introduced.

## Confirmed defects in the previous package

1. Begin-sign-in only stored a UI ticket. Copying the code, opening the browser and checking authorization each required a separate tap; no automatic poll existed.
2. The UI ticket lived only in a ViewModel and the secret `device_code` only in Core's in-memory registry. Restoring just the public session ID cannot recover a killed process.
3. Account commands used the screen request scope. `MainActivity.onStop` disposes that screen and closes the scope, suppressing callbacks even when native work has completed. A late start result could therefore be lost.
4. Android used the E2EE sign-in facade for ordinary account login. After Marketplace had exchanged, verified and saved the token, that facade made a second `/user` request for encrypted-sync numeric identity. A transient failure there turned an already-successful account login into `sign_in_required`.
5. Core consumed the device code before `/user` but did not durably checkpoint the exchanged token. A temporary `/user` failure or process death could lose the only usable token.
6. OAuth inherited Marketplace's ten connection retries, and the UI replaced errors with a generic network/password/sync message. Configuration, transport, storage and authorization problems were indistinguishable.
7. The login action was hidden if the separate account-status read failed, and a late pre-login account read could overwrite a newly authorized UI state.

## Request/security audit

The existing production client ID and `read:user` scope are retained. GitHub device-code, access-token and user endpoints, form encoding, grant type, JSON Accept header and User-Agent are tested. An anonymous device-code request using the configured client ID returned HTTP 200 and the expected verification URI during the audit; this is not proof of a real user's authorization or the phone's network reachability.

TLS verification remains enabled, credentials never follow redirects, verification URI must be exactly `https://github.com/login/device`, and `INTERNET` permission remains present. There was no evidence justifying disabling TLS or replacing the OAuth client ID. OAuth now has a bounded connect retry budget with fixed, value-free failure categories; the UI distinguishes timeout, secure-connection, storage and configuration failures. No tokens, device codes, request bodies or raw responses are logged.

## Ownership and durable state

- `NativeAccountFlow` owns an Activity-retained, screen-independent command scope and a foreground-only poll scheduler. It holds public metadata only, never a device code or token, and retains no Activity reference.
- `MainActivity.onResume` and post-startup capability delivery resume recovery; `onPause` stops scheduling. Recovery works without visiting the account page. Activity/screen disposal does not cancel the native login operation or erase the durable ticket.
- Core opt-in persistence uses the credential store's controlled Application account `github.device_flow`. Other hosts remain opt-out by default.
- Android stores it in `files/OpenLess/pending-account-login.enc.json`, using verified encrypted v2 envelope persistence, app-owned Keystore crypto and distinct account-bound AAD. The record includes device/user codes, verification URI, absolute expiry, interval, flow ID, bound OAuth endpoints/client ID and (when present) the exchanged-but-not-yet-verified token.
- Native begin returns public authorization metadata **only after secure persistence succeeds**. Only then does the live Activity automatically copy the user code and issue `Intent(ACTION_VIEW, Uri.parse(url))`. The code-copy button, browser-reopen button and cancel action remain available. Browser/clipboard failures have explicit fallback text.
- Cold start reloads only an unexpired, schema-valid, endpoint/client-bound record. It conservatively observes a complete poll interval before exchanging. `slow_down` persists the increased interval. Concurrent polls are fenced.
- After receiving an access token, Core durably checkpoints it **before** requesting `/user`. Recovery retries user verification rather than exchanging an already-consumed device code again.
- Account token commit and cancellation are ordered through the persistence gate. Terminal authorization, denial, expiry and cancellation clean the pending record before acknowledgment. An app that is not running cannot delete a file at a wall-clock deadline; expired records are unusable and are removed on the next recovery read.
- If the process dies between account commit and ticket deletion/delivery, recovery reconciles the real stored account. A revision fence prevents stale UI status reads from replacing a newly authorized state. Failed cancellation stops automatic polling and invites an explicit cleanup retry rather than silently authorizing afterward.

## Prototype state mapping

| State | Native presentation |
|---|---|
| Signed out | Centered 84dp avatar, 22sp welcome heading, cross-device sync subtitle, separate GitHub group and sign-in action |
| Authorizing | Native GitHub group; 20sp monospaced code with copy glyph, live expiry text, inline browser-reopen/cancel actions, automatic-check notice and native busy indicator |
| Signed in | Account initial/name and verified/restart-retained subtitle; verified GitHub row, E2EE group, destructive account actions in prototype order |
| Navigation | Centered account title with same-line native chevron-back and refresh glyph buttons; standard Android touch targets |
| Errors | Explicit, non-secret configuration/network/storage/browser/expiry/cancellation feedback; no fabricated success or zero-conflict counts |

Existing E2EE password/server/restore/action sheets remain native, connected to Core and independent from ordinary account login. A numeric GitHub identity is still required and verified by Core before encrypted synchronization; a UI login name is never used as the E2EE isolation key.

## Validation

- Core HTTP contracts: endpoint/form/header correctness; durable cold-start completion; post-exchange process death and transient user-verification failure; slow-down persistence; expiry/cancellation cleanup; no public ticket when secure persistence fails; existing Marketplace cancellation/redirect/proxy contracts.
- Android Rust: encrypted pending record, restore via JNI without exposing `device_code`, terminal removal and expired-record cleanup, plus the complete host suite.
- Robolectric: clipboard and automatic browser Intent only after native acknowledgment; foreground return; new controller/process restoration; cancellation/expiry; browser re-open; failed begin; callback survival after screen disposal; real Activity onResume/cold-start hooks without an account screen, plus the complete JVM suite.

Final validation for this change:

- Android Rust: **157 unit tests + 3 integration tests passed**.
- Core Marketplace HTTP regression contracts: **18 passed**; new durable-device-flow HTTP contracts: **4 passed**.
- Complete Robolectric/JVM suite: **653 passed, 0 failures/errors/skips** (including **18 account-view/controller cases** and the Activity foreground/cold-start lifecycle case).
- Fresh ARM64 release-profile `.so` in the Debug APK was byte-compared to its staged build output; APK signature, alignment and ARM64-only payload checks passed. The existing false production-readiness marker is unchanged.
- `adb -s 192.168.1.24:5555 install -r /data-win/openless-cache/agent/scratch/OpenLess-android-account-login-arm64-debug.apk` returned **Success**.
- APK SHA-256: `3764df5284b03f953bb2215c28cd60fdbec0269cabccfd85dfb2cee33ae00a3d`.

The phone was online but its UI dump showed the lock screen during this audit. No screen lock or GitHub consent was bypassed. A real user's GitHub credentials/authorization are not automated. Production sign-in must not be described as manually verified unless the user actually completes GitHub consent. The local Debug distribution gate remains unchanged.
