package com.openless.app.mainui.capture

import android.app.Application
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class NativeCaptureGatewayTest {
    private val request = CapturePromotionRequest(1, CaptureOrigin.IME, 2, 3, 4, 5)
    private val lease = CaptureServiceLease(request, 6)
    private val session = "12345678-1234-1234-1234-123456789abc"
    private val other = "22345678-1234-1234-1234-123456789abc"
    private class Fixture : CaptureControlTransport {
        val calls = mutableListOf<JSONObject>()
        var reply: (JSONObject) -> Any? = { if (it.getString("op") == "snapshot") JSONArray() else true }
        override fun control(requestJson: String): String {
            val request = JSONObject(requestJson); calls += request
            return JSONObject().put("ok", true).put("value", reply(request) ?: JSONObject.NULL).toString()
        }
    }
    private fun event(kind: String, candidate: CaptureServiceLease = lease, id: String? = session): JSONObject = JSONObject()
        .put("kind", kind).put("admissionId", candidate.request.admissionId)
        .put("origin", candidate.request.origin.name).put("requestId", candidate.request.requestId)
        .put("ownerGeneration", candidate.request.ownerGeneration).put("targetEpoch", candidate.request.targetEpoch)
        .put("permissionEpoch", candidate.request.permissionEpoch).put("serviceGeneration", candidate.serviceGeneration)
        .also { if (id != null) it.put("sessionId", id) }
    private fun requestReply(candidate: CapturePromotionRequest = request) = event("bound", CaptureServiceLease(candidate, 6))
        .also { it.remove("kind"); it.remove("serviceGeneration"); it.remove("sessionId") }
    private fun failure(block: () -> Unit) { assertNotNull(runCatching(block).exceptionOrNull()) }

    @Test fun constructionAndPermissionUpdateNeverStartOrInitializeCore() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f)
        assertTrue(f.calls.isEmpty())
        gateway.setPermission(7, true)
        assertEquals(listOf("set_permission"), f.calls.map { it.getString("op") })
        assertEquals(7, f.calls.single().getLong("epoch"))
        gateway.close()
        assertEquals(1, f.calls.size)
    }
    @Test fun trustedLifecycleAndActionAreExplicitAndReplyMustMatchIdentity() {
        val f = Fixture(); f.reply = { if (it.getString("op") == "begin") requestReply() else true }
        val gateway = NativeCaptureGateway(f)
        gateway.setOwner(CaptureOrigin.IME, 3, 4, true, false, true)
        assertEquals(request, gateway.beginUserAction(CaptureOrigin.IME, 2, 3, 4, 5, 8, 1000))
        assertEquals(listOf("set_owner", "begin"), f.calls.map { it.getString("op") })
        f.reply = { requestReply(request.copy(permissionEpoch = 99)) }
        failure { gateway.beginUserAction(CaptureOrigin.IME, 2, 3, 4, 5, 9, 1000) }
    }
    @Test fun serviceControlsSendFullFlatTupleAndNoRecordingCommand() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f)
        assertTrue(gateway.validateLaunch(request)); assertTrue(gateway.claimService(lease)); assertTrue(gateway.promoted(lease))
        assertTrue(gateway.requestEnd(lease, session, CaptureEndAction.STOP))
        gateway.revokeService(lease)
        for (call in f.calls) {
            assertEquals(1, call.getLong("admissionId")); assertEquals("IME", call.getString("origin"))
            assertEquals(2, call.getLong("requestId")); assertEquals(3, call.getLong("ownerGeneration"))
            assertEquals(4, call.getLong("targetEpoch")); assertEquals(5, call.getLong("permissionEpoch"))
            if (call.getString("op") != "validate_launch") assertEquals(6, call.getLong("serviceGeneration"))
        }
        assertEquals(listOf("validate_launch", "claim_service", "promoted", "request_end", "revoke_service"), f.calls.map { it.getString("op") })
    }
    @Test fun permissionBitAndMalformedIdsCannotInventSuccessfulAdmission() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f)
        assertFalse(gateway.validateLaunch(request.copy(admissionId = 0)))
        assertFalse(gateway.claimService(lease.copy(serviceGeneration = 0)))
        assertFalse(gateway.requestEnd(lease, "not-a-session", CaptureEndAction.CANCEL))
        assertTrue(f.calls.isEmpty())
        failure { gateway.setPermission(-1, true) }
        failure { gateway.beginUserAction(CaptureOrigin.MAIN, 2, 3, 4, 5, 0, 1000) }
    }
    @Test fun transportExceptionOrBadEnvelopeDoesNotBecomeSafeFalsePromotion() {
        val gateway = NativeCaptureGateway(CaptureControlTransport { throw IllegalStateException("unknown after dispatch") })
        failure { gateway.promoted(lease) }
        val rejected = NativeCaptureGateway(CaptureControlTransport { "{\"ok\":false,\"error\":\"rejected\"}" })
        failure { rejected.promoted(lease) }
        val explicitFalse = NativeCaptureGateway(CaptureControlTransport { "{\"ok\":true,\"value\":false}" })
        assertFalse(explicitFalse.promoted(lease))
        for (raw in listOf("{\"ok\":\"true\",\"value\":true}", "{\"ok\":true}", "{\"ok\":true,\"value\":\"true\"}")) {
            failure { NativeCaptureGateway(CaptureControlTransport { raw }).promoted(lease) }
        }
    }
    @Test fun snapshotReplaysBoundThenTypedReleaseAndDuplicatesAreDropped() {
        val f = Fixture(); f.reply = { JSONArray().put(event("bound")).put(event("released")) }
        val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        gateway.observe(lease, events::add)
        assertEquals(listOf(CaptureServiceEvent.SessionBound(lease, session), CaptureServiceEvent.ReleaseConfirmed(lease, session)), events)
        gateway.onCoreEvent("capture:event", event("released").toString())
        gateway.onCoreEvent("capture:event", event("bound").toString())
        assertEquals(2, events.size)
    }
    @Test fun eventBeforeObserveIsRetainedAndSnapshotCannotOverwriteQuarantine() {
        val f = Fixture(); f.reply = { JSONArray().put(event("bound")).put(event("released")) }
        val gateway = NativeCaptureGateway(f)
        gateway.onCoreEvent("capture:event", event("quarantined").toString())
        val events = mutableListOf<CaptureServiceEvent>(); gateway.observe(lease, events::add)
        assertEquals(listOf(CaptureServiceEvent.SessionBound(lease, session), CaptureServiceEvent.Quarantined(lease, session)), events)
    }
    @Test fun reentrantEventDuringSnapshotIsNotLostAndWinsOverOldSuccess() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f)
        f.reply = {
            gateway.onCoreEvent("capture:event", event("quarantined").toString())
            JSONArray().put(event("bound")).put(event("released"))
        }
        val events = mutableListOf<CaptureServiceEvent>(); gateway.observe(lease, events::add)
        assertTrue(events.last() is CaptureServiceEvent.Quarantined)
        assertFalse(events.any { it is CaptureServiceEvent.ReleaseConfirmed })
    }
    @Test fun wrongTupleWrongSessionUnknownAndInvalidUuidNeverRetargetObserver() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        gateway.observe(lease, events::add)
        gateway.onCoreEvent("capture:event", event("bound").toString())
        gateway.onCoreEvent("capture:event", event("released", lease.copy(serviceGeneration = 7)).toString())
        gateway.onCoreEvent("capture:event", event("released", id = other).toString())
        gateway.onCoreEvent("capture:event", event("something-else").toString())
        gateway.onCoreEvent("backend:event", event("released").toString())
        gateway.onCoreEvent("capture:event", event("released", id = "UPPERCASE-invalid").toString())
        gateway.onCoreEvent("capture:event", event("released").put("requestId", "2").toString())
        assertEquals(listOf(CaptureServiceEvent.SessionBound(lease, session)), events)
    }
    @Test fun observeRejectsMismatchedOrOversizedSnapshotWithoutLeakingObserver() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        f.reply = { JSONArray().put(event("bound", lease.copy(serviceGeneration = 9))) }
        failure { gateway.observe(lease, events::add) }
        gateway.onCoreEvent("capture:event", event("bound").toString()); assertTrue(events.isEmpty())
        f.reply = { JSONArray().put(event("bound")).put(event("released")).put(event("bound")) }
        failure { gateway.observe(lease, events::add) }
    }
    @Test fun closeSubscriptionOnlyUnsubscribesAndNeverRequestsEndOrRevokes() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        val subscription = gateway.observe(lease, events::add)
        subscription.close(); gateway.onCoreEvent("capture:event", event("bound").toString())
        assertTrue(events.isEmpty())
        assertEquals(listOf("snapshot"), f.calls.map { it.getString("op") })
        gateway.close()
        assertEquals(1, f.calls.size)
    }
    @Test fun provenUnboundRetirementCannotBeReboundByLateEvent() {
        val f = Fixture(); f.reply = { JSONArray().put(event("unbound-retired", id = null)) }
        val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        gateway.observe(lease, events::add)
        gateway.onCoreEvent("capture:event", event("bound").toString())
        gateway.onCoreEvent("capture:event", event("quarantined").toString())
        assertEquals(listOf(CaptureServiceEvent.UnboundAdmissionRetired(lease)), events)
    }
    @Test fun quarantineBeforeBoundIsReplayedWithIdentityAndNoReleaseAfterward() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f); val events = mutableListOf<CaptureServiceEvent>()
        gateway.observe(lease, events::add)
        gateway.onCoreEvent("capture:event", event("quarantined").toString())
        gateway.onCoreEvent("capture:event", event("released").toString())
        assertEquals(listOf(CaptureServiceEvent.SessionBound(lease, session), CaptureServiceEvent.Quarantined(lease, session)), events)
    }
    @Test fun lifecycleFailureOnlyAbandonsItsOwnRegisteredAdmission() {
        val f = Fixture(); val gateway = NativeCaptureGateway(f)
        gateway.launchFailed(request, CapturePromotionFailure.BACKGROUND_START_REJECTED)
        gateway.promotionFailed(lease, CapturePromotionFailure.PLATFORM_PROMOTION_REJECTED)
        assertEquals(listOf("abandon", "abandon"), f.calls.map { it.getString("op") })
        assertTrue(f.calls.all { it.getLong("admissionId") == 1L && !it.has("sessionId") })
    }
}
