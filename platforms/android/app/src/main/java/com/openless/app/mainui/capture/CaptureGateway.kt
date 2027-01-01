package com.openless.app.mainui.capture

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
    /** Emitted after the underlying recorder has stopped and released. */
    data class ReleaseConfirmed(override val lease: CaptureServiceLease, val sessionId: String) : CaptureServiceEvent()
    data class Quarantined(override val lease: CaptureServiceLease, val sessionId: String) : CaptureServiceEvent()
}

/** Process-owned gateway binding UI capture admissions to native sessions. */
interface CaptureGateway {
    fun validateLaunch(request: CapturePromotionRequest): Boolean
    /** Claims one live admission for this exact Service generation. No audio is started. */
    fun claimService(lease: CaptureServiceLease): Boolean
    /** Acknowledges microphone FGS promotion for this service lease. */
    fun promoted(lease: CaptureServiceLease): Boolean
    fun launchFailed(request: CapturePromotionRequest, failure: CapturePromotionFailure)
    fun promotionFailed(lease: CaptureServiceLease, failure: CapturePromotionFailure)
    /** Registers an observer and replays current binding/teardown state atomically. */
    fun observe(lease: CaptureServiceLease, observer: (CaptureServiceEvent) -> Unit): AutoCloseable
    /** Enqueue identity-bound end intent; never infer release from this return. */
    fun requestEnd(lease: CaptureServiceLease, sessionId: String, action: CaptureEndAction): Boolean
    /** Revokes this service lease and triggers native teardown if it owns capture. */
    fun revokeService(lease: CaptureServiceLease)
}

interface CaptureGatewayOwner { val captureGateway: CaptureGateway }
