package com.openless.app.mainui.capture

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Bundle
import android.os.Looper
import android.os.ResultReceiver
import android.os.SystemClock
import com.openless.app.OpenLessAccessibilityService
import com.openless.app.OpenLessAppContext
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/** Worker-only IPC client for captured accessibility insertion targets. */
object NativeCapturedInsertion {
    @JvmStatic fun capture(): String = call("capture", "", "")
    @JvmStatic fun finish(token: String, text: String): String = call("finish", token, text)
    @JvmStatic fun abort(token: String) { call("abort", token, "") }
    /** No editor was captured: never look up current focus or claim insertion. */
    @JvmStatic fun copyFallback(text: String): String {
        check(Looper.myLooper() != Looper.getMainLooper()) { "Captured insertion IPC requires a worker" }
        if (text.isEmpty() || text.length > 131072) return "unavailable"
        val context = OpenLessAppContext.context ?: return "unavailable"
        return try {
            val clip = android.content.ClipData.newPlainText("OpenLess", text)
            if (android.os.Build.VERSION.SDK_INT >= 33) {
                clip.description.extras = android.os.PersistableBundle().apply {
                    putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true)
                }
            }
            context.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(clip)
            "copied"
        } catch (_: RuntimeException) { "unavailable" }
    }
    private fun call(op: String, token: String, text: String): String {
        check(Looper.myLooper() != Looper.getMainLooper()) { "Captured insertion IPC requires a worker" }
        val context=OpenLessAppContext.context ?: return "unavailable"
        val done=CountDownLatch(1);val result=AtomicReference("timeout")
        val reply=object:ResultReceiver(null) {
            override fun onReceiveResult(code:Int,data:Bundle?) {result.set(data?.getString("result")?:"unavailable");done.countDown()}
        }
        return try {
            context.sendBroadcast(Intent(context,NativeCapturedInsertionReceiver::class.java)
                .putExtra("op",op).putExtra("token",token).putExtra("text",text).putExtra("reply",reply))
            if(done.await(2500,TimeUnit.MILLISECONDS))result.get() else "timeout"
        } catch(_:RuntimeException) {"unavailable"}
    }
}

class NativeCapturedInsertionReceiver:BroadcastReceiver() {
    @Suppress("DEPRECATION")
    override fun onReceive(context:Context,intent:Intent?) {
        if(intent==null)return
        val reply=intent.getParcelableExtra("reply") as? ResultReceiver ?:return
        val result=try {
            OpenLessAccessibilityService.capturedInsertionCleanup = ::serviceEnded
            val current=OpenLessAccessibilityService.instance
            if(current !== service.get()) {targets.clear();service=java.lang.ref.WeakReference(current)}
            when(intent.getStringExtra("op")) {
                "capture"->targets.capture()
                "finish"->targets.finish(intent.getStringExtra("token").orEmpty(),intent.getStringExtra("text").orEmpty())
                "abort"->{targets.abort(intent.getStringExtra("token").orEmpty());"aborted"}
                else->"unavailable"
            }
        } catch(_:RuntimeException) {"unavailable"}
        reply.send(0,Bundle().apply{putString("result",result)})
    }
    companion object {
        private var service=java.lang.ref.WeakReference<OpenLessAccessibilityService>(null)
        private val main = Handler(Looper.getMainLooper())
        private fun serviceEnded(ended:OpenLessAccessibilityService) {
            if(service.get() === ended) {targets.clear();service.clear()}
        }
        private val targets=CapturedInsertionTargets(
            capture={OpenLessAccessibilityService.captureInsertionTargetFromCommand().orEmpty()},
            replace={generation,text->OpenLessAccessibilityService.replaceCapturedSelectionFromCommand(generation,text).reason.lowercase(java.util.Locale.ROOT)},
            release={generation->service.get()?.releaseCapturedInsertionTarget(generation)},
            schedule={delay,task->val work=Runnable{task()};check(main.postDelayed(work,delay));AutoCloseable{main.removeCallbacks(work)}},
        )
    }
}

/** Process-local opaque target table for captured insertion tokens. */
internal class CapturedInsertionTargets(
    private val capture:()->String,
    private val replace:(Long,String)->String,
    private val now:()->Long=SystemClock::elapsedRealtime,
    private val release:(Long)->Unit={},
    private val schedule:((Long,()->Unit)->AutoCloseable)?=null,
) {
    private data class Target(val generation:Long,val start:Int,val end:Int,val source:String,val expires:Long,var timer:AutoCloseable?=null)
    private val targets=LinkedHashMap<String,Target>()
    @Synchronized fun capture():String {
        prune()
        if(targets.size>=64)return "unavailable"
        val parts=capture.invoke().split('|',limit=6)
        if(parts.size!=6)return "unavailable"
        val generation=parts[0].toLongOrNull()?.takeIf{it>0}?:return "unavailable"
        fun reject():String {release(generation);return "unavailable"}
        if(parts[1].isBlank() || parts[2].toIntOrNull()?.let{it>=0}!=true)return reject()
        val a=parts[3].toIntOrNull()?:return reject();val b=parts[4].toIntOrNull()?:return reject()
        val source=parts[5];val start=minOf(a,b);val end=maxOf(a,b)
        if(source.length>131072 || start<0 || end>source.length || !boundary(source,start) || !boundary(source,end))return reject()
        val token=UUID.randomUUID().toString()
        val target=Target(generation,start,end,source,now()+300000)
        targets[token]=target
        try {target.timer=schedule?.invoke(300000){expire(token)}}
        catch(_:RuntimeException){remove(token);return "unavailable"}
        return token
    }
    @Synchronized fun finish(token:String,text:String):String {
        val target=targets.remove(token)?:return "target_changed"
        try {
            target.timer?.close();target.timer=null
            if(now()>=target.expires || text.isEmpty() || text.length>131072)return "target_changed"
            val replacement=if(target.start==target.end) {
                target.source.substring(0,target.start)+text+target.source.substring(target.end)
            } else text
            return replace(target.generation,replacement)
        } finally {release(target.generation)}
    }
    @Synchronized fun abort(token:String) {remove(token)}
    @Synchronized fun clear() {targets.keys.toList().forEach{remove(it)}}
    @Synchronized private fun expire(token:String) {
        val target=targets[token]?:return
        val remaining=target.expires-now()
        if(remaining<=0)remove(token)
        else target.timer=schedule?.invoke(remaining){expire(token)}
    }
    private fun remove(token:String) {
        val target=targets.remove(token)?:return
        try {target.timer?.close()} finally {target.timer=null;release(target.generation)}
    }
    private fun prune() {val t=now();targets.filterValues{it.expires<=t}.keys.toList().forEach{remove(it)}}
    private fun boundary(s:String,at:Int)=at==0 || at==s.length || !(s[at-1].isHighSurrogate() && s[at].isLowSurrogate())
}
