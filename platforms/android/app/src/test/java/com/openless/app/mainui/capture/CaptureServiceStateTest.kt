package com.openless.app.mainui.capture

import org.junit.Assert.*
import org.junit.Test

class CaptureServiceStateTest {
    private fun lease() = CaptureServiceLease(CapturePromotionRequest(1, CaptureOrigin.IME, 2, 3, 4, 5), 6)

    @Test fun malformedRequestsNeverQualify() {
        val request = lease().request
        assertTrue(request.isWellFormed())
        assertFalse(request.copy(admissionId = 0).isWellFormed())
        assertFalse(request.copy(requestId = -1).isWellFormed())
        assertFalse(request.copy(ownerGeneration = 0).isWellFormed())
        assertFalse(request.copy(targetEpoch = -1).isWellFormed())
        assertFalse(request.copy(permissionEpoch = -1).isWellFormed())
    }

    @Test fun permissionAndTupleAloneAreNotAnAcknowledgedPromotion() {
        val state = CaptureServiceState(lease())
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.SessionBound(state.lease, "session")))
        assertFalse(state.acceptsAction(state.lease, "session"))
    }

    @Test fun notificationActionsRequireWholeTupleAndActualBoundSession() {
        val state = CaptureServiceState(lease())
        state.admitPromotion()
        assertFalse(state.acceptsAction(state.lease, "session"))
        state.apply(CaptureServiceEvent.SessionBound(state.lease, "session"))
        assertTrue(state.acceptsAction(state.lease, "session"))
        val wrong = listOf(
            state.lease.copy(serviceGeneration = 7),
            state.lease.copy(request = state.lease.request.copy(admissionId = 9)),
            state.lease.copy(request = state.lease.request.copy(requestId = 9)),
            state.lease.copy(request = state.lease.request.copy(origin = CaptureOrigin.OVERLAY)),
            state.lease.copy(request = state.lease.request.copy(ownerGeneration = 9)),
            state.lease.copy(request = state.lease.request.copy(targetEpoch = 9)),
            state.lease.copy(request = state.lease.request.copy(permissionEpoch = 9)),
        )
        for (candidate in wrong) {
            assertFalse(state.acceptsAction(candidate, "session"))
            assertEquals(CaptureServiceState.Effect.IGNORED,
                state.apply(CaptureServiceEvent.ReleaseConfirmed(candidate, "session")))
        }
        assertFalse(state.acceptsAction(state.lease, "other"))
        assertFalse(state.released)
    }

    @Test fun stopRequestAndQuarantineNeverImplyRelease() {
        val state = CaptureServiceState(lease())
        state.admitPromotion()
        state.apply(CaptureServiceEvent.SessionBound(state.lease, "session"))
        state.markEndRequested()
        assertFalse(state.acceptsAction(state.lease, "session"))
        assertFalse(state.released)
        assertEquals(CaptureServiceState.Effect.UPDATE,
            state.apply(CaptureServiceEvent.Quarantined(state.lease, "session")))
        assertTrue(state.quarantined)
        assertFalse(state.released)
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.ReleaseConfirmed(state.lease, "old")))
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.ReleaseConfirmed(state.lease, "session")))
        assertFalse(state.released)
    }

    @Test fun quarantineCanReplayBeforeBindingButNeverAcceptLateRelease() {
        val state = CaptureServiceState(lease())
        state.admitPromotion()
        assertEquals(CaptureServiceState.Effect.UPDATE,
            state.apply(CaptureServiceEvent.Quarantined(state.lease, "session")))
        assertEquals("session", state.sessionId)
        assertTrue(state.quarantined)
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.ReleaseConfirmed(state.lease, "session")))
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.UnboundAdmissionRetired(state.lease)))
        assertFalse(state.released)
    }

    @Test fun provenUnboundRetirementCannotRetireAnAlreadyBoundSession() {
        val unbound = CaptureServiceState(lease())
        unbound.admitPromotion()
        assertEquals(CaptureServiceState.Effect.RELEASE,
            unbound.apply(CaptureServiceEvent.UnboundAdmissionRetired(unbound.lease)))
        assertTrue(unbound.released)
        val bound = CaptureServiceState(lease())
        bound.admitPromotion()
        bound.apply(CaptureServiceEvent.SessionBound(bound.lease, "session"))
        assertEquals(CaptureServiceState.Effect.IGNORED,
            bound.apply(CaptureServiceEvent.UnboundAdmissionRetired(bound.lease)))
        assertFalse(bound.released)
    }

    @Test fun lateBindingCannotRetargetOrReviveReleasedState() {
        val state = CaptureServiceState(lease())
        state.admitPromotion()
        state.apply(CaptureServiceEvent.SessionBound(state.lease, "session"))
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.SessionBound(state.lease, "other")))
        assertEquals("session", state.sessionId)
        state.apply(CaptureServiceEvent.ReleaseConfirmed(state.lease, "session"))
        assertEquals(CaptureServiceState.Effect.IGNORED,
            state.apply(CaptureServiceEvent.SessionBound(state.lease, "session")))
        assertFalse(state.acceptsAction(state.lease, "session"))
    }
}
