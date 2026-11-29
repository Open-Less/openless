package com.openless.app.mainui.core

import org.json.JSONObject
import java.util.UUID

/** Metadata-only view of an identified Core frame. No transcript, clipboard or
 * control authority is projected through this external-session mirror. */
internal object NativeCapsuleFrames {
    data class Frame(val state:String,val message:String?,val level:Float,val sessionId:String)
    fun decode(raw:String):Frame? = runCatching {
        val event=JSONObject(raw)
        val sid=event.optString("sessionId")
        if(sid.length!=36 || UUID.fromString(sid).toString()!=sid)return null
        val kind=event.optJSONObject("kind")?:return null
        val data=kind.optJSONObject("payload")?:return null
        if(data.optString("sessionId")!=sid)return null
        val type=kind.optString("type")
        val state=if(type=="dictation_completed")"done" else {
            if(type!="dictation_state_changed")return null
            when(data.optString("phase")){
                "starting"->"starting";"recording"->if(data.optBoolean("recordingReady"))"recording" else "starting";"transcribing"->"transcribing"
                "polishing","inserting"->"polishing";"completed"->"done";"cancelled"->"cancelled";"failed"->"error"
                else->return null
            }
        }
        val level=if(state=="recording")data.optDouble("level",0.0).takeIf{it.isFinite()}?.coerceIn(0.0,1.0)?.toFloat()?:0f else 0f
        Frame(state,data.optString("message").takeUnless{it.isBlank()||it=="null"},level,sid)
    }.getOrNull()
}
