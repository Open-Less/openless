package com.openless.app.mainui.capture

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Looper
import com.openless.app.*
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Native-only owner of IME capture admissions. */
class NativeImeProducerBridge(
    context:Context, private val ui:NativeUiGateway, private val capture:NativeCaptureGateway,
    private val permission:()->Boolean = {context.applicationContext.checkSelfPermission(Manifest.permission.RECORD_AUDIO)==PackageManager.PERMISSION_GRANTED},
    private val promote:(CapturePromotionRequest)->CapturePromotionLauncher.Result = {CapturePromotionLauncher.request(context.applicationContext,it)},
    private val imeEvent:(String)->Unit = OpenLessOverlayBridge::onImeSessionEvent,
    private val frame:(String,String?,Float,String?)->Unit = {_,_,_,_->},
    private val source:CaptureProducerSource=CaptureProducerSource.IME,
) : OpenLessProducerCaptureBridge,NativeCoreEvents.Listener {
    private data class Owner(val identity:CaptureProducerOwner,val active:Boolean,val attached:Boolean,val sensitive:Boolean)
    private data class Pending(val owner:CaptureProducerOwner,val id:Long,val args:JSONObject,val request:CapturePromotionRequest,
        var lease:CaptureServiceLease?=null,var sid:String?=null,var cancelled:Boolean=false,var terminal:Boolean=false,
        var abortReason:String?=null,var releaseConfirmed:Boolean=false,var stopRequested:Boolean=false,var cloudBusy:Boolean=false,var desiredCloud:Boolean?=null,var finishQueued:Boolean=false,var pendingStop:JSONObject?=null,
        var promotion:AutoCloseable?=null,var observer:AutoCloseable?=null)
    private val scope=ui.openScope()
    private val events=NativeCoreEvents.observe(this)
    private var owner:Owner?=null
    private val requests=LinkedHashMap<Long,Pending>()
    private val observers=LinkedHashMap<Long,Pair<CaptureProducerOwner,(String)->Unit>>()
    private var observerId=0L
    override fun observe(owner:CaptureProducerOwner,callback:(String)->Unit):AutoCloseable {
        main();check(owner.source==source && owner.valid());check(observers.size<64 && observerId<Long.MAX_VALUE)
        val id=++observerId;observers[id]=owner to callback
        return AutoCloseable {main();observers.remove(id)}
    }
    private fun emit(p:Pending,value:JSONObject){
        val json=value.toString()
        if(source==CaptureProducerSource.IME)imeEvent(json)
        else observers.values.filter{it.first==p.owner}.map{it.second}.forEach{it(json)}
    }

    private fun main(){check(Looper.myLooper()==Looper.getMainLooper())}
    private fun origin(source:CaptureProducerSource):CaptureOrigin {
        require(source==this.source){"Capture producer mismatch"}
        return if(source==CaptureProducerSource.IME)CaptureOrigin.IME else CaptureOrigin.OVERLAY
    }
    override fun updateOwner(owner:CaptureProducerOwner,active:Boolean,attached:Boolean,sensitive:Boolean){
        main();require(owner.valid());origin(owner.source)
        val old=this.owner
        if(old!=null && old.identity!=owner)revokeOwner(old.identity)
        capture.setOwner(origin(owner.source),owner.generation,owner.targetEpoch,active&&!sensitive,false,attached)
        this.owner=Owner(owner,active,attached,sensitive)
    }
    override fun revokeOwner(owner:CaptureProducerOwner){
        main();if(this.owner?.identity!=owner)return
        capture.setOwner(origin(owner.source),owner.generation,owner.targetEpoch,false,false,false)
        this.owner=null
        requests.values.filter{it.owner==owner&&!it.terminal}.toList().forEach{cancel(it)}
    }
    override fun command(owner:CaptureProducerOwner,json:String):String {
        main()
        return try{
            require(json.length<=16384);val args=JSONObject(json)
            val live=this.owner?:error("IME owner unavailable")
            check(live.identity==owner && live.active && live.attached && !live.sensitive){"IME owner is not live"}
            val id=args.getLong("requestId");require(id>0)
            when(args.getString("action")){
                "start"->start(owner,id,args)
                "cancel"->{val p=owned(owner,id,args);cancel(p)}
                "stop"->{val p=owned(owner,id,args)
                    if(!p.stopRequested){p.stopRequested=true
                        if(p.sid==null || p.cloudBusy)p.pendingStop=args else finish(p,args)}}
                "cloud"->{val p=owned(owner,id,args);cloud(p,args.getBoolean("cloud"))}
                "style"->{
                    check(source==CaptureProducerSource.OVERLAY){"Unsupported producer style gesture"}
                    val p=owned(owner,id,args);check(p.sid!=null&&!p.stopRequested&&!p.cancelled){"Recording style target unavailable"}
                    ui.invoke(scope,"capture_previous_style",leaseArgs(p),{it}) {result->
                        if(result.isFailure && !p.terminal && !p.cancelled)emit(p,JSONObject().put("kind","notice").put("requestId",p.id).put("sessionId",p.sid).put("error","StyleChangeFailed").put("terminal",false))
                    }
                }
                else->error("Unsupported IME action")
            }
            JSONObject().put("ok",true).put("queued",true).toString()
        }catch(error:RuntimeException){JSONObject().put("ok",false).put("error",error.message?:"IME capture rejected").toString()}
    }
    private fun owned(owner:CaptureProducerOwner,id:Long,args:JSONObject):Pending {
        val p=requests[id]?:error("Unknown IME request")
        check(p.owner==owner && !p.terminal){"IME request is retired"}
        check(p.abortReason==null || args.getString("action")=="cancel"){"Capture cancellation is pending"}
        args.optString("sessionId").takeIf{it.isNotEmpty()}?.let{check(it==p.sid){"IME session identity mismatch"}}
        return p
    }
    private fun start(owner:CaptureProducerOwner,id:Long,args:JSONObject){
        check(!requests.containsKey(id)){"IME request already consumed"}
        check(permission()){"Microphone permission is required"}
        val permissionState=capture.permissionSnapshot()
        val epoch=if(permissionState.second)permissionState.first else {
            check(permissionState.first<Long.MAX_VALUE);(permissionState.first+1).also{capture.setPermission(it,true)}
        }
        if(requests.size>=256)requests.entries.removeAll{it.value.terminal}
        check(requests.size<256){"Too many IME requests"}
        val admission=capture.beginUserAction(origin(owner.source),id,owner.generation,owner.targetEpoch,epoch,id,30000)
        val p=Pending(owner,id,JSONObject(args.toString()),admission);requests[id]=p
        p.promotion=capture.observePromotion(admission){outcome->
            if(p.cancelled||p.terminal)return@observePromotion
            when(outcome){
                is NativeCaptureGateway.Promotion.Confirmed->confirmed(p,outcome.lease)
                is NativeCaptureGateway.Promotion.Rejected->error(p,"PermissionDenied")
                is NativeCaptureGateway.Promotion.Uncertain->error(p,"CaptureConfirmationUnknown")
            }
        }
        try{when(val result=promote(admission)){
            CapturePromotionLauncher.Result.Scheduled->Unit
            is CapturePromotionLauncher.Result.Rejected->error(p,result.failure.name)
        }}catch(failure:RuntimeException){runCatching{capture.cancelAdmission(admission)};error(p,"CaptureStartRejected")}
    }
    private fun confirmed(p:Pending,lease:CaptureServiceLease){
        if(p.cancelled||p.terminal||p.lease!=null)return
        android.util.Log.i("OpenLessCapture", "source=$source stage=promoted requestId=${p.id}")
        p.lease=lease;p.promotion?.close();p.promotion=null
        p.observer=capture.observe(lease){event->
            if(p.terminal)return@observe
            when(event){
                is CaptureServiceEvent.SessionBound->{
                    if(p.sid!=null)return@observe
                    p.sid=event.sessionId
                    android.util.Log.i("OpenLessCapture", "source=$source stage=bound requestId=${p.id}")
                    if(p.cancelled){capture.cancelAdmission(p.request);return@observe}
                    emit(p,JSONObject().put("kind","started").put("requestId",p.id).put("sessionId",event.sessionId))
                    p.desiredCloud?.let{p.desiredCloud=null;cloud(p,it);return@observe}
                    if(p.cloudBusy)return@observe
                    p.pendingStop?.let{p.pendingStop=null;finish(p,it)}
                }
                is CaptureServiceEvent.Quarantined->error(p,"Persistence")
                is CaptureServiceEvent.UnboundAdmissionRetired->error(p,p.abortReason?:"Cancelled")
                is CaptureServiceEvent.ReleaseConfirmed->{
                    p.releaseConfirmed=true
                    p.abortReason?.let{error(p,it)} // release is not transcription completion
                }
            }
        }
        val args=JSONObject(p.args.toString()).put("admissionId",p.request.admissionId).put("undecided",source==CaptureProducerSource.OVERLAY)
        ui.invoke(scope,"capture_start",args,{value->
            val sid=value as? String?:error("Missing Core session");check(sid.length==36 && java.util.UUID.fromString(sid).toString()==sid);sid
        }){result->
            if(p.terminal||p.cancelled)return@invoke
            result.fold({sid->if(p.sid!=null&&p.sid!=sid)error(p,"SessionMismatch")},{error(p,CaptureFailureNotice.category(it,"CaptureStartFailed"))})
        }
    }
    private fun leaseArgs(p:Pending):JSONObject {
        val lease=p.lease?:error("Microphone service not promoted");val sid=p.sid?:error("Core session not reserved")
        return JSONObject().put("admissionId",p.request.admissionId).put("origin",p.request.origin.name)
            .put("requestId",p.request.requestId).put("ownerGeneration",p.request.ownerGeneration)
            .put("targetEpoch",p.request.targetEpoch).put("permissionEpoch",p.request.permissionEpoch)
            .put("serviceGeneration",lease.serviceGeneration).put("sessionId",sid)
    }
    private fun finish(p:Pending,args:JSONObject){
        if(p.cancelled||p.terminal||p.finishQueued)return
        p.finishQueued=true
        android.util.Log.i("OpenLessCapture", "source=$source stage=finish requestId=${p.id}")
        val flags=leaseArgs(p)
        for(key in listOf("raw","quickNote","translation")) {
            if(args.has(key)) {check(args.opt(key) is Boolean);flags.put(key,args.getBoolean(key));p.args.put(key,args.getBoolean(key))}
        }
        if(p.args.optBoolean("cloud"))flags.remove("quickNote")
        ui.invoke(scope,"capture_finish",flags,{it as? JSONObject?:error("Missing dictation result")}){result->
            if(p.terminal||p.cancelled)return@invoke
            result.fold({completed(p,it)},{
                // Only allowlisted categories reach logcat/UI, never provider bodies or speech.
                error(p,CaptureFailureNotice.category(it,"CaptureFinishFailed"))
            })
        }
    }
    private fun cloud(p:Pending,enabled:Boolean){
        if(p.sid==null || p.cloudBusy){p.desiredCloud=enabled;return}
        p.cloudBusy=true
        ui.invoke(scope,"capture_cloud",leaseArgs(p).put("cloud",enabled),{Unit}){result->
            p.cloudBusy=false;if(p.terminal||p.cancelled)return@invoke
            if(result.isFailure){abort(p,"DestinationChangeFailed");return@invoke}
            p.args.put("cloud",enabled)
            p.desiredCloud?.let{p.desiredCloud=null;cloud(p,it);return@invoke}
            p.pendingStop?.let{p.pendingStop=null;finish(p,it)}
        }
    }
    private fun abort(p:Pending,reason:String) {
        if(p.terminal)return
        p.abortReason=reason;p.cancelled=true;p.desiredCloud=null;p.pendingStop=null
        // A destination-write failure does not stop Core. Cancel the exact admission
        // and retain its observer until the recorder acknowledges release/retirement.
        val accepted=runCatching{capture.cancelAdmission(p.request)}.isSuccess
        if(accepted && p.releaseConfirmed){error(p,reason);return}
        if(!p.terminal)emit(p,JSONObject().put("kind","notice").put("requestId",p.id).put("sessionId",p.sid)
            .put("error",if(accepted)reason else "CaptureCancellationUnconfirmed").put("terminal",false))
    }
    private fun cancel(p:Pending){
        if(p.terminal)return
        p.abortReason?.let{abort(p,it);return}
        capture.cancelAdmission(p.request)
        p.cancelled=true
        error(p,"Cancelled")
    }
    private fun completed(p:Pending,result:JSONObject){
        if(p.terminal||p.cancelled||result.optString("sessionId")!=p.sid)return
        // The microphone notification can finish this exact overlay session.
        // IME still needs its explicit commit to avoid injecting into an editor.
        if(!p.stopRequested && source!=CaptureProducerSource.OVERLAY){error(p,"ExternalStop");return}
        val text=result.optString("polishedText")
        val output=result.optString("inserted").takeIf { it in setOf("inserted","pasteSent","copiedFallback","notRequested") } ?: "unknown"
        android.util.Log.i("OpenLessCapture", "source=$source stage=completed output=$output requestId=${p.id}")
        p.terminal=true;close(p)
        emit(p,JSONObject().put("kind","completed").put("requestId",p.id).put("sessionId",p.sid)
            .put("text",text).put("inserted",result.optString("inserted")).put("cloud",p.args.optBoolean("cloud"))
            .put("quickNote",p.pendingStop?.optBoolean("quickNote")?:p.args.optBoolean("quickNote")))
    }
    private fun error(p:Pending,reason:String){
        if(p.terminal)return;p.terminal=true;close(p)
        android.util.Log.w("OpenLessCapture", "source=$source stage=terminal reason=$reason requestId=${p.id}")
        emit(p,JSONObject().put("kind",if(reason=="Cancelled" && source==CaptureProducerSource.OVERLAY)"cancelled" else "error").put("requestId",p.id).put("sessionId",p.sid).put("error",reason))
    }
    private fun close(p:Pending){p.promotion?.close();p.promotion=null;p.observer?.close();p.observer=null}
    override fun onCoreEvent(kind:String,payloadJson:String){
        main();if(kind!="backend:event")return
        val event=runCatching{JSONObject(payloadJson)}.getOrNull()?:return
        val sid=event.optString("sessionId");val p=requests.values.firstOrNull{it.sid==sid&&!it.terminal&&!it.cancelled}?:return
        val kindValue=event.optJSONObject("kind")?:return;val data=kindValue.optJSONObject("payload")?:return
        when(kindValue.optString("type")){
            "dictation_completed"->completed(p,data)
            "dictation_state_changed"->{
                if(data.optString("sessionId")!=sid)return
                val phase=data.optString("phase")
                val state=when(phase){"starting"->"starting";"recording"->if(data.optBoolean("recordingReady"))"recording" else "starting";"transcribing"->"transcribing";"polishing"->"polishing";"cancelled"->"cancelled";"failed"->"error";else->return}
                val level=data.optDouble("level",0.0).takeIf{it.isFinite()}?.coerceIn(0.0,1.0)?.toFloat()?:0f
                frame(state,data.optString("message").takeIf{it!="null"},level,sid)
                // A failed frame contains only a coarse Core code. The queued finish
                // reply carries the actual stage error; do not retire it first.
                if(phase=="cancelled")error(p,"Cancelled")
                else if(phase=="failed" && !p.finishQueued)error(p,"CaptureFailed")
            }
        }
    }
}
