package com.openless.app

import android.os.Looper
import android.text.Spanned
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import org.json.JSONObject

/** Experimental, dedicated recording owner. No deletion, commitText, selection widening or
 * retries. Must receive synchronous native invalidations (including same-caret text edits).
 * A false result means keyboard preview ONLY, never permission to insert a second copy.
 * This adapter is deliberately not enabled by the legacy voice path.
 */
class AndroidSpeechPreedit(
    private val connection: InputConnection,
    val editorGeneration: Long,
    val speechSession: Long,
    private val alive: () -> Boolean,
    private val normalField: () -> Boolean,
    enabled: Boolean = false
) {
    private data class Snapshot(val document: String, val start: Int, val end: Int, val composing: Pair<Int,Int>?)
    private var active = enabled && editorGeneration > 0 && speechSession > 0
    private var expected: Snapshot? = null
    private var owned: Pair<Int,Int>? = null
    private var revision = 0L
    private var core:((String,JSONObject,String,Boolean)->Boolean)?=null
    private fun evidence(s:Snapshot,range:Pair<Int,Int>):JSONObject=JSONObject()
        .put("editor_generation",editorGeneration).put("speech_session",speechSession).put("document",s.document)
        .put("selection",org.json.JSONArray().put(s.start).put(s.end))
        .put("owned_range",org.json.JSONArray().put(range.first).put(range.second))
        .put("native_owned",s.composing!=null)
    fun bindCore(reducer:(String,JSONObject,String,Boolean)->Boolean):Boolean {core=reducer;return acquire()}
    val valid: Boolean get() = active
    var touched: Boolean = false; private set
    var staleFrame: Boolean = false; private set
    private val monitorToken = ((speechSession xor editorGeneration).toInt() and 0x3fffffff) or 0x40000000
    fun revoke() { active = false } // Never finish a preview after focus/cursor revocation.
    /** [cfix] Cancel path: clear our own composing span without committing.
     *  revoke() alone only flips the flag — a partial already written via
     *  setComposingText stays visible in the editor after cancel. Only
     *  clears when the live snapshot still matches our owned expected
     *  state; any drift/external edit revokes without touching text. */
    fun clearComposing(): Boolean {
        if (!touched || expected == null) { revoke(); return false }
        val cur = read() ?: run { revoke(); return false }
        val exp = expected!!
        if (cur != exp || cur.composing == null || cur.composing != owned) { revoke(); return false }
        return try {
            val ok = connection.setComposingText("", 1) && connection.finishComposingText()
            if (ok) { touched = false; expected = null; owned = null }
            revoke(); ok
        } catch (_: RuntimeException) { revoke(); false }
    }
    private fun read(): Snapshot? = try { readNative() } catch (_:RuntimeException) { revoke();null }
    private fun readNative(): Snapshot? {
        if (!active || Looper.myLooper()!=Looper.getMainLooper() || !alive() || !normalField()) return null
        val e=connection.getExtractedText(ExtractedTextRequest().apply { token=monitorToken;hintMaxChars=4096; flags=1 },InputConnection.GET_EXTRACTED_TEXT_MONITOR)?:return null
        val text=e.text?:return null
        if(e.startOffset!=0 || e.partialStartOffset>=0 || e.partialEndOffset>=0 || text.length>4096) return null
        val a=e.selectionStart;val b=e.selectionEnd
        if(a<0 || a!=b || b>text.length || (a>0 && a<text.length && Character.isLowSurrogate(text[a])))return null
        // A plain String cannot prove absence or ownership of composing: fail closed.
        if(text !is Spanned)return null
        val spans=text.getSpans(0,text.length,Any::class.java)
        if(spans.any { text.getSpanFlags(it) and Spanned.SPAN_COMPOSING==0 &&
            it !== android.text.Selection.SELECTION_START && it !== android.text.Selection.SELECTION_END &&
            it.javaClass != android.text.method.SingleLineTransformationMethod::class.java })return null
        val ranges=spans.filter { text.getSpanFlags(it) and Spanned.SPAN_COMPOSING!=0 }
            .map { Pair(text.getSpanStart(it),text.getSpanEnd(it)) }.distinct()
        if(ranges.size>1)return null
        return Snapshot(text.toString(),a,b,ranges.singleOrNull())
    }
    /** Capture the lease and register native text monitoring before the first ASR partial. */
    fun acquire():Boolean {
        val initial=read()?:run {revoke();return false}
        if(initial.composing!=null || (expected!=null && expected!=initial)){revoke();return false}
        if(core?.invoke("speech_lease_acquire",evidence(initial,Pair(initial.start,initial.end)),"",false)==false){revoke();return false}
        expected=initial;owned=Pair(initial.start,initial.end);return true
    }
    private var confirmationConsumed = false
    /** One explicit final write, never a fallback commitText or a retry after uncertainty. */
    fun confirmOnce(revision:Long,text:String):Boolean {
        if(confirmationConsumed || touched || !active || core==null)return false
        confirmationConsumed=true
        // The Core lease is single-acquisition. apply re-reads the original anchor
        // and asks Core for a fresh one-shot plan; acquiring again is lease_terminal.
        return apply(revision,text,true)
    }
    fun choiceEvidence():JSONObject? {
        val current=read()?:return null
        if(current!=expected||current.composing==null||current.composing!=owned){revoke();return null}
        return evidence(current,current.composing)
    }
    fun apply(revision:Long,text:String,finish:Boolean=false):Boolean {
        staleFrame=false
        if(!active || revision<=this.revision || text.isEmpty() || text.length>4096 || text.any { it.isISOControl() && it!='\n' && it!='\t' } || text.codePoints().anyMatch { it in 0xD800..0xDFFF })return false
        val before=read()?:run {revoke();return false}
        if(expected==null) {
            if(before.composing!=null){revoke();return false}
            owned=Pair(before.start,before.end)
            expected=before
        }
        if(before!=expected){revoke();return false}
        val range=owned?:return false
        if(expected?.composing!=null && before.composing!=range){revoke();return false}
        if(before.document.length-(range.second-range.first)+text.length>4096){revoke();return false}
        // Both calls are synchronous in the editor domain. No batch can make a hostile
        // InputConnection atomic; exact readback below is mandatory, never a retry.
        try {
            if(core?.invoke("speech_lease_plan",evidence(before,range),text,finish)==false){revoke();return false}
            touched=true
            if(!connection.setComposingRegion(range.first,range.second) || !connection.setComposingText(text,1)){revoke();return false}
            val end=range.first+text.length
            val target=before.document.substring(0,range.first)+text+before.document.substring(range.second)
            val after=read()
            if(after!=Snapshot(target,end,end,Pair(range.first,end))){revoke();return false}
            expected=after;owned=Pair(range.first,end);this.revision=revision
            if(finish){
                if(!connection.finishComposingText()){revoke();return false}
                val settled=read()
                if(settled!=Snapshot(target,end,end,null)){revoke();return false}
                if(core?.invoke("speech_lease_ack",evidence(requireNotNull(settled),Pair(end,end)),text,true)==false){revoke();return false}
                revoke()
            }else if(core?.invoke("speech_lease_ack",evidence(requireNotNull(after),Pair(range.first,end)),text,false)==false){revoke();return false}
            return true
        }catch(_:ImeSpeechStaleFrame){staleFrame=true;return false}
        catch(_:RuntimeException){revoke();return false}
    }
    /** Service must forward onUpdateSelection; composing lost with unchanged caret revokes. */
    fun observeSelection(start:Int,end:Int,composingStart:Int,composingEnd:Int) {
        val e=expected?:return
        val c=if(composingStart>=0 && composingEnd>composingStart)Pair(composingStart,composingEnd)else null
        if(start!=e.start || end!=e.end || c!=e.composing)revoke()
    }
    fun observeExtracted(token:Int,value:android.view.inputmethod.ExtractedText?) {
        if(token!=monitorToken || !active)return
        val e=expected?:return
        if(value==null || value.startOffset!=0 || value.partialStartOffset>=0 || value.partialEndOffset>=0 ||
            value.text?.toString()!=e.document || value.selectionStart!=e.start || value.selectionEnd!=e.end)revoke()
        // Native span ownership must still be present even if text/caret did not change.
        if(active && read()!=e)revoke()
    }
    /** Native full/partial text notifications not attributable to our synchronous write. */
    fun observeExternalEdit() { revoke() }
}
