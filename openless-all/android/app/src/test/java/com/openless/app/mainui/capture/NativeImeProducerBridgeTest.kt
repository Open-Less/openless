package com.openless.app.mainui.capture

import android.app.Application
import android.content.Context
import com.openless.app.CaptureProducerOwner
import com.openless.app.CaptureProducerSource
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.ArrayDeque
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class NativeImeProducerBridgeTest {
    private val sid = "12345678-1234-1234-1234-123456789abc"
    private val otherSid = "22345678-1234-1234-1234-123456789abc"
    private val owner = CaptureProducerOwner(CaptureProducerSource.IME, 7, 8)
    private class ManualExecutor : Executor {
        val work = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { work.addLast(command) }
        fun one() { work.removeFirst().run() }
    }
    private class Ui : NativeUiGateway {
        val worker = ManualExecutor(); val delivery = ManualExecutor()
        val calls = mutableListOf<Pair<String, JSONObject>>()
        var startReply = "12345678-1234-1234-1234-123456789abc"
        var finishReply = JSONObject().put("sessionId", startReply).put("polishedText", "result")
        var beforeStartReply: (() -> Unit)? = null
        var cloudFailure = false
        private val queue = NativeCommandQueue(worker, delivery) { command, raw ->
            calls += command to JSONObject(raw)
            when (command) {
                "capture_start" -> { beforeStartReply?.invoke(); JSONObject.quote(startReply) }
                "capture_finish" -> finishReply.toString()
                "capture_cloud" -> { check(!cloudFailure) { "marker persistence failure" }; "null" }
                "capture_previous_style" -> "null"
                else -> error("Unexpected IME business command: $command")
            }
        }
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("No JNI bootstrap expected")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject,
            decode: (Any) -> T, onResult: (Result<T>) -> Unit) = queue.submitDecoded(scope, command, args.toString(),
            { raw -> decode(JSONTokener(raw).nextValue()) }, onResult)
        fun pump() {
            var budget = 100
            while (worker.work.isNotEmpty() || delivery.work.isNotEmpty()) {
                check(budget-- > 0)
                if (worker.work.isNotEmpty()) worker.one()
                if (delivery.work.isNotEmpty()) delivery.one()
            }
        }
        fun count(command: String) = calls.count { it.first == command }
    }
    private class Control : CaptureControlTransport {
        val calls = mutableListOf<JSONObject>()
        var epoch = 0L; var granted = false; var nextAdmission = 0L
        var cancelFailure = false
        val admissions = linkedMapOf<Long, CapturePromotionRequest>()
        override fun control(requestJson: String): String {
            val a = JSONObject(requestJson); calls += a
            val value: Any = when (a.getString("op")) {
                "permission_snapshot" -> JSONObject().put("epoch", epoch).put("granted", granted)
                "set_permission" -> { epoch = a.getLong("epoch"); granted = a.getBoolean("granted"); true }
                "set_owner" -> true
                "begin" -> {
                    check(granted)
                    val r = CapturePromotionRequest(++nextAdmission, CaptureOrigin.valueOf(a.getString("origin")),
                        a.getLong("requestId"), a.getLong("ownerGeneration"), a.getLong("targetEpoch"), a.getLong("permissionEpoch"))
                    admissions[r.admissionId] = r
                    json(r)
                }
                "snapshot" -> { assertRequest(a); a.getLong("serviceGeneration"); JSONArray() }
                "claim_service", "promoted", "validate_launch", "revoke_service", "request_end" -> {
                    assertRequest(a)
                    if (a.getString("op") != "validate_launch") check(a.getLong("serviceGeneration") > 0)
                    true
                }
                "abandon", "cancel_admission" -> { assertRequest(a); check(a.getString("op")!="cancel_admission" || !cancelFailure); true }
                else -> error("Unexpected capture op: ${a.getString("op")}")
            }
            return JSONObject().put("ok", true).put("value", value).toString()
        }
        private fun assertRequest(a: JSONObject) {
            val r = checkNotNull(admissions[a.getLong("admissionId")])
            check(a.getString("origin") == r.origin.name && a.getLong("requestId") == r.requestId &&
                a.getLong("ownerGeneration") == r.ownerGeneration && a.getLong("targetEpoch") == r.targetEpoch &&
                a.getLong("permissionEpoch") == r.permissionEpoch) { "Missing or mismatched full tuple" }
        }
        companion object {
            fun json(r: CapturePromotionRequest) = JSONObject().put("admissionId", r.admissionId).put("origin", r.origin.name)
                .put("requestId", r.requestId).put("ownerGeneration", r.ownerGeneration)
                .put("targetEpoch", r.targetEpoch).put("permissionEpoch", r.permissionEpoch)
        }
    }
    private inner class Fixture(producerSource:CaptureProducerSource=CaptureProducerSource.IME) {
        val ui = Ui(); val control = Control(); val capture = NativeCaptureGateway(control)
        var permission = true
        val promotions = mutableListOf<CapturePromotionRequest>()
        val events = mutableListOf<JSONObject>()
        val frames = mutableListOf<List<Any?>>()
        val bridge = NativeImeProducerBridge(RuntimeEnvironment.getApplication() as Application, ui, capture,
            permission = { permission }, promote = { promotions += it; CapturePromotionLauncher.Result.Scheduled },
            imeEvent = { events += JSONObject(it) }, frame = { a, b, c, d -> frames += listOf(a, b, c, d) }, source=producerSource)
        fun attach(candidate: CaptureProducerOwner = owner, active: Boolean = true, attached: Boolean = true, sensitive: Boolean = false) {
            bridge.updateOwner(candidate, active, attached, sensitive)
        }
        fun command(action: String, id: Long = 11, candidate: CaptureProducerOwner = owner,
            session: String? = null, raw: Boolean = false, quick: Boolean = false, cloud: Boolean = false): JSONObject {
            val a = JSONObject().put("action", action).put("requestId", id)
                .put("raw", raw).put("quickNote", quick).put("cloud", cloud)
            if (session != null) a.put("sessionId", session)
            return JSONObject(bridge.command(candidate, a.toString()))
        }
        fun request(id: Long = 11) = checkNotNull(promotions.firstOrNull { it.requestId == id })
        fun lease(id: Long = 11) = CaptureServiceLease(request(id), 20 + id)
        fun promote(id: Long = 11) { assertTrue(capture.claimService(lease(id))); assertTrue(capture.promoted(lease(id))) }
        fun bound(id: Long = 11, session: String = sid) {
            val l = lease(id)
            capture.onCoreEvent("capture:event", Control.json(l.request).put("serviceGeneration", l.serviceGeneration)
                .put("kind", "bound").put("sessionId", session).toString())
        }
        fun core(type: String, payload: JSONObject, outer: String = sid) {
            bridge.onCoreEvent("backend:event", JSONObject().put("sessionId", outer)
                .put("kind", JSONObject().put("type", type).put("payload", payload)).toString())
        }
        fun close() { bridge.revokeOwner(owner); capture.close() }
    }

    @Test fun exactLiveAttachedNonSensitiveOwnerAndMicrophoneAreRequired() {
        val f = Fixture()
        assertFalse(f.command("start").getBoolean("ok"))
        f.attach(attached = false); assertFalse(f.command("start").getBoolean("ok"))
        f.attach(sensitive = true); assertFalse(f.command("start").getBoolean("ok"))
        f.attach(); f.permission = false; assertFalse(f.command("start").getBoolean("ok"))
        f.permission = true
        assertFalse(f.command("start", candidate = owner.copy(targetEpoch = 9)).getBoolean("ok"))
        assertTrue(f.promotions.isEmpty()); assertEquals(0, f.ui.count("capture_start"))
        f.close()
    }

    @Test fun scheduledPromotionDoesNotStartAndActualBoundProducesScopedStarted() {
        val f = Fixture(); f.attach()
        assertTrue(f.command("start").getBoolean("ok")); f.ui.pump()
        assertEquals(0, f.ui.count("capture_start")); assertTrue(f.events.isEmpty())
        f.promote(); f.ui.pump()
        assertEquals(1, f.ui.count("capture_start")); assertTrue(f.events.isEmpty())
        f.bound()
        val started = f.events.single()
        assertEquals("started", started.getString("kind")); assertEquals(11, started.getLong("requestId"))
        assertEquals(sid, started.getString("sessionId"))
        assertFalse(f.command("start").getBoolean("ok"))
        f.close()
    }

    @Test fun earlyStopWaitsForActualSessionAndRepeatedStopCannotFinishTwice() {
        val f = Fixture(); f.attach(); f.command("start")
        assertTrue(f.command("stop", raw = true).getBoolean("ok"))
        f.promote(); f.ui.pump(); assertEquals(0, f.ui.count("capture_finish"))
        f.bound()
        // Two same-owner STOPs before worker completion must be one Core finish.
        f.command("stop", session = sid, raw = true)
        f.ui.pump()
        assertEquals(1, f.ui.count("capture_finish"))
        val finish = f.ui.calls.first { it.first == "capture_finish" }.second
        assertEquals(sid, finish.getString("sessionId")); assertTrue(finish.getBoolean("raw"))
        assertEquals(f.request().admissionId, finish.getLong("admissionId"))
        assertEquals(f.lease().serviceGeneration, finish.getLong("serviceGeneration"))
        f.close()
    }

    @Test fun cloudAndQuickNoteFinishRetainCoreDestinationAndNeverPretendDirectInsertion() {
        val f = Fixture(); f.attach(); f.command("start", cloud = true); f.promote(); f.ui.pump(); f.bound()
        f.command("stop", session = sid, raw = true, quick = true); f.ui.pump()
        val finish = f.ui.calls.single { it.first == "capture_finish" }.second
        assertTrue(finish.getBoolean("raw")); assertFalse(finish.has("quickNote"))
        val completed = f.events.single { it.optString("kind") == "completed" }
        assertTrue(completed.getBoolean("cloud")); assertEquals(sid, completed.getString("sessionId"))
        assertEquals(0, f.ui.count("insert_text"))
        f.close()
        val quick = Fixture(); quick.attach(); quick.command("start"); quick.promote(); quick.ui.pump(); quick.bound()
        quick.command("stop", session = sid, quick = true); quick.ui.pump()
        assertTrue(quick.ui.calls.single { it.first == "capture_finish" }.second.getBoolean("quickNote"))
        assertTrue(quick.events.single { it.optString("kind") == "completed" }.getBoolean("quickNote"))
        quick.close()
    }

    @Test fun cancellationBeforeBindingUsesExactAdmissionAndLateAcknowledgementCannotRevive() {
        val f = Fixture(); f.attach(); f.command("start"); f.promote()
        // capture_start is queued but RPC/actual-bound has not returned yet.
        f.command("cancel")
        val cancel = f.control.calls.single { it.getString("op") == "cancel_admission" }
        assertEquals(f.request().admissionId, cancel.getLong("admissionId"))
        assertEquals(f.request().requestId, cancel.getLong("requestId"))
        assertEquals(f.request().ownerGeneration, cancel.getLong("ownerGeneration"))
        assertEquals(f.request().targetEpoch, cancel.getLong("targetEpoch"))
        assertEquals(f.request().permissionEpoch, cancel.getLong("permissionEpoch"))
        f.ui.pump(); f.bound()
        assertTrue(f.events.none { it.optString("kind") in listOf("started", "completed") })
        assertEquals("Cancelled", f.events.single().getString("error"))
        f.close()
    }

    @Test fun wrongOuterOrInnerSessionCannotRetargetImeFramesOrCompletedResult() {
        val f = Fixture(); f.attach(); f.command("start"); f.promote(); f.ui.pump(); f.bound()
        f.core("dictation_state_changed", JSONObject().put("sessionId", otherSid).put("phase", "recording").put("level", 0.9), outer = sid)
        f.core("dictation_state_changed", JSONObject().put("sessionId", sid).put("phase", "recording").put("level", 0.9), outer = otherSid)
        f.core("dictation_completed", JSONObject().put("sessionId", otherSid).put("polishedText", "foreign"), outer = sid)
        assertTrue(f.frames.isEmpty())
        assertTrue(f.events.none { it.optString("kind") == "completed" })
        f.close()
    }

    @Test fun foreignNotificationStopWithoutImeExplicitStopDoesNotCommitText() {
        val f = Fixture(); f.attach(); f.command("start"); f.promote(); f.ui.pump(); f.bound()
        f.core("dictation_completed", JSONObject().put("sessionId", sid).put("polishedText", "history only"))
        assertTrue(f.events.none { it.optString("kind") == "completed" })
        assertEquals("ExternalStop", f.events.last().getString("error"))
        assertEquals(0, f.ui.count("capture_finish"))
        f.close()
    }

    @Test fun replacingOwnerRevokesOnlyOldRequestAndLateOldRevokeCannotCancelNewOne() {
        val f = Fixture(); f.attach(); f.command("start", id = 11)
        val next = owner.copy(generation = 9, targetEpoch = 10)
        f.attach(next)
        assertTrue(f.command("start", id = 12, candidate = next).getBoolean("ok"))
        f.bridge.revokeOwner(owner)
        val cancels = f.control.calls.filter { it.getString("op") == "cancel_admission" }
        assertEquals(1, cancels.size); assertEquals(11, cancels.single().getLong("requestId"))
        assertTrue(f.events.none { it.optLong("requestId") == 12L })
        f.bridge.revokeOwner(next); f.capture.close()
    }

    @Test fun cloudChangeAfterStartDispatchButBeforeSessionAckMustReachCoreBeforeFinish() {
        val f = Fixture(); f.attach(); f.command("start"); f.promote()
        f.ui.worker.one() // Core has received the original cloud=false start.
        f.ui.delivery.one()
        f.command("cloud", cloud = true)
        f.command("stop")
        f.bound(); f.ui.pump()
        assertEquals(1, f.ui.count("capture_cloud"))
        val cloudAt = f.ui.calls.indexOfFirst { it.first == "capture_cloud" }
        val finishAt = f.ui.calls.indexOfFirst { it.first == "capture_finish" }
        assertTrue(cloudAt >= 0 && finishAt > cloudAt)
        assertTrue(f.ui.calls[cloudAt].second.getBoolean("cloud"))
        f.close()
    }
    @Test fun failedCloudDestinationCancelsAdmissionBeforeTerminalErrorAndNeverFinishes() {
        val f=Fixture();f.attach();f.command("start");f.promote();f.ui.pump();f.bound()
        f.ui.cloudFailure=true
        f.command("cloud",cloud=true);f.command("stop")
        f.ui.pump()
        val cancel=f.control.calls.single{it.getString("op")=="cancel_admission"}
        assertEquals(f.request().admissionId,cancel.getLong("admissionId"))
        assertEquals(0,f.ui.count("capture_finish"))
        assertTrue(f.events.none{it.optString("kind")=="error"})
        assertFalse(f.command("stop",session=sid).getBoolean("ok"))
        f.capture.onCoreEvent("capture:event",Control.json(f.request()).put("serviceGeneration",f.lease().serviceGeneration)
            .put("kind","released").put("sessionId",sid).toString())
        assertEquals("DestinationChangeFailed",f.events.last().getString("error"))
        assertEquals("error",f.events.last().getString("kind"))
        assertFalse(f.command("cancel",session=sid).getBoolean("ok"))
        f.close()
    }
    @Test fun destinationFailureAfterRecorderReleaseUsesExistingReleaseProofWithoutWaitingForever() {
        val f=Fixture();f.attach();f.command("start");f.promote();f.ui.pump();f.bound()
        f.ui.cloudFailure=true;f.command("cloud",cloud=true)
        f.capture.onCoreEvent("capture:event",Control.json(f.request()).put("serviceGeneration",f.lease().serviceGeneration)
            .put("kind","released").put("sessionId",sid).toString())
        f.ui.pump()
        assertEquals(1,f.control.calls.count{it.getString("op")=="cancel_admission"})
        assertEquals("error",f.events.last().getString("kind"))
        assertEquals("DestinationChangeFailed",f.events.last().getString("error"))
        f.close()
    }
    @Test fun failedDestinationCancellationRemainsOwnedAndCanBeExplicitlyRetried() {
        val f=Fixture();f.attach();f.command("start");f.promote();f.ui.pump();f.bound()
        f.ui.cloudFailure=true;f.control.cancelFailure=true
        f.command("cloud",cloud=true);f.ui.pump()
        assertEquals("CaptureCancellationUnconfirmed",f.events.last().getString("error"))
        assertTrue(f.events.none{it.optString("kind")=="error"})
        f.control.cancelFailure=false
        assertTrue(f.command("cancel",session=sid).getBoolean("ok"))
        f.capture.onCoreEvent("capture:event",Control.json(f.request()).put("serviceGeneration",f.lease().serviceGeneration)
            .put("kind","released").put("sessionId",sid).toString())
        assertEquals("DestinationChangeFailed",f.events.last().getString("error"))
        assertEquals(2,f.control.calls.count{it.getString("op")=="cancel_admission"})
        assertEquals(0,f.ui.count("capture_finish"))
        f.close()
    }

    @Test fun overlayStyleGestureIsScopedAuxiliaryAndDoesNotFinalizeCapture() {
        val f=Fixture(CaptureProducerSource.OVERLAY)
        val overlay=owner.copy(source=CaptureProducerSource.OVERLAY)
        f.attach(candidate=overlay)
        val observation=f.bridge.observe(overlay){f.events+=JSONObject(it)}
        assertTrue(f.command("start",candidate=overlay).getBoolean("ok"));f.promote();f.ui.pump();f.bound()
        assertTrue(f.command("style",candidate=overlay,session=sid).getBoolean("ok"));f.ui.pump()
        assertEquals(1,f.ui.count("capture_previous_style"));assertEquals(0,f.ui.count("capture_finish"))
        val args=f.ui.calls.last{it.first=="capture_previous_style"}.second
        assertEquals("OVERLAY",args.getString("origin"));assertEquals(sid,args.getString("sessionId"))
        assertFalse(f.command("voice_edit",candidate=overlay,session=sid).getBoolean("ok"))
        assertTrue(f.events.none{it.optString("kind")=="error"})
        assertTrue(f.command("cancel",candidate=overlay,session=sid).getBoolean("ok"))
        observation.close();f.bridge.revokeOwner(overlay);f.capture.close()
    }

}
