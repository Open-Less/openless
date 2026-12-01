# Process-local capture admission registry

This is a pure Rust state machine, not an Android authorization oracle or an
operational recording/overlay claim. It has no JNI, Activity, service-start,
permission-request or Core cancellation side effects. The host must supply
fresh trusted lifecycle/platform evidence and route returned actions correctly.
It must not fill live evidence by copying the registry's last successful state.
Distribution and capture capabilities remain false until end-to-end ports and
service integration are validated.

## Trusted entry and identity

`CaptureLeaseRegistry::new()` starts with no owners, no granted permission and
no admitted sessions. Register actual owner evidence with `set_owner` and an
explicit current `set_permission(epoch, granted)` observation. Epoch zero can be
an explicit first observation; an implicit default does not grant permission.
After that, a conflicting same epoch or an older epoch is rejected.

A genuine user handler calls `begin(UserAction, now, ttl)`:

- origin: Main / Ime / Overlay;
- positive request_id, owner_generation and action_id;
- independent target_epoch (IME editor ownership), permission_epoch;
- current monotonic Instant and positive TTL no greater than 30 seconds.

Request/action IDs must strictly increase within an owner instance. Permission
or eligibility rejection still consumes those IDs; permission success or a
resumed UI must not automatically replay a previous tap. New owner generations
may restart their own counter; older owner/target events are rejected. Numeric
values crossing the Kotlin bridge stay in the nonnegative signed-Long domain,
with positive admission/request/owner/service identities.

`AdmissionId::from_raw` only parses an identity; it does not create an admission.
Bootstrap, context registration, backend readiness, current IME selection,
canDrawOverlays and specialUse service status are not accepted as microphone
eligibility.

## Promotion and reservation ordering

`promoted(PromotionReceipt, now)` accepts the complete registered identity tuple
only after a real microphone `startForeground` success. It rejects duplicates,
stale/zero service generations and another still-owned microphone service.
Service generations must be process-local monotonic positive values (Kotlin's
AtomicLong), not random numbers. Restarting the process creates a new registry
and generation namespace.

The Core reservation observer then calls `bind(admission_id, actual_session,
now)` exactly once, **before any context/engine await or recorder start**. The
registry never invents a Core session ID. Only Main's truly active visible/
resumed UI, or a matching live microphone promotion receipt, can allow binding.
IME/current-editor and attached Overlay evidence establish ownership but are
not blanket while-in-use exemptions: they also need actual microphone promotion.

`authorize(session, now, LiveEvidence)` only validates an existing binding. It
never creates a lease, prompts, launches, or promotes. The host must invoke it
again at the actual AudioRecord start boundary with live permission/owner/
service observations. Unknown/wrong sessions, replaced targets/owners, stale
permission epochs, missing service proof and revoked/expired starts fail closed.

Only an actual recording-start acknowledgment may call `capture_started` to
retire the short start deadline for a long recording. A void JNI spawn, queued
Intent, fake waveform or permission prompt cannot call it. Lifetime revocation
and live checks still apply after capture starts.

## Revocation is not release

`set_permission`, `set_owner`, `revoke_request`, `revoke_owner` and
`service_destroyed` return `RevokedLease` identities plus **only the matching
session_to_cancel**, if bound. They never globally cancel another producer and
never produce a demotion permit. Service destruction is not AudioRecord release.
A Main UI losing visibility is revoked unless its microphone continuation was
already promoted; a promotion obtained after revocation cannot revive it.

The recorder's typed cleanup result must be routed to
`released(actual_session, Result<(), BackendError>)`:

- Confirmed returns a ReleasePermit preserving the full tuple and actual session.
- Err returns Quarantined and blocks new capture process-wide. A stale later Ok
  does not undo quarantine or demote a newer owner.
- Unknown/old/duplicate release events fail without changing another session.
- Stop requested, Core terminal state, an OEM timeout, or a destroyed service
  cannot be substituted for this result.

The service gateway must match admission/request/origin/owner/target/permission/
service generations and session before acting on a permit. This models SDK
confirmation, not physical OEM microphone state.

## Starts that never reached capture

`abandon_unbound(admission_id)` is the safe early-retire path for a busy/rejected
Core start **only while no session has ever bound**. It atomically settles and
revokes the admission, so a late reservation observer cannot bind it. Its
ReleasePermit has `session_id: None`; the Kotlin service should use a distinct
UnboundAdmissionRetired event, not invent an empty session ID. Once bound, this
method rejects; actual release confirmation is required.

`settle_start_without_native_capture(id, session)` is reserved for a trusted
recorder-preflight outcome proving no native object was acquired, not arbitrary
Core errors, request cancellation or timeout. It rejects wrong identity or an
already-started capture. Do not use it merely because no started UI frame arrived.
Partial AudioRecord allocation cleanup must use the real typed released result.

## Limits and host responsibilities

- This module cannot verify the truth of supplied OS evidence. Only trusted
  native UI/service bridges should call its mutation methods, never arbitrary
  JSON UI arguments pretending to be promotion receipts.
- The host owns timeout scheduling and must revoke/settle expired unbound
  requests. The model rejects expired starts but does not run a background timer.
- At most 256 unsettled/recent admissions are held; settled tombstones are pruned
  in bounded batches. Current owner request/action high-water marks and highest
  service generation survive pruning. Caller bugs that leave starts unsettled
  fail closed at the cap rather than allocate unbounded memory.
- Quarantine has no automatic reset, because the module has no independent proof
  that unknown native resources are gone. A fresh process resets this state.
- The Core reservation hook and actual Kotlin service promotion/demotion must be
  integrated and tested by the host. These model tests do not use a device,
  microphone, permission request or user data.

## Verified evidence

The real production module is included directly by an isolated scratch crate:
`/data-win/openless-cache/agent/scratch/android-capture-lease-tests`.

21 tests pass: unknown/bootstrap denial; one-shot session binding; permission/
current-IME/attached-overlay-only denial; queued versus promoted service;
receipt mismatch/duplicate rejection; action replay/deadlines; permission regrant
and denied-action consumption; live target/owner rechecks; owner replacement;
Main visibility handoff; revoke versus true release; quarantine; stale service/
release isolation; cross-origin revocation; unbound retire/late bind rejection;
actual started acknowledgment; explicit epoch-zero observation; signed-range
validation. The parent performs host/Core observer and actual Android integration
checks separately; no end-to-end readiness is claimed here.

Authoritative platform rules:
- https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
- https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions
