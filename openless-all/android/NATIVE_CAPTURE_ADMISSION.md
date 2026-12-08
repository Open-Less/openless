# Native recording admission — required before enabling capture

This is the integration contract for the new Android host, **not a declaration
that recording or the overlay is operational**. Distribution/capture capability
flags remain false until the service, Core session, ASR and delivery paths work.

## Android rules verified against primary documentation

- [Background FGS restrictions](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start): general background-service exemptions and camera/microphone while-in-use exemptions are different. Current IME, selected keyboard or overlay visibility must not be treated as an automatic microphone authorization. A granted `RECORD_AUDIO` bit is necessary but not sufficient.
- [Microphone service type](https://developer.android.com/develop/background-work/services/fgs/service-types#microphone): the manifest/service type, permission and actual microphone `startForeground` promotion must agree. An enqueued Intent is not a promotion receipt.
- [FGS launch](https://developer.android.com/develop/background-work/services/fgs/launch): promotion may fail because of permissions, background-start restrictions or invalid type/configuration. Preserve these failures and explain recovery; do not fake a recording frame.
- [Notification permission](https://developer.android.com/develop/ui/views/notifications/notification-permission): FGS still needs a notification, but notification permission is not microphone permission and denial alone is not an invented capture failure.
- [Audio-input sharing](https://developer.android.com/media/platform/sharing-audio-input): actual capture can be silenced/restricted. Do not synthesize waveform/PCM to hide it.

## Process-local, one-shot admission

Use a process-local registry, never a SharedPreferences `isReady` boolean.

1. A real MAIN/IME/OVERLAY user handler creates an admission bound to origin,
   request ID, owner instance generation, IME target epoch where applicable,
   cancellation/permission epoch, and monotonic action identity.
2. A true visible/resumed main Activity or a specifically successful microphone
   FGS promotion provides the relevant eligibility evidence. Backend readiness,
   registered JNI Context and the special-use runtime service are not that proof.
3. The specific Core start reserves its real session ID and binds that one
   admission exactly once. Unknown sessions, old requests, replaced owners and
   expired/canceled starts must not acquire a lease by default.
4. `authorize(sessionId)` validates that existing binding and live evidence only.
   It must not request permissions, start a service, open an Activity, or change
   system settings. Recheck at the actual `AudioRecord.startRecording` boundary.
5. Revocation routes a session-bound stop/cancel. Other producers' frames are
   mirrors, not ownership transfers or permission to cancel their sessions.

The old IME start wrapper polls Core once to discover a reservation. That is not
by itself a sufficient new admission hook: synchronous preparation could reach
the recorder during that first poll. The host must bind the reservation before
its recorder authorization runs. Core now exposes
`start_dictation_with_reservation_observer(options, on_reserved)`: after Core
reserves the actual ID, a synchronous bookkeeping observer binds the host request
before context/credential awaits or engine start. Observer rejection/panic retires
only that reservation. The original start API delegates with a no-op observer, so
existing hosts retain their API. Four focused tests and the complete Core unit
suite passed; the native host still needs to connect this boundary to its trusted
admission registry. Do not grant an arbitrary unknown session inside `authorize`
to work around this ordering.

## Resource and acknowledgement boundaries

- Do not mark overlay recording as started merely because a void JNI spawn
  returned; use request → started/error → actual session identity.
- An admission waiting for promotion must not capture. UI permission success does
  not automatically replay an earlier start request.
- Sticky starts, automatic overlay reconcile and `ACTION_SHOW` may display only;
  they do not authorize microphone capture.
- Retain the microphone FGS/lease through actual recorder teardown. Stop requested,
  Core terminal state, or a timeout waiting for an OEM release is not proof that
  `AudioRecord.release` completed.
- The recorder adapter reports teardown with the matching session ID and a typed
  confirmation result. SDK release success allows a release receipt; JNI failure
  or an unknown result quarantines that owner and must not authorize FGS demotion
  or a new capture. A blocked/unfinished release sends no completion receipt.
  This is SDK confirmation, not proof of physical OEM hardware shutdown. It is
  distinct from runtime fault and processing/result completion.
- Start rejection before opening capture is settled by the start result; partial
  JNI allocation must clean up its own resources. An abandoned startup may delete
  only its own newly created archives, never a previously delivered recording.

## Entry-specific behavior

MAIN: user starts from real foreground UI. For background continuation, promote
and bind microphone FGS before leaving; otherwise revoke capture on loss of UI
eligibility. Notification stop/cancel is bound to the actual session.

IME: preserve sensitive-field checks and requestId/targetEpoch/sessionId. A
current visible IME proves source/target ownership, not a blanket while-in-use
exception. Accept a platform-approved promotion only with a real receipt and live
identity; on rejection offer an explicit visible app/notification path, not an
invisible warmup or permission escalation.

OVERLAY: preserve tap/hold/swipe behavior and real attached-window state. Obtain
and bind actual promotion confirmation, then start Core. Promotion failure only
revokes that attempt; never globally cancel IME/main recording. Do not demote the
unique microphone service before actual capture release.

## Required mocked/runtime gates

Reject permission-only, backend-only, specialUse-only, queued-promotion-only,
wrong-session, old-request, replaced-owner/service and revoked leases. A real
matching live admission may proceed once; duplicates must not revive it. Fault
and release must be session-routed. Validate teardown order and no synthetic
waveform/PCM. Mock gates and local Android compilation do not replace device/OEM
validation; this session has not operated a device or microphone.
