package com.openless.app

import android.os.Handler
import android.os.Looper
import android.text.SpannableString
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

/** Captured real client, admitted only for complete <=4096 UTF-16 extracted docs in text fields.
 * Reuses batch-nine executor for ledger/batch/Unknown handling; only this private port edits OS.
 */
class AndroidImeLivePort(private val connection: InputConnection, private val editor: String,
    private val alive: () -> Boolean, private val normalField: () -> Boolean) : ImeLivePort {
    internal companion object {
        fun cursorWindow(text: String, edge: Int, backwards: Boolean): String {
            var other = edge
            var remaining = 128
            if (backwards) {
                while (other > 0 && remaining-- > 0) other -= Character.charCount(text.codePointBefore(other))
                return text.substring(other, edge)
            }
            while (other < text.length && remaining-- > 0) other += Character.charCount(text.codePointAt(other))
            return text.substring(edge, other)
        }
    }

    private val main = Handler(Looper.getMainLooper())
    private var version = 1L
    private val monitorToken = (editor.toLongOrNull() ?: 0L).and(Int.MAX_VALUE.toLong()).toInt()
    private var fingerprint = ""
    @Volatile var writing = false; private set
    var last: ImeLiveSnapshot? = null; private set
    private var snapshotDirty = true
    private var selectionStart = -1
    private var selectionEnd = -1
    private var claim: ((ImeLiveSnapshot) -> Boolean)? = null
    private var receipt = ImeLiveReceipt("not_applied", null, "")
    // Batch depth owned by this adapter and evidence from its last mutate().
    // On API 33+ a real InputConnection returns false from the outermost
    // endBatchEdit() even after a fully verified commit (nested ends return
    // true). Only that exact situation is normalized below; an exception, a
    // retired/invalid connection, or an unverified inner commit is not.
    private var batchDepth = 0
    // Single evidence that the in-batch mutate() was fully verified (APPLIED
    // already requires sent==true plus exact readback). Cleared at begin and
    // in end's finally so an exception cannot pollute the next gesture.
    private var lastMutateVerified = false
    private val backend = ImeBackendExecutor(object : ImeInputConnectionPort {
        override fun onEditorThread() = Looper.myLooper() == Looper.getMainLooper()
        override fun inspect() = readNow()?.state?.let(::backendState) ?: ImeBackendState("0","0",0,0,"unknown",false,false)
        override fun beginBatchEdit(): Boolean {
            lastMutateVerified = false
            val began = connection.beginBatchEdit()
            if (began) batchDepth++
            return began
        }
        override fun endBatchEdit(): Boolean {
            val outermost = batchDepth == 1
            val verified = lastMutateVerified
            try {
                val ended = connection.endBatchEdit()
                if (ended) return true
                // Narrow normalization: API 33+ outermost end only, this adapter
                // entered exactly one batch, its inner mutate() returned APPLIED
                // with complete readback proof, and the connection is still alive
                // in a normal field. Anything else keeps returning false so the
                // generic executor still downgrades a issued mutation to unknown.
                return android.os.Build.VERSION.SDK_INT >= 33 && outermost &&
                    verified && alive() && normalField()
            } finally {
                if (batchDepth > 0) batchDepth--
                lastMutateVerified = false
            }
        }
        override fun setComposingText(text: String): Boolean = false
        override fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int): Boolean = false
        override fun recoveryReady(token: ImeBackendToken) = false
        override fun commitText(expected: ImeBackendState, text: String, stillAuthorized: () -> Boolean) = mutate(expected,expected.start,expected.end,text,null,stillAuthorized)
        override fun dailyEdit(write: ImeBackendWrite, stillAuthorized: () -> Boolean): ImeBackendResult {
            // The executor has already proven this is either the ordinary range
            // (replace == expected selection) or the sole English double-space
            // widening. Use the authorized replace range, never expected.start/end
            // blindly, so 2..3 replaces exactly the prior space.
            val start = write.replaceStart ?: write.expected.start
            val end = write.replaceEnd ?: write.expected.end
            if (isEnglishDoubleSpaceWrite(write) && !englishDoubleSpaceContentQualifies(write)) return ImeBackendResult.NOT_APPLIED
            return mutate(write.expected,start,end,write.text,write.expectedInserted,stillAuthorized,write.selectionAfter?.toInt(),write.kind=="cursor",write.selectionEndAfter?.toInt())
        }
        override fun undoCommit(expected: ImeBackendState,start:Long,end:Long,text:String,expectedInserted:String,stillAuthorized:()->Boolean) = mutate(expected,start,end,text,expectedInserted,stillAuthorized)
    }, enabled = true)
    fun readNow(): ImeLiveSnapshot? {
        if (Looper.myLooper() != Looper.getMainLooper() || !alive() || !normalField()) return null
        snapshotDirty = true
        val request = ExtractedTextRequest().apply { token = monitorToken; hintMaxChars = 4096; hintMaxLines = 128; flags = 1 }
        val extracted = connection.getExtractedText(request, InputConnection.GET_EXTRACTED_TEXT_MONITOR) ?: return null
        val chars = extracted.text ?: return null
        if (extracted.startOffset != 0 || extracted.partialStartOffset >= 0 || extracted.partialEndOffset >= 0 || chars.length > 4096) return null
        if (translationComposing && chars.toString()==translationDocument && extracted.selectionStart==translationCaret && extracted.selectionEnd==translationCaret) return last
        val text = chars.toString(); val a = minOf(extracted.selectionStart,extracted.selectionEnd); val b = maxOf(extracted.selectionStart,extracted.selectionEnd)
        if (a < 0 || b < a || b > text.length || (a > 0 && a < text.length && Character.isLowSurrogate(text[a])) || (b > 0 && b < text.length && Character.isLowSurrogate(text[b]))) return null
        // Styles are evidence, not decoration: a stripped String cannot prove absence
        // of composing or embedded entities. Fail closed for unknown/semantic spans.
        if (chars !is android.text.Spanned) return null
        if (chars.getSpans(0,chars.length,Any::class.java).any {
            chars.getSpanFlags(it) and android.text.Spanned.SPAN_COMPOSING != 0 ||
                (it !== android.text.Selection.SELECTION_START && it !== android.text.Selection.SELECTION_END &&
                    it.javaClass != android.text.method.SingleLineTransformationMethod::class.java)
        }) return null
        if (BaseInputConnection.getComposingSpanStart(SpannableString(chars)) >= 0) return null
        val stamp = "$a:$b:$text"
        if (fingerprint.isNotEmpty() && fingerprint != stamp) version++
        fingerprint = stamp
        val state = JSONObject().put("editor", editor).put("document_revision", version.toString())
            .put("selection", JSONObject().put("start", text.codePointCount(0, a)).put("end", text.codePointCount(0, b)))
            .put("field", "normal").put("verified", true).put("composing_region", false).put("document", text)
        // Reuse this verified snapshot for refresh_context. No extra editor IPC,
        // full-document code-point arrays or per-character strings on the UI thread.
        val before = cursorWindow(text, a, backwards = true)
        val after = cursorWindow(text, b, backwards = false)
        selectionStart = a; selectionEnd = b
        snapshotDirty = false
        return ImeLiveSnapshot(state, before, after).also { last = it }
    }
    /** Text monitor notices external edits even when the caret did not move / text later ABA
     * restores. Unknown partial updates conservatively revoke Undo rather than guessing them. */
    fun observeExtracted(token:Int, value:android.view.inputmethod.ExtractedText?):Boolean {
        if(token!=monitorToken||!alive()||!normalField()||writing)return false
        if(translationComposing && value?.text?.toString()==translationDocument && value.selectionStart==translationCaret && value.selectionEnd==translationCaret) return false
        val known=last?.state?:return false
        val changed=value==null||value.partialStartOffset>=0||value.partialEndOffset>=0||value.startOffset!=0||
            value.text==null||value.text.length>4096||value.text.toString()!=known.getString("document")||
            minOf(value.selectionStart,value.selectionEnd).let { it<0||it>value.text.length||value.text.toString().codePointCount(0,it)!=known.getJSONObject("selection").getInt("start") }||
            maxOf(value.selectionStart,value.selectionEnd).let { it<0||it>value.text.length||value.text.toString().codePointCount(0,it)!=known.getJSONObject("selection").getInt("end") }
        return changed && invalidateSnapshot()
    }

    fun observeSelection(start: Int, end: Int, composingStart: Int, composingEnd: Int): Boolean {
        if (writing || translationComposing || last == null) return false
        val changed = minOf(start, end) != selectionStart || maxOf(start, end) != selectionEnd ||
            composingStart >= 0 || composingEnd >= 0
        if (!changed || snapshotDirty) return false
        // A delayed selection notification can describe the previous commit. Only
        // dismiss it with a fresh, complete proof; never trust a cached selection
        // for a write, or discard composing/partial document monitor evidence.
        if (composingStart < 0 && composingEnd < 0 && start >= 0 && end >= 0) {
            val priorVersion = version
            val actual = runCatching { readNow() }.getOrNull()
            if (actual != null) return version != priorVersion
            // readNow dirties the cache even on failure. Still revoke this draft.
            version++
            return true
        }
        return invalidateSnapshot()
    }

    private fun invalidateSnapshot(): Boolean {
        val newlyDirty = !snapshotDirty
        snapshotDirty = true
        version++ // including ABA changes before the next full proof
        return newlyDirty
    }
    private var translationComposing = false
    private var translationDocument = ""
    private var translationValue = ""
    private var translationCaret = -1
    private var translationOriginal = ""
    private var translationStart = 0
    private var translationEnd = 0
    private fun clearTranslationPreview() {
        if (translationComposing && alive()) {
            val actual=connection.getExtractedText(ExtractedTextRequest(),0)
            if(actual?.text?.toString()!=translationDocument || actual.selectionStart!=translationCaret || actual.selectionEnd!=translationCaret) { translationComposing=false; return }
            writing=true
            try { connection.setComposingText(translationOriginal, 1); connection.finishComposingText(); connection.setSelection(translationStart,translationEnd) } finally { writing=false; translationComposing=false }
        }
    }
    override fun clearTranslation(): CompletableFuture<Unit> = onMain { clearTranslationPreview() }
    override fun previewTranslation(text: String): CompletableFuture<Boolean> = onMain {
        if (!alive() || !normalField()) false else {
            if (translationComposing && connection.getExtractedText(ExtractedTextRequest(),0)?.let {
                    it.text?.toString()==translationDocument && it.selectionStart==translationCaret && it.selectionEnd==translationCaret
                } != true) {
                translationComposing=false
                return@onMain false
            }
            if(!translationComposing) {
                if(readNow()==null) return@onMain false
                val base=connection.getExtractedText(ExtractedTextRequest(),0) ?: return@onMain false
                if(base.startOffset!=0 || base.selectionStart<0 || base.selectionEnd<0) return@onMain false
                translationStart=minOf(base.selectionStart,base.selectionEnd); translationEnd=maxOf(base.selectionStart,base.selectionEnd)
                translationOriginal=base.text.toString().substring(translationStart,translationEnd)
            }
            writing=true
            try {
                val styled=SpannableString(text).apply { setSpan(android.text.style.UnderlineSpan(),0,length,android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
                connection.setComposingText(styled,1).also {
                    translationComposing=it
                    if (it) translationValue=text
                    if(it) { val actual=connection.getExtractedText(ExtractedTextRequest(),0); translationDocument=actual?.text?.toString().orEmpty(); translationCaret=actual?.selectionEnd ?: -1 }
                }
            } finally { writing=false }
        }
    }
    override fun finishTranslation(): CompletableFuture<Boolean> = onMain {
        if (!translationComposing || !alive() || !normalField()) false else if(connection.getExtractedText(ExtractedTextRequest(),0)?.let { it.text?.toString()==translationDocument && it.selectionStart==translationCaret && it.selectionEnd==translationCaret } != true) { translationComposing=false; false } else {
            writing=true
            try { connection.commitText(translationValue, 1).also { if(it) translationComposing=false } } finally { writing=false }
        }
    }
    override fun capture(): CompletableFuture<ImeLiveSnapshot?> = onMain { clearTranslationPreview(); readNow() }
    override fun captureDraft(): CompletableFuture<ImeLiveSnapshot?> = onMain {
        if (!alive() || !normalField()) null
        else if (snapshotDirty || translationComposing) { clearTranslationPreview(); readNow() }
        else last
    }
    override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> = onMain {
        val scope=grant.getJSONObject("scope"); val token=grant.getJSONObject("token"); val range=grant.getJSONObject("replace")
        val kind=grant.getString("kind")
        val expected=backendState(grant.getJSONObject("expected"))
        val coreScope=ImeBackendScope(scope.getString("session"),scope.getString("generation"),scope.getString("revision"))
        backend.bindScope(coreScope); this.claim=claim; receipt=ImeLiveReceipt("not_applied",null,""); writing=true
        val deadline=android.os.SystemClock.elapsedRealtime()+800
        try {
            val action=ImeBackendWrite(coreScope,ImeBackendToken(token.getString("session"),token.getString("transaction"),token.getString("attempt")),expected,grant.getString("text"),grant.getInt("consume_end"),kind,
                if(kind!="commit")range.getLong("start")else null,if(kind!="commit")range.getLong("end")else null,if(kind!="commit")grant.getString("expected_inserted")else null,grant.optJSONObject("selection_after")?.getLong("start"),grant.optJSONObject("selection_after")?.getLong("end"))
            val result=backend.execute(action){android.os.SystemClock.elapsedRealtime()>deadline}
            val outcome=when(result){ImeBackendResult.APPLIED->"applied";ImeBackendResult.NOT_APPLIED->"not_applied";else->"outcome_unknown"}
            ImeLiveReceipt(outcome,readNow(),receipt.replaced)
        } finally { this.claim=null;writing=false }
    }
    private fun mutate(expected:ImeBackendState,start:Long,end:Long,text:String,inserted:String?,stillAuthorized:()->Boolean,selectionAfter:Int?=null,cursorOnly:Boolean=false,selectionEndAfter:Int?=null):ImeBackendResult {
        lastMutateVerified=false
        val result=mutateVerified(expected,start,end,text,inserted,stillAuthorized,selectionAfter,cursorOnly,selectionEndAfter)
        // Evidence for endBatchEdit normalization: APPLIED from mutateVerified
        // already requires sent==true plus exact document/selection readback
        // (or the cursor-only equivalent). NOT_APPLIED/OUTCOME_UNKNOWN leave
        // the flag clear, so a false outer end is never masked for them. A
        // throw from mutateVerified also leaves it clear.
        lastMutateVerified = result==ImeBackendResult.APPLIED
        return result
    }
    private fun mutateVerified(expected:ImeBackendState,start:Long,end:Long,text:String,inserted:String?,stillAuthorized:()->Boolean,selectionAfter:Int?=null,cursorOnly:Boolean=false,selectionEndAfter:Int?=null):ImeBackendResult {
        val before=readNow()?:return ImeBackendResult.NOT_APPLIED
        if(backendState(before.state)!=expected||!stillAuthorized())return ImeBackendResult.NOT_APPLIED
        val doc=before.state.getString("document");val a=doc.offsetByCodePoints(0,start.toInt());val b=doc.offsetByCodePoints(0,end.toInt())
        val selected=doc.substring(a,b);receipt=ImeLiveReceipt("not_applied",before,selected)
        if (doc.length - (b-a) + text.length > 4096) return ImeBackendResult.NOT_APPLIED
        if(inserted!=null&&inserted!=selected)return ImeBackendResult.NOT_APPLIED
        if(claim?.invoke(before)!=true)return ImeBackendResult.NOT_APPLIED
        if(cursorOnly){
            val target=selectionAfter?:return ImeBackendResult.NOT_APPLIED
            if(target !in 0..doc.codePointCount(0,doc.length))return ImeBackendResult.NOT_APPLIED
            val offset=doc.offsetByCodePoints(0,target)
            if(!alive()||!normalField()||!stillAuthorized())return ImeBackendResult.NOT_APPLIED
            val moved=connection.setSelection(offset,offset);val after=readNow()
            return if(moved&&after!=null&&after.state.getString("document")==doc&&after.state.getJSONObject("selection").getInt("start")==target&&after.state.getJSONObject("selection").getInt("end")==target)ImeBackendResult.APPLIED else ImeBackendResult.OUTCOME_UNKNOWN
        }
        if(inserted!=null&&!connection.setSelection(a,b))return ImeBackendResult.OUTCOME_UNKNOWN
        if(!alive()||!normalField()||!stillAuthorized())return ImeBackendResult.OUTCOME_UNKNOWN
        val sent=connection.commitText(text,1)
        val expectedText=doc.substring(0,a)+text+doc.substring(b)
        val caret=selectionAfter?:expectedText.codePointCount(0,a+text.length)
        val selectionEnd=selectionEndAfter?:caret
        if(selectionAfter!=null){
            if(caret !in 0..expectedText.codePointCount(0,expectedText.length)||selectionEnd !in caret..expectedText.codePointCount(0,expectedText.length)||!alive()||!normalField()||!stillAuthorized())return ImeBackendResult.OUTCOME_UNKNOWN
            val offset=expectedText.offsetByCodePoints(0,caret)
            val endOffset=expectedText.offsetByCodePoints(0,selectionEnd)
            if(!connection.setSelection(offset,endOffset))return ImeBackendResult.OUTCOME_UNKNOWN
        }
        val after=readNow()
        return if(sent&&after!=null&&after.state.getString("document")==expectedText&&after.state.getJSONObject("selection").getInt("start")==caret&&after.state.getJSONObject("selection").getInt("end")==selectionEnd)ImeBackendResult.APPLIED else ImeBackendResult.OUTCOME_UNKNOWN
    }
    /** Mirror core `daily_double_space` (daily.rs:438): before the collapsed English
     * caret, exactly one trailing space; stripping it leaves a stem whose last char is
     * alphabetic and whose last whitespace-delimited token contains none of `. : / @ \`.
     * Chinese text ("。") never reaches here because its shape fails isEnglishDoubleSpaceWrite. */
    private fun englishDoubleSpaceContentQualifies(write: ImeBackendWrite): Boolean {
        val snap = readNow() ?: return false
        if (backendState(snap.state) != write.expected) return false
        val doc = snap.state.getString("document")
        val caret = write.expected.end.toInt()
        if (caret < 1 || caret > doc.codePointCount(0, doc.length)) return false
        val before = doc.substring(0, doc.offsetByCodePoints(0, caret))
        if (!before.endsWith(" ")) return false
        val stem = before.dropLast(1)
        if (stem.isEmpty() || !Character.isAlphabetic(stem.codePointBefore(stem.length))) return false
        val token = stem.takeLastWhile { !it.isWhitespace() && it != '\u0085' }
        if (token.isEmpty()) return false
        if (token.any { it in charArrayOf('.', ':', '/', '@', '\\') }) return false
        return true
    }
    override fun legacyBackspace(): CompletableFuture<Unit> = legacyBackspace { true }
    override fun legacyBackspace(valid: () -> Boolean): CompletableFuture<Unit> = onMain {
        if (alive() && normalField() && valid()) ImeOrdinaryBackspace.send(connection)
    }
    private fun backendState(state:JSONObject):ImeBackendState {val selection=state.getJSONObject("selection");return ImeBackendState(state.getString("editor"),state.getString("document_revision"),selection.getLong("start"),selection.getLong("end"),state.getString("field"),state.getBoolean("composing_region"),state.getBoolean("verified"))}
    private fun <T> onMain(action: () -> T): CompletableFuture<T> {
        val future = CompletableFuture<T>()
        if (!main.post { try { future.complete(action()) } catch (error: Exception) { future.completeExceptionally(error) } }) future.completeExceptionally(IllegalStateException("editor_closed"))
        return future
    }
}
