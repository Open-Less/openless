package com.openless.app.mainui.capture

/** Immutable identity of an explicitly user-initiated, pre-registered admission.
 * An Intent carrying these strings is NOT itself permission or user-action proof.
 */
enum class CaptureOrigin { MAIN, IME, OVERLAY }

/** Rust u64 values are mapped only within the positive signed-JNI Long range. */
data class CapturePromotionRequest(
    val admissionId: Long,
    val origin: CaptureOrigin,
    val requestId: Long,
    val ownerGeneration: Long,
    val targetEpoch: Long,
    val permissionEpoch: Long,
) {
    fun isWellFormed(): Boolean = admissionId > 0 && requestId > 0 && ownerGeneration > 0 &&
        targetEpoch >= 0 && permissionEpoch >= 0
}

data class CaptureServiceLease(val request: CapturePromotionRequest, val serviceGeneration: Long)
enum class CaptureEndAction { STOP, CANCEL }
enum class CapturePromotionFailure {
    PERMISSION_MISSING, ADMISSION_REJECTED, BACKGROUND_START_REJECTED,
    PLATFORM_PROMOTION_REJECTED, GATEWAY_UNAVAILABLE, SERVICE_BUSY, OBSERVER_UNAVAILABLE,
}

sealed class CaptureServiceEvent {
    abstract val lease: CaptureServiceLease
    data class SessionBound(override val lease: CaptureServiceLease, val sessionId: String) : CaptureServiceEvent()
    /** Proven pre-session retirement from the registry, not generic start failure. */
    data class UnboundAdmissionRetired(override val lease: CaptureServiceLease) : CaptureServiceEvent()
    /** May only be emitted after the real recorder has stopped and released.
     * Neither stop-command completion nor generic Core "done" is sufficient.
     */
    data class ReleaseConfirmed(override val lease: CaptureServiceLease, val sessionId: String) : CaptureServiceEvent()
    data class Quarantined(override val lease: CaptureServiceLease, val sessionId: String) : CaptureServiceEvent()
}

/** Implemented by the process-owned Application. No default/always-OK gateway.
 * Methods are called on the Android main thread. The implementation must bind
 * the real originating UI action + target/owner epoch to the native admission,
 * not merely check RECORD_AUDIO, current-IME, overlay permission, or dataReady.
 */
interface CaptureGateway {
    fun validateLaunch(request: CapturePromotionRequest): Boolean
    /** Claims one live admission for this exact Service generation. No audio is started. */
    fun claimService(lease: CaptureServiceLease): Boolean
    /** Called ONLY after Android has accepted microphone FGS promotion. A false
     * result must mean no audio/Core start was admitted; it is safe to retire.
     * Core session reservation/start belongs to the caller, never the Service.
     */
    fun promoted(lease: CaptureServiceLease): Boolean
    fun launchFailed(request: CapturePromotionRequest, failure: CapturePromotionFailure)
    fun promotionFailed(lease: CaptureServiceLease, failure: CapturePromotionFailure)
    /** Atomically register observer and replay current binding/teardown state,
     * then future events: never lose release between snapshot and subscription.
     * Close only unsubscribes this observer; it must not cancel another owner.
     */
    fun observe(lease: CaptureServiceLease, observer: (CaptureServiceEvent) -> Unit): AutoCloseable
    /** Enqueue identity-bound end intent; never infer release from this return. */
    fun requestEnd(lease: CaptureServiceLease, sessionId: String, action: CaptureEndAction): Boolean
    /** Revoke only this service generation's lease and arrange native teardown
     * if it owns capture. Do not globally cancel the latest unrelated session.
     */
    fun revokeService(lease: CaptureServiceLease)
}

interface CaptureGatewayOwner { val captureGateway: CaptureGateway }
