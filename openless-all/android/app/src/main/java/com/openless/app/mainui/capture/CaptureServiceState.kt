package com.openless.app.mainui.capture

/** Session/tuple filtering independent of Android; notification lifecycle is not
 * inferred from a global recording frame, stop request, or timeout.
 */
internal class CaptureServiceState(val lease: CaptureServiceLease) {
    enum class Effect { IGNORED, UPDATE, RELEASE }
    var sessionId: String? = null
        private set
    var quarantined: Boolean = false
        private set
    var released: Boolean = false
        private set
    var endRequested: Boolean = false
        private set
    private var promoted = false

    fun markEndRequested() { endRequested = true }

    fun admitPromotion() { check(!released); promoted = true }
    fun quarantineUncertainPromotion() { if (!released) { promoted = true; quarantined = true } }
    fun acceptsAction(candidateLease: CaptureServiceLease, candidateSession: String): Boolean =
        promoted && !released && !quarantined && !endRequested && candidateLease == lease &&
            sessionId != null && sessionId == candidateSession

    fun apply(event: CaptureServiceEvent): Effect {
        if (!promoted || released || event.lease != lease) return Effect.IGNORED
        val incomingSession = when (event) {
            is CaptureServiceEvent.SessionBound -> event.sessionId
            is CaptureServiceEvent.ReleaseConfirmed -> event.sessionId
            is CaptureServiceEvent.Quarantined -> event.sessionId
            is CaptureServiceEvent.UnboundAdmissionRetired -> null
        }
        if (incomingSession != null && (incomingSession.isBlank() || incomingSession.length > 256)) return Effect.IGNORED
        return when (event) {
            is CaptureServiceEvent.UnboundAdmissionRetired -> {
                if (sessionId != null || quarantined) Effect.IGNORED
                else { released = true; Effect.RELEASE }
            }
            is CaptureServiceEvent.SessionBound -> {
                if (sessionId != null && sessionId != event.sessionId) Effect.IGNORED
                else { sessionId = event.sessionId; Effect.UPDATE }
            }
            is CaptureServiceEvent.Quarantined -> {
                if (sessionId != null && sessionId != event.sessionId) Effect.IGNORED
                else { sessionId = event.sessionId; quarantined = true; Effect.UPDATE }
            }
            is CaptureServiceEvent.ReleaseConfirmed -> {
                // Quarantine is permanent for this owner: an old delayed success
                // must never clear unknown release or demote its notification.
                if (quarantined || sessionId != event.sessionId) Effect.IGNORED
                else { released = true; Effect.RELEASE }
            }
        }
    }
}
