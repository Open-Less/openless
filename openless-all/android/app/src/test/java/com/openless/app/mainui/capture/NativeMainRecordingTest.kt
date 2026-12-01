package com.openless.app.mainui.capture

import android.app.Application
import android.content.Context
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

/** Production process controller + both real gateways/queue, effects injected.
 * No NativeApplication, JNI, permission prompts, FGS, microphone or device.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class NativeMainRecordingTest {
    private val sid = "12345678-1234-1234-1234-123456789abc"
    private val otherSid = "22345678-1234-1234-1234-123456789abc"
    private class ManualExecutor : Executor {
        val pending = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { pending.addLast(command) }
        fun runOne() { pending.removeFirst().run() }
    }
    private class Ui : NativeUiGateway {
        val worker = ManualExecutor()
        val delivery = ManualExecutor()
        val calls = mutableListOf<Pair<String, JSONObject>>()
        var ready = true
        var startReply = "12345678-1234-1234-1234-123456789abc"
        var startError = false
        var beforeStartReply: (() -> Unit)? = null
        var snapshot = JSONObject().put("dictation", JSONObject())
        private val queue = NativeCommandQueue(worker, delivery) { command, raw ->
            calls += command to JSONObject(raw)
            when (command) {
                "get_native_capabilities" -> JSONObject().put("contractVersion", "2.0.0")
                    .put("supportedCommands", if (ready) JSONArray().put("capture_start") else JSONArray()).toString()
                "get_backend_snapshot" -> snapshot.toString()
                "capture_start" -> {
                    beforeStartReply?.invoke()
                    if (startError) error("fixture start rejected")
                    JSONObject.quote(startReply)
                }
                else -> error("Unexpected business command: $command")
            }
        }
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("No bootstrap expected")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject,
            decode: (Any) -> T, onResult: (Result<T>) -> Unit) =
            queue.submitDecoded(scope, command, args.toString(), { raw -> decode(JSONTokener(raw).nextValue()) }, onResult)
        fun pump() {
            var budget = 100
            while (worker.pending.isNotEmpty() || delivery.pending.isNotEmpty()) {
                check(budget-- > 0) { "Fake dispatcher did not settle" }
                if (worker.pending.isNotEmpty()) worker.runOne()
                if (delivery.pending.isNotEmpty()) delivery.runOne()
            }
        }
        fun starts() = calls.count { it.first == "capture_start" }
    }
    private class Control : CaptureControlTransport {
        val calls = mutableListOf<JSONObject>()
        var epoch = 0L
        var granted = false
        var admission = 0L
        var promotionAccepted = true
        var coreBound = false
        var cancelRequested = false
        var failCancel = false
        var promotionUncertain = false
        var request: CapturePromotionRequest? = null
        override fun control(requestJson: String): String {
            val a = JSONObject(requestJson); calls += a
            val value: Any = when (a.getString("op")) {
                "permission_snapshot" -> JSONObject().put("epoch", epoch).put("granted", granted)
                "set_permission" -> { epoch = a.getLong("epoch"); granted = a.getBoolean("granted"); true }
                "set_owner", "claim_service", "validate_launch", "revoke_service", "request_end" -> true
                "abandon" -> { check(!coreBound) { "Cannot abandon a bound session" }; true }
                "cancel_admission" -> {
                    check(!failCancel) { "Cancellation transport unavailable" }
                    val r = checkNotNull(request)
                    assertEquals(json(r).toString(), JSONObject(a.toString()).apply { remove("op") }.toString())
                    cancelRequested = true; true
                }
                "snapshot" -> JSONArray()
                "promoted" -> {
                    if (promotionUncertain) error("fixture transport failed after promotion")
                    promotionAccepted
                }
                "begin" -> {
                    check(granted) { "Missing permission admission" }
                    val fresh = CapturePromotionRequest(++admission, CaptureOrigin.valueOf(a.getString("origin")),
                        a.getLong("requestId"), a.getLong("ownerGeneration"), a.getLong("targetEpoch"), a.getLong("permissionEpoch"))
                    request = fresh
                    json(fresh)
                }
                else -> error("Unexpected registry control: ${a.getString("op")}")
            }
            return JSONObject().put("ok", true).put("value", value).toString()
        }
        companion object {
            fun json(r: CapturePromotionRequest): JSONObject = JSONObject().put("admissionId", r.admissionId)
                .put("origin", r.origin.name).put("requestId", r.requestId).put("ownerGeneration", r.ownerGeneration)
                .put("targetEpoch", r.targetEpoch).put("permissionEpoch", r.permissionEpoch)
        }
    }
    private inner class Fixture {
        val ui = Ui()
        val control = Control()
        val capture = NativeCaptureGateway(control)
        var permission = true
        val promotions = mutableListOf<CapturePromotionRequest>()
        var promotionResult: CapturePromotionLauncher.Result = CapturePromotionLauncher.Result.Scheduled
        val controller = NativeMainRecording(RuntimeEnvironment.getApplication() as Application, ui, capture,
            permission = { permission }, promote = { promotions += it; promotionResult })
        val states = mutableListOf<MainRecordingState>()
        val observer = controller.observe { states += it }
        val token = Any()
        fun state() = states.last()
        fun ready() { controller.setVisible(token, true); ui.pump(); assertTrue(state().available) }
        fun requested(): CapturePromotionRequest = checkNotNull(control.request)
        fun lease() = CaptureServiceLease(requested(), 20)
        fun promote() { assertTrue(capture.claimService(lease())); assertTrue(capture.promoted(lease())) }
        fun event(kind: String, id: String = sid, candidate: CaptureServiceLease = lease()) {
            val payload = Control.json(candidate.request).put("serviceGeneration", candidate.serviceGeneration)
                .put("kind", kind)
            if (kind != "unbound-retired") payload.put("sessionId", id)
            capture.onCoreEvent("capture:event", payload.toString())
        }
        fun core(type: String, payload: JSONObject, outer: String = sid) {
            controller.onCoreEvent("backend:event", JSONObject().put("sessionId", outer)
                .put("kind", JSONObject().put("type", type).put("payload", payload)).toString())
        }
        fun recording(id: String = sid, level: Double = 0.25, ready: Boolean = true) = JSONObject()
            .put("sessionId", id).put("phase", "recording").put("recordingReady", ready).put("level", level)
        fun completed(id: String = sid) = JSONObject().put("sessionId", id)
            .put("rawText", "真实原文").put("polishedText", "真实结果")
        fun close() { observer.close(); capture.close() }
    }

    @Test fun schedulingIsNotStartAndActualPromotionOnlyStartsOnce() {
        val f = Fixture(); f.ready()
        f.controller.startFromUserGesture(); f.ui.pump()
        assertEquals(MainRecordingPhase.PREPARING, f.state().phase)
        assertEquals(0, f.ui.starts()); assertEquals(1, f.promotions.size)
        f.controller.startFromUserGesture(); assertEquals(1, f.promotions.size)
        f.promote(); f.ui.pump()
        assertEquals(1, f.ui.starts())
        f.capture.promoted(f.lease()); f.ui.pump()
        assertEquals(1, f.ui.starts())
        assertEquals(f.requested().admissionId, f.ui.calls.first { it.first == "capture_start" }.second.getLong("admissionId"))
        f.close()
    }

    @Test fun noVisibleOrReadinessOrPermissionCannotStartAndPermissionGrantDoesNotReplay() {
        val f = Fixture()
        f.controller.startFromUserGesture(); assertTrue(f.promotions.isEmpty())
        f.ui.ready = false; f.controller.setVisible(f.token, true); f.ui.pump()
        f.controller.startFromUserGesture(); assertTrue(f.promotions.isEmpty())
        f.ui.ready = true; f.controller.setVisible(f.token, true); f.ui.pump()
        f.permission = false; f.controller.startFromUserGesture()
        assertEquals(MainRecordingPhase.ERROR, f.state().phase)
        assertTrue(f.promotions.isEmpty()); assertEquals(0, f.ui.starts())
        f.permission = true; f.controller.setVisible(f.token, true); f.ui.pump()
        assertTrue(f.promotions.isEmpty()); assertEquals(0, f.ui.starts())
        f.controller.startFromUserGesture(); assertEquals(1, f.promotions.size)
        f.close()
    }

    @Test fun wrongFullTupleCannotTriggerStartAndWrongSessionCoreFramesDoNotDriveState() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture()
        val wrong = f.lease().copy(request = f.requested().copy(targetEpoch = 99))
        assertTrue(f.capture.promoted(wrong)); f.ui.pump(); assertEquals(0, f.ui.starts())
        f.promote(); f.ui.pump(); f.event("bound")
        val before = f.state()
        f.core("dictation_state_changed", f.recording(otherSid), outer = otherSid)
        f.core("dictation_completed", f.completed(otherSid), outer = sid)
        assertEquals(before, f.state())
        f.close()
    }

    @Test fun recordingReadyControlsRealLevelAndCompletionPreservesRawAndFinalText() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture(); f.promote(); f.ui.pump()
        f.event("bound")
        f.core("dictation_state_changed", f.recording(level = 0.7, ready = false))
        assertEquals(MainRecordingPhase.STARTING, f.state().phase); assertEquals(0f, f.state().level)
        f.core("dictation_state_changed", f.recording(level = 0.7))
        assertEquals(MainRecordingPhase.RECORDING, f.state().phase); assertEquals(0.7f, f.state().level)
        f.core("dictation_completed", f.completed())
        assertEquals(MainRecordingPhase.COMPLETED, f.state().phase)
        assertEquals("真实原文", f.state().rawText); assertEquals("真实结果", f.state().finalText)
        assertEquals(0f, f.state().level)
        f.close()
    }

    @Test fun releasedRecorderDoesNotFabricateTranscriptionCompletion() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture(); f.promote(); f.ui.pump(); f.event("bound")
        f.core("dictation_state_changed", f.recording())
        f.controller.stopFromUserGesture()
        f.event("released")
        assertEquals(MainRecordingPhase.PROCESSING, f.state().phase)
        assertEquals("", f.state().finalText)
        f.core("dictation_completed", f.completed())
        assertEquals(MainRecordingPhase.COMPLETED, f.state().phase)
        f.close()
    }

    @Test fun screenObserverCloseAndRotationVisibilityNeverGloballyCancel() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture(); f.promote(); f.ui.pump(); f.event("bound")
        f.core("dictation_state_changed", f.recording())
        val rotatingObserver = f.controller.observe { }
        rotatingObserver.close()
        f.controller.setVisible(f.token, false)
        val newToken = Any(); f.controller.setVisible(newToken, true); f.ui.pump()
        assertEquals(MainRecordingPhase.RECORDING, f.state().phase)
        assertTrue(f.control.calls.none { it.getString("op") in listOf("abandon", "request_end", "revoke_service") })
        assertEquals(1, f.ui.starts())
        f.close()
    }

    @Test fun stopUsesActualLeaseAndSessionAndRepeatedStopDoesNotRedispatch() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture(); f.promote(); f.ui.pump(); f.event("bound")
        f.core("dictation_state_changed", f.recording())
        f.controller.stopFromUserGesture(); f.controller.stopFromUserGesture()
        val ends = f.control.calls.filter { it.getString("op") == "request_end" }
        assertEquals(1, ends.size)
        assertEquals(sid, ends.single().getString("sessionId"))
        assertEquals(f.requested().admissionId, ends.single().getLong("admissionId"))
        assertEquals(20, ends.single().getLong("serviceGeneration"))
        assertEquals("STOP", ends.single().getString("action"))
        assertEquals(MainRecordingPhase.PROCESSING, f.state().phase)
        f.close()
    }

    @Test fun launchRejectionAndUncertainPromotionNeverAutomaticallyRetry() {
        val rejected = Fixture(); rejected.ready()
        rejected.promotionResult = CapturePromotionLauncher.Result.Rejected(CapturePromotionFailure.BACKGROUND_START_REJECTED)
        rejected.controller.startFromUserGesture(); rejected.ui.pump()
        assertEquals(MainRecordingPhase.ERROR, rejected.state().phase)
        assertEquals(0, rejected.ui.starts()); assertEquals(1, rejected.promotions.size)
        rejected.controller.setVisible(Any(), true); rejected.ui.pump()
        assertEquals(0, rejected.ui.starts()); assertEquals(1, rejected.promotions.size)
        rejected.close()
        val uncertain = Fixture(); uncertain.ready(); uncertain.controller.startFromUserGesture()
        uncertain.control.promotionUncertain = true
        assertNotNull(runCatching { uncertain.capture.promoted(uncertain.lease()) }.exceptionOrNull())
        uncertain.ui.pump(); assertEquals(MainRecordingPhase.ERROR, uncertain.state().phase)
        assertEquals(0, uncertain.ui.starts())
        uncertain.close()
    }

    @Test fun cancellationDuringHiddenCoreBindingUsesExactAdmissionAndWaitsForRelease() {
        val f=Fixture();f.ready();f.controller.startFromUserGesture();f.promote()
        f.ui.beforeStartReply={f.control.coreBound=true} // Core bound, but neither receipt has reached UI.
        f.ui.worker.runOne()
        assertNull(f.state().sessionId)
        f.controller.cancelFromUserGesture()
        assertTrue(f.control.cancelRequested)
        assertTrue(f.control.calls.none{it.getString("op")=="abandon"})
        assertEquals(MainRecordingPhase.PROCESSING,f.state().phase)
        f.controller.startFromUserGesture();assertEquals(1,f.promotions.size)
        f.ui.pump() // Late capture_start acknowledgement cannot revive recording.
        assertEquals(MainRecordingPhase.PROCESSING,f.state().phase)
        f.event("bound")
        f.core("dictation_state_changed",JSONObject().put("sessionId",sid).put("phase","cancelled"))
        assertEquals(MainRecordingPhase.PROCESSING,f.state().phase) // Core state alone is not recorder-release proof.
        f.event("released")
        assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.core("dictation_completed",f.completed())
        assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.controller.startFromUserGesture();assertEquals(2,f.promotions.size)
        f.close()
    }

    @Test fun cancellationTransportFailureCannotFalselyReleaseOrAllowAnotherRecorder() {
        val f=Fixture();f.ready();f.controller.startFromUserGesture();f.promote()
        f.control.failCancel=true
        f.controller.cancelFromUserGesture()
        assertEquals(MainRecordingPhase.PROCESSING,f.state().phase)
        assertTrue(f.state().available) // Existing cancel stays actionable; fresh-start remains resource-fenced.
        assertTrue(f.state().error.contains("unconfirmed"))
        f.controller.startFromUserGesture();assertEquals(1,f.promotions.size)
        f.control.failCancel=false;f.controller.cancelFromUserGesture()
        f.event("unbound-retired")
        assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.close()
    }

    @Test fun cancellingAfterStopUsesAlreadyObservedReleaseRatherThanWaitingForAnotherReceipt() {
        val f=Fixture();f.ready();f.controller.startFromUserGesture();f.promote();f.ui.pump();f.event("bound")
        f.core("dictation_state_changed",f.recording());f.controller.stopFromUserGesture();f.event("released")
        assertEquals(MainRecordingPhase.PROCESSING,f.state().phase)
        f.controller.cancelFromUserGesture()
        assertTrue(f.control.cancelRequested);assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.core("dictation_completed",f.completed());assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.close()
    }

    @Test fun cancellationBeforeServicePromotionRetiresOnlyThatAdmission() {
        val f=Fixture();f.ready();f.controller.startFromUserGesture()
        f.controller.cancelFromUserGesture()
        assertTrue(f.control.cancelRequested);assertEquals(MainRecordingPhase.IDLE,f.state().phase)
        f.promote();f.ui.pump();assertEquals(0,f.ui.starts())
        f.close()
    }

    @Test fun coreSessionBindingCanArriveBeforeCaptureStartRpcReply() {
        val f = Fixture(); f.ready(); f.controller.startFromUserGesture()
        f.ui.beforeStartReply = { f.event("bound") }
        f.promote(); f.ui.pump()
        assertEquals(sid, f.state().sessionId); assertEquals(1, f.ui.starts())
        assertFalse(f.state().phase == MainRecordingPhase.ERROR)
        f.core("dictation_state_changed", f.recording()); assertEquals(MainRecordingPhase.RECORDING, f.state().phase)
        f.close()
    }

    @Test fun failedCoreStartDoesNotAutomaticallyRetryAndMalformedSessionReplyIsError() {
        val rejected = Fixture(); rejected.ready(); rejected.ui.startError = true
        rejected.controller.startFromUserGesture(); rejected.promote(); rejected.ui.pump()
        assertEquals(MainRecordingPhase.ERROR, rejected.state().phase)
        assertEquals(1, rejected.ui.starts())
        rejected.controller.setVisible(Any(), true); rejected.ui.pump(); assertEquals(1, rejected.ui.starts())
        rejected.close()
        val malformed = Fixture(); malformed.ready(); malformed.ui.startReply = "not-a-uuid"
        malformed.controller.startFromUserGesture(); malformed.promote(); malformed.ui.pump()
        assertEquals(MainRecordingPhase.ERROR, malformed.state().phase)
        assertNull(malformed.state().sessionId)
        malformed.close()
    }
}
