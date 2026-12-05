package com.openless.app

import android.os.Looper
import android.text.Spanned
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection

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
    fun revoke() { active = false } // Never finish a preview after focus/cursor revocation.
    private fun read(): Snapshot? = try { readNative() } catch (_:RuntimeException) { revoke();null }
    private fun readNative(): Snapshot? {
        if (!active || Looper.myLooper()!=Looper.getMainLooper() || !alive() || !normalField()) return null
        val e=connection.getExtractedText(ExtractedTextRequest().apply { hintMaxChars=4096; flags=1 },0)?:return null
        val text=e.text?:return null
        if(e.startOffset!=0 || e.partialStartOffset>=0 || e.partialEndOffset>=0 || text.length>4096) return null
        val a=e.selectionStart;val b=e.selectionEnd
        if(a<0 || a!=b || b>text.length || (a>0 && a<text.length && Character.isLowSurrogate(text[a])))return null
        // A plain String cannot prove absence or ownership of composing: fail closed.
        if(text !is Spanned)return null
        val ranges=text.getSpans(0,text.length,Any::class.java).filter { text.getSpanFlags(it) and Spanned.SPAN_COMPOSING!=0 }
            .map { Pair(text.getSpanStart(it),text.getSpanEnd(it)) }.distinct()
        if(ranges.size>1)return null
        return Snapshot(text.toString(),a,b,ranges.singleOrNull())
    }
    fun apply(revision:Long,text:String,finish:Boolean=false):Boolean {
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
                revoke()
            }
            return true
        }catch(_:RuntimeException){revoke();return false}
    }
    /** Service must forward onUpdateSelection; composing lost with unchanged caret revokes. */
    fun observeSelection(start:Int,end:Int,composingStart:Int,composingEnd:Int) {
        val e=expected?:return
        val c=if(composingStart>=0 && composingEnd>composingStart)Pair(composingStart,composingEnd)else null
        if(start!=e.start || end!=e.end || c!=e.composing)revoke()
    }
    /** Native full/partial text notifications not attributable to our synchronous write. */
    fun observeExternalEdit() { revoke() }
}
