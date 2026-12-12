package com.openless.app

import org.json.JSONObject
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/** Native-only mobile speech coordinator. Polling advances Core graphemes, never slices UTF16
 * in the UI and never starts an ASR/LLM call. Exactly one final provider job per owner.
 * nativeInvoke wraps {ok,value}; liveCall returns the Core mailbox object directly.
 */
class ImeSpeechStaleFrame:RuntimeException()
data class ImeSpeechWord(val original:String,val alternatives:List<String>)
data class ImeSpeechFrame(val revision:Long,val text:String,val target:String,val settled:Boolean,val revoked:Boolean,val suggestion:String?,val words:List<ImeSpeechWord> = emptyList(),val timedOut:Boolean = false)
class ImeSpeechDraft(
    generation:Long,
    private val liveCall:(String,String,String)->String,
    private val invoke:(String,String)->String,
    private val render:(ImeSpeechFrame)->Unit,
    private val failed:()->Unit = {},
    private val ready:()->Unit = {},
    private val allowed:()->Boolean = { true }
):AutoCloseable {
    private val closed=AtomicBoolean(false)
    private val finishing=AtomicBoolean(false)
    private val revoked=AtomicBoolean(false)
    private val worker=Executors.newSingleThreadScheduledExecutor { r->Thread(r,"ImeSpeechDraft").apply { isDaemon=true } }
    @Volatile private var handle=""
    private var bound=false
    private val rendered=AtomicLong(0)
    @Volatile private var pollTask:java.util.concurrent.ScheduledFuture<*>?=null
    init {
        worker.execute {
            try {
                val created=outer("ime_speech_create",JSONObject().put("generation",generation))
                handle=created.getString("handle")
                if(revoked.get())call("speech_revoke")
                if(closed.get())destroy() else ready()
            }catch(_:Exception){failed();close()}
        }
        pollTask=worker.scheduleWithFixedDelay({
            if(!closed.get() && handle.isNotEmpty())try {
                paint(if(bound)outer("ime_speech_poll",JSONObject().put("handle",handle)) else call("speech_poll"))
            }catch(_:Exception){failed();close()}
        },40,40,TimeUnit.MILLISECONDS)
    }
    private fun outer(op:String,args:JSONObject):JSONObject {
        check(!closed.get() && allowed()) { "speech permission revoked" }
        val reply=JSONObject(invoke(op,args.toString()));check(reply.optBoolean("ok"));return reply.getJSONObject("value").also { check(it.optBoolean("ok")) }
    }
    private fun call(op:String,args:JSONObject=JSONObject()):JSONObject = JSONObject(liveCall(op,handle,args.toString())).also{check(it.optBoolean("ok"))}
    @Synchronized private fun paint(v:JSONObject) {
        if(closed.get())return
        val sequence=v.getString("frame").toLong()
        while(true){val old=rendered.get();if(sequence<=old)return;if(rendered.compareAndSet(old,sequence))break}
        if(v.getBoolean("settled"))pollTask?.cancel(false) // Late provider replies paint directly.
        render(ImeSpeechFrame(v.getString("revision").toLong(),v.getString("text"),v.getString("target"),v.getBoolean("settled"),v.getBoolean("revoked"),v.optString("suggestion").takeUnless{it.isEmpty()||it=="null"},v.optJSONArray("words")?.let{words->(0 until words.length()).map{index->val w=words.getJSONObject(index);val a=w.getJSONArray("alternatives");ImeSpeechWord(w.getString("original"),(0 until a.length()).map{a.getString(it)})}}?:emptyList(),v.optBoolean("timed_out",false)))
    }
    fun stopCapture() { if(!closed.get() && handle.isNotEmpty())runCatching { call("speech_stop") } }
    fun bind(session:String) { if(!closed.get())worker.execute {
        if(closed.get())return@execute
        try {call("speech_bind",JSONObject().put("session",session));bound=true}catch(_:Exception){failed();close()}
    } }
    fun chooseWord(revision:Long,word:Int,alternative:Int,evidence:JSONObject?) {
        if(closed.get())return
        worker.execute {if(!closed.get())runCatching{paint(call("speech_nbest_choose",JSONObject().put("revision",revision.toString()).put("word",word).put("alternative",alternative).put("preview_only",evidence==null).put("evidence",evidence?:JSONObject.NULL)))}}
    }
    fun finishWords(){if(!closed.get())worker.execute{runCatching{paint(call("speech_nbest_finish"))}}}
    fun finalText(text:String?,words:org.json.JSONArray?=null) {
        if(closed.get() || !allowed() || !finishing.compareAndSet(false,true))return
        worker.execute {
            if(closed.get() || !allowed())return@execute
            try {
                val final=call("speech_final",JSONObject().put("text",text?.takeIf { it.length<=4096 }?:JSONObject.NULL).put("words",words?:JSONObject.NULL))
                paint(final)
                if(final.getString("target").isEmpty()) { failed();return@execute }
                // Separate provider domain: the owner/timer keeps running during this single
                // bounded request, so Core can settle at 2500ms before a late reply arrives.
                val h=handle
                providers.execute {
                    try { val v=outer("ime_speech_polish",JSONObject().put("handle",h));paint(v) }
                    catch(_:Exception){ if(!closed.get())failed() }
                }
            }catch(_:Exception){failed();close()}
        }
    }
    /** Bounded synchronous lease reducer for the real editor-domain adapter only. */
    fun lease(operation:String,evidence:JSONObject,text:String="",finish:Boolean=false):Boolean {
        if(closed.get() || handle.isEmpty())return false
        val args=JSONObject().put("evidence",evidence).put("text",text).put("finish",finish)
        val reply=runCatching {JSONObject(liveCall(operation,handle,args.toString()))}.getOrNull()?:return false
        if(reply.optString("error")=="stale_frame")throw ImeSpeechStaleFrame()
        return reply.optBoolean("ok")
    }
    /** Invalidates write authority, not the keyboard preview. Never resurrects after ABA. */
    fun revoke() {
        revoked.set(true)
        // Synchronous bounded reducer ONLY, no provider/backend IO. Do not queue native
        // revocation behind a poll while a provider completion races the editor callback.
        if(!closed.get() && handle.isNotEmpty())runCatching {paint(call("speech_revoke"))}
    }
    private fun destroy(){if(handle.isNotEmpty()){runCatching{call("speech_destroy")};handle=""}}
    override fun close(){if(closed.compareAndSet(false,true)){worker.execute {destroy()};worker.shutdown()}}
    companion object {
        private val providers=java.util.concurrent.ThreadPoolExecutor(2,2,0,TimeUnit.MILLISECONDS,
            java.util.concurrent.ArrayBlockingQueue<Runnable>(16),
            java.util.concurrent.ThreadFactory { r->Thread(r,"ImeSpeechFinalPolish").apply { isDaemon=true } },
            java.util.concurrent.ThreadPoolExecutor.DiscardPolicy()) // Core's deadline settles a dropped job locally.
    }
}
