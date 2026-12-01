package com.openless.app.mainui.capture

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Looper
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeErrors
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicLong

/** Process-owned main-app recording. No permission prompts, invisible Activity,
 * synthetic level or external insertion. Platform effects/transport are injected
 * so local tests need neither JNI nor a microphone. */
class NativeMainRecording(
    context: Context,
    private val ui: NativeUiGateway,
    private val capture: NativeCaptureGateway,
    private val permission: () -> Boolean = {
        context.applicationContext.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    },
    private val promote: (CapturePromotionRequest) -> CapturePromotionLauncher.Result = {
        CapturePromotionLauncher.request(context.applicationContext, it)
    },
) : MainRecordingPort, NativeCoreEvents.Listener {
    private val app = context.applicationContext
    private val scope = ui.openScope() // process-owned, never closed by a screen
    private val owner = nextOwner()
    private val visible = mutableSetOf<Any>()
    private val listeners = LinkedHashMap<Long, (MainRecordingState) -> Unit>()
    private var listenerId=0L
    private var action=0L
    private var generation=0L
    private var ready=false
    private var state=MainRecordingState()
    private var request:CapturePromotionRequest?=null
    private var lease:CaptureServiceLease?=null
    private var promotionObserver:AutoCloseable?=null
    private var leaseObserver:AutoCloseable?=null
    private val events=NativeCoreEvents.observe(this)
    private var starting=false
    private var attempt=0L
    private var endPending=false
    private var cancelPending=false
    private var resourcePending=false
    private var frameVersion=0L
    private var lastSequence=-1L

    private fun main() { check(Looper.myLooper()==Looper.getMainLooper()) }
    private fun busy()=state.phase in setOf(MainRecordingPhase.PREPARING,MainRecordingPhase.STARTING,MainRecordingPhase.RECORDING,MainRecordingPhase.PROCESSING)
    private fun update(next:MainRecordingState) {state=next;listeners.values.toList().forEach {it(next)}}
    private fun fail(message:String) {update(state.copy(phase=MainRecordingPhase.ERROR,level=0f,error=message,available=ready && !resourcePending))}
    override fun observe(listener:(MainRecordingState)->Unit):AutoCloseable {
        main();check(listeners.size<64 && listenerId<Long.MAX_VALUE)
        val id=++listenerId;listeners[id]=listener;listener(state)
        return AutoCloseable {main();listeners.remove(id)}
    }
    override fun setVisible(uiToken:Any,visible:Boolean) {
        main();if(visible)this.visible.add(uiToken) else this.visible.remove(uiToken)
        if(ready) runCatching {syncEvidence()}.onFailure {if(!busy()) fail(NativeErrors.message(it))}
        if(visible) refreshReadiness()
    }
    private fun syncEvidence():Long {
        val current=capture.permissionSnapshot();val granted=permission()
        val epoch=if(current.second==granted) current.first else {
            check(current.first<Long.MAX_VALUE);(current.first+1).also {capture.setPermission(it,granted)}
        }
        // Owner is a logical process-owned main producer, not an Activity. Its
        // microphone service can retain a recording across rotation/background.
        capture.setOwner(CaptureOrigin.MAIN,owner,0,true,visible.isNotEmpty(),false)
        return epoch
    }
    private fun refreshReadiness() {
        val mine=++generation
        ui.invoke(scope,"get_native_capabilities",JSONObject(),{value ->
            val o=value as? JSONObject ?: error("Invalid recording capabilities")
            check(o.getString("contractVersion")=="2.0.0")
            val commands=o.getJSONArray("supportedCommands")
            (0 until commands.length()).any {commands.getString(it)=="capture_start"}
        }) {result ->
            if(mine!=generation)return@invoke
            ready=result.getOrDefault(false)
            if(!busy()) update(state.copy(available=ready && !resourcePending,error=if(result.isFailure) NativeErrors.message(result.exceptionOrNull()!!) else state.error))
            if(ready) runCatching {syncEvidence()}
        }
    }
    override fun startFromUserGesture() {
        main();if(starting || busy() || resourcePending || !ready || visible.isEmpty())return
        if(!permission()){fail("Microphone permission is required; enable it and tap again");return}
        if(action==Long.MAX_VALUE){fail("Recording action identity exhausted");return}
        starting=true;endPending=false;cancelPending=false;attempt++;frameVersion=0;lastSequence=-1
        update(MainRecordingState(phase=MainRecordingPhase.PREPARING,available=ready))
        try {
            val epoch=syncEvidence()
            val number=++action
            val fresh=capture.beginUserAction(CaptureOrigin.MAIN,number,owner,0,epoch,number,30000)
            request=fresh;lease=null
            promotionObserver?.close()
            promotionObserver=capture.observePromotion(fresh) { outcome ->
                if(request!=fresh)return@observePromotion
                when(outcome) {
                    is NativeCaptureGateway.Promotion.Confirmed -> promotionConfirmed(outcome.lease)
                    is NativeCaptureGateway.Promotion.Rejected -> {
                        starting=false;promotionObserver?.close();promotionObserver=null
                        fail("Microphone foreground service rejected: ${outcome.failure}")
                    }
                    is NativeCaptureGateway.Promotion.Uncertain -> {
                        starting=false;promotionObserver?.close();promotionObserver=null
                        fail("Microphone promotion confirmation is uncertain; no automatic retry")
                    }
                }
            }
            when(val result=promote(fresh)) {
                CapturePromotionLauncher.Result.Scheduled -> Unit // not recording
                is CapturePromotionLauncher.Result.Rejected -> {
                    starting=false;fail("Microphone foreground service rejected: ${result.failure}")
                }
            }
        } catch(error:RuntimeException) {starting=false;fail(NativeErrors.message(error))}
    }
    private fun promotionConfirmed(promoted:CaptureServiceLease) {
        if(lease!=null || request!=promoted.request || !starting)return
        val mine=attempt
        resourcePending=true
        lease=promoted;promotionObserver?.close();promotionObserver=null
        leaseObserver?.close()
        leaseObserver=capture.observe(promoted) {event ->
            if(mine!=attempt || lease!=event.lease || request!=event.lease.request)return@observe
            when(event) {
                is CaptureServiceEvent.SessionBound -> {
                    if(state.sessionId==null) {
                        update(state.copy(phase=if(cancelPending) MainRecordingPhase.PROCESSING else MainRecordingPhase.STARTING,sessionId=event.sessionId,error=""))
                        if(!cancelPending) refreshSession(event.sessionId)
                    }
                }
                is CaptureServiceEvent.Quarantined -> {
                    starting=false;fail("Microphone release is unconfirmed; capture remains quarantined")
                }
                is CaptureServiceEvent.UnboundAdmissionRetired -> {
                    resourcePending=false;starting=false
                    if(cancelPending) update(state.copy(phase=MainRecordingPhase.IDLE,level=0f,error="",available=ready))
                    else if(busy())fail("Recording request was retired before capture")
                }
                is CaptureServiceEvent.ReleaseConfirmed -> {
                    // Microphone release is NOT transcription completion.
                    // Keep the Core event observer until this exact result arrives.
                    resourcePending=false
                    if(cancelPending) update(state.copy(phase=MainRecordingPhase.IDLE,level=0f,error="",available=ready))
                    else if(state.phase==MainRecordingPhase.ERROR)update(state.copy(available=ready))
                    leaseObserver?.close();leaseObserver=null
                }
            }
        }
        update(state.copy(phase=MainRecordingPhase.STARTING))
        ui.invoke(scope,"capture_start",JSONObject().put("admissionId",promoted.request.admissionId),{value ->
            val sid=value as? String ?: error("Invalid capture session")
            check(sid.length==36 && java.util.UUID.fromString(sid).toString()==sid) {"Invalid capture session identity"}
            sid
        }) {result ->
            if(mine!=attempt || lease!=promoted || request!=promoted.request)return@invoke
            starting=false
            if(cancelPending) return@invoke // A late start receipt cannot revive a cancelled admission.
            result.fold({sid ->
                if(state.sessionId!=null && state.sessionId!=sid){fail("Recording session identity mismatch");return@fold}
                update(state.copy(sessionId=sid))
                if(!cancelPending) refreshSession(sid)
            },{fail(NativeErrors.message(it))})
        }
    }
    private fun refreshSession(sid:String) {
        val version=frameVersion
        ui.invoke(scope,"get_backend_snapshot",JSONObject(),{value ->
            (value as? JSONObject)?.optJSONObject("dictation") ?: error("Missing dictation snapshot")
        }) {result ->if(state.sessionId==sid && version==frameVersion)result.getOrNull()?.let(::applySnapshot)}
    }
    override fun stopFromUserGesture() {end(false)}
    override fun cancelFromUserGesture() {end(true)}
    private fun end(cancel:Boolean) {
        main();val current=lease;val sid=state.sessionId
        if(cancel) {
            val pending=request?:return
            if(!busy() && !starting && !resourcePending && !cancelPending)return
            // One exact operation covers unbound, bound-but-unacknowledged and
            // acknowledged sessions. Never infer Core ownership from UI receipts.
            cancelPending=true;endPending=true;starting=false
            update(state.copy(phase=MainRecordingPhase.PROCESSING,level=0f,error=""))
            runCatching {capture.cancelAdmission(pending)}.onFailure {
                // Keep the cancel control usable, but the fresh-start gate closed.
                update(state.copy(phase=MainRecordingPhase.PROCESSING,available=ready,
                    error="Recording cancellation is unconfirmed. Please retry cancellation."))
                return
            }
            promotionObserver?.close();promotionObserver=null
            if(current==null || !resourcePending) {
                // No promoted recorder, or an already observed release. Otherwise
                // retain the lease observer until its explicit release/retirement.
                request=null;lease=null;attempt++;endPending=false
                leaseObserver?.close();leaseObserver=null
                update(state.copy(phase=MainRecordingPhase.IDLE,level=0f,error="",available=ready))
            }
            return
        }
        if(current!=null && sid!=null && busy()) {
            if(endPending)return
            val accepted=runCatching {capture.requestEnd(current,sid,CaptureEndAction.STOP)}.getOrElse {fail(NativeErrors.message(it));false}
            if(accepted){endPending=true;update(state.copy(phase=MainRecordingPhase.PROCESSING,level=0f))}
        }
    }
    private fun applySnapshot(snapshot:JSONObject) {
        if(snapshot.optString("sessionId")!=state.sessionId || (cancelPending && !resourcePending))return
        val phase=when(snapshot.optString("phase")) {
            "starting" -> if(endPending) MainRecordingPhase.PROCESSING else MainRecordingPhase.STARTING
            "recording" -> if(endPending) MainRecordingPhase.PROCESSING else if(snapshot.optBoolean("recordingReady")) MainRecordingPhase.RECORDING else MainRecordingPhase.STARTING
            "transcribing","polishing","inserting" -> MainRecordingPhase.PROCESSING
            "failed" -> MainRecordingPhase.ERROR
            "cancelled" -> if(cancelPending && resourcePending) MainRecordingPhase.PROCESSING else MainRecordingPhase.IDLE
            "completed" -> MainRecordingPhase.PROCESSING // wait for result payload
            else -> return
        }
        val level=snapshot.optDouble("level",0.0).takeIf {it.isFinite()}?.coerceIn(0.0,1.0)?.toFloat()?:0f
        update(state.copy(phase=phase,level=if(phase==MainRecordingPhase.RECORDING)level else 0f,
            error=if(phase==MainRecordingPhase.ERROR)snapshot.optString("message","Recording failed") else state.error))
    }
    override fun onCoreEvent(kind:String,payloadJson:String) {
        main()
        if(kind=="backend:bootstrap") {if(visible.isNotEmpty())refreshReadiness();return}
        if(kind!="backend:event" || state.sessionId==null)return
        val event=runCatching {JSONObject(payloadJson)}.getOrNull()?:return
        if(event.optString("sessionId")!=state.sessionId)return
        val sequence=event.optLong("sequence",-1)
        if(sequence>=0 && sequence<=lastSequence)return
        if(sequence>=0)lastSequence=sequence
        frameVersion++
        val body=event.optJSONObject("kind")?:return
        val payload=body.optJSONObject("payload")?:return
        when(body.optString("type")) {
            "dictation_state_changed" -> applySnapshot(payload)
            "dictation_completed" -> {
                if(payload.optString("sessionId")!=state.sessionId)return
                starting=false
                if(cancelPending)return
                update(state.copy(phase=MainRecordingPhase.COMPLETED,level=0f,
                    rawText=payload.optString("rawText"),finalText=payload.optString("polishedText"),error=""))
            }
        }
    }
    companion object {
        private val owners=AtomicLong()
        private fun nextOwner():Long {val n=owners.incrementAndGet();check(n>0);return n}
    }
}
