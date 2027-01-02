package com.openless.app

import org.json.JSONObject
import org.json.JSONArray
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/** UI-independent integration model. NativeWrite never leaves this model/real editor port. */
data class ImeLiveSnapshot(val state: JSONObject, val before: String, val after: String) {
    // Ports publish a new immutable snapshot on editor changes. Cache only the
    // encoding, never the authority to write or the result of a fresh capture.
    val wireState: String by lazy(LazyThreadSafetyMode.PUBLICATION) { state.toString() }
}
data class ImeLiveReceipt(val outcome: String, val snapshot: ImeLiveSnapshot?, val replaced: String)
data class ImeLiveRow(
    val id: String,
    val text: String,
    val revision: String,
    val handwriting: Boolean = false,
    /** Native `consume_end` for pinyin rows; -1 when the row has no consumption claim. */
    val consumeEnd: Int = -1,
)
data class ImeStudioState(val raw:String,val source:String,val target:String,val preview:String?,val status:String,val ink:List<List<Pair<Float,Float>>>,val aiSource:String="",val aiPreview:String="",val aiStatus:String="",val aiSelection:Boolean=false,val aiBusy:Boolean=false,val cursor:Int = -1)
interface ImeLivePort {
    fun previewTranslation(text: String): CompletableFuture<Boolean> = CompletableFuture.completedFuture(false)
    fun clearTranslation(): CompletableFuture<Unit> = CompletableFuture.completedFuture(Unit)
    fun finishTranslation(): CompletableFuture<Boolean> = CompletableFuture.completedFuture(false)
    fun capture(): CompletableFuture<ImeLiveSnapshot?>
    /** Advisory snapshot for draft edits only; actual writes always revalidate the editor. */
    fun captureDraft(): CompletableFuture<ImeLiveSnapshot?> = capture()
    fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt>
    fun legacyBackspace(): CompletableFuture<Unit>
    fun legacyBackspace(valid: () -> Boolean): CompletableFuture<Unit> =
        if (valid()) legacyBackspace() else CompletableFuture.completedFuture(Unit)
}
data class ImeDecodedPage(val whole: List<String>, val partial: Map<String, String>, val next: Int?)

/** Native full-pinyin queries bypass the Rime menu. Supply display boundaries only;
 * the actor, cursor, and candidate handles continue to use the unmodified draft. */
internal fun nativePinyinPreedit(draft: String): String? {
    val selected = draft.take(ImeChineseCandidateOrder.prefixEnd(draft))
    val spelling = draft.drop(selected.length)
    if (spelling.length !in 2..129 || spelling.any { it !in 'a'..'z' && it != '\'' }) return null
    return selected + spelling.split('\'').joinToString("'", transform = ::pinyinDisplaySegments)
}

/** Retire a confirmed commit from the local draft. A panel-owned private document
 *  has no host composition span, so it must never leave the typed pinyin behind. */
internal fun retireLocalDraft(raw: String, consumeEnd: Int, localDocument: Boolean): String {
    if (localDocument) return ""
    val count = consumeEnd.coerceAtMost(raw.codePointCount(0, raw.length))
    return raw.substring(raw.offsetByCodePoints(0, count))
}

interface ImeLiveDecoder {
    fun nextOffset(raw: String): Int? = null
    fun decodePage(raw: String, offset: Int, single: Boolean): CompletableFuture<ImeDecodedPage> =
        (if (single) decodePrefix(raw) else decodeVariant(raw)).thenApply { ImeDecodedPage(it, emptyMap(), null) }
    fun formattedSpelling(draft: String): String? = null
    val fullPinyinRecall: Boolean get() = false
    fun partialChoices(raw: String): Map<String, String> = emptyMap()
    fun supersedeSpelling() {}
    fun decode(raw: String): CompletableFuture<List<String>>
    fun wholeChoices(raw: String, rows: List<String>): Set<String> = rows.toSet()
    fun rankSaved(raw: String, rows: List<String>): List<String> = rows
    fun decodeCorrection(raw: String): CompletableFuture<List<String>> = decodeVariant(raw)
    fun decodeVariant(raw: String): CompletableFuture<List<String>> = decode(raw)
    fun decodePrefix(raw: String): CompletableFuture<List<String>> = decode(raw)
    fun decodeGlide(raw: String): CompletableFuture<List<String>> = decode(raw)
    /** Exact-code local nine-key dictionary words (Han). Empty by default;
     *  the production Rime decoder supplies the bundled pinyin9 index. */
    fun localT9Words(digits: String): List<String> = emptyList()
    /** Enabled installed-pack hit. It carries no actor write authority. */
    fun localTerm(raw: String): String? = null
    fun nativeFuzzyVariants(raw: String): List<String> = emptyList()
    val predictionsEnabled: Boolean get() = true
    fun recordPair(previous: String, word: String) {}
    fun personalNext(before: String): List<Pair<String, Double>> = emptyList()
    fun predict(before: String): CompletableFuture<List<String>> = CompletableFuture.completedFuture(emptyList())
    /** Latest committed editor text. Fed from snapshots the session already verified. */
    fun updateContext(context: String) {}
    /** Re-ranks one existing page against committed context. Must never add or drop rows. */
    fun rankContext(context: String, rows: List<String>): List<String> = rows
}
/** Session barrier, independent of renderer lifetime. Never wait for the UI thread. */
class ImeWriterOwner {
    private var closing = 0
    private var inFlight = 0
    private var unknown = false
    val blocked: Boolean @Synchronized get() = closing > 0 || inFlight > 0 || unknown
    // Only the active actor's FIFO may accept keys behind its own write.
    // All other writers must continue to use the full blocked barrier.
    @Synchronized fun canQueueTyping() = closing == 0 && !unknown
    @Synchronized fun quarantine() { unknown = true }
    @Synchronized fun newEditor() { if (closing == 0 && inFlight == 0) unknown = false }
    @Synchronized fun beginWrite() { inFlight++ }
    @Synchronized fun endWrite() { inFlight-- }
    fun retire(session: ImeLiveSession): CompletableFuture<Unit> {
        synchronized(this) { closing++ }
        return session.close().whenComplete { _, error -> synchronized(this) {
            if (error != null || session.blocked) unknown = true
            closing--
        } }
    }
}
class ImeLiveSession(
    private val native: (String, String, String) -> String,
    private val port: ImeLivePort,
    private val decoder: ImeLiveDecoder,
    render: (String, List<ImeLiveRow>, String) -> Unit,
    private val exited: () -> Unit,
    private val learning: Boolean = false,
    private val calibration: Boolean = false,
    private val english: Boolean = false,
    private val proConfig: String = "{}",
    private val rank32Enabled: Boolean = false,
    studio: (ImeStudioState)->Unit = {},
    private val scriptChanged: (Boolean)->Unit = {},
    private val cloudTranslate: ((String,String)->String)? = null,
    private val cloudAi: ((String,String)->String)? = null,
    private val clipboardHistory: ()->JSONArray = {JSONArray()},
    private val writerOwner: ImeWriterOwner = ImeWriterOwner(),
    private val preserveDraft: (String,String) -> Unit = { _,_ -> },
    private val recognizeHandwriting: ((List<List<Pair<Float,Float>>>) -> List<Pair<String,Float>>)? = null,
    private val hostScene: String? = null,
    // Cursor context and next-word prediction are personal: password fields, hosts that
    // opted out of personalized learning and sensitive packages never supply them. The
    // service also refuses to start this session for those fields; this is the in-session
    // guard so a stale session can never leak surrounding text into prediction.
    private val contextEnabled: Boolean = false,
    private val requireNativeFullPinyin: Boolean = true,
    // A panel-owned private document has no host composition to leave behind.
    // Its applied commits always retire the local draft so the strip can send.
    private val localDocument: Boolean = false,
) {
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "OpenLessImeLive").apply { isDaemon = true } }
    private val closed = AtomicBoolean(false)
    private val drained = CompletableFuture<Unit>()
    private fun quarantine() { blocked = true; writerOwner.quarantine() }
    private val epoch = AtomicLong(0) // candidate-request sequence, not a write revocation
    // Secondary queries run inline on the Rime completion thread. Without a
    // common admission lock, an old continuation can pass its epoch check,
    // pause, then overwrite the newer actor job in the decoder's single slot.
    private val decodeAdmission = Any()
    private fun decodeCurrent(event: Long, submit: () -> CompletableFuture<List<String>>) =
        synchronized(decodeAdmission) {
            if (closed.get() || event != epoch.get()) CompletableFuture.completedFuture(emptyList<String>())
            else submit()
        }
    private val focus = AtomicLong(0) // native editor/cursor revocation only
    private val pending = AtomicLong(0)
    @Volatile var blocked: Boolean = false; private set
    @Volatile private var handle = ""
    @Volatile private var raw = ""
    /** Current tool-source draft text (panel-switch preservation only). */
    internal val toolDraftText: String get() = raw
    /** Panel-switch restore guard: only a live, unblocked session may accept
     *  a draft preserved across a computer-strip switch. Production-called
     *  from ImeTypingPanel.showToolEditor; not a test hook. */
    internal fun acceptsPreservedToolSource(): Boolean = !closed.get() && !blocked
    @Volatile var draftCursor = -1; private set
    @Volatile private var lastSpaceAt = 0L
    @Volatile var doubleSpaceEnabled = false
    var autoSpaceLetters = false
    var autoSpaceDigits = false
    fun configureUx(doubleSpace: Boolean, letters: Boolean, digits: Boolean) {
        doubleSpaceEnabled=doubleSpace;autoSpaceLetters=letters;autoSpaceDigits=digits
        enqueue { command(JSONObject().put("command","configure_ux").put("auto_space_letters",letters).put("auto_space_digits",digits),paint=false) }
    }
    private data class RenderState(val draft:String, val rows:List<ImeLiveRow>, val hint:String, val candidateEvent: Long? = null, val formatted: String? = null)
    internal val presentedSpelling: String? get() = rendered.formatted
    @Volatile private var rendered = RenderState("", emptyList(), "事务输入就绪")
    @Volatile private var renderedStudio: ImeStudioState? = null
    private val rendererLock=Any()
    @Volatile var presentationSequence = 0L; private set
    private val renderSink = render
    private val studioSink = studio
    internal fun toolPinyinTail(draft: String): String =
        if (!toolEditor || english || t9Enabled) "" else draft.takeLastWhile { it in 'a'..'z' || it == '\'' }

    private fun render(draft: String, rows: List<ImeLiveRow>, hint: String, candidateEvent: Long? = null) {
        synchronized(rendererLock) {
            if (candidateEvent != null && candidateEvent != epoch.get()) return
            val formatted = if (draft.isEmpty()) null else t9Spelling(draft, rows)
                ?: if (toolEditor) toolPinyinTail(draft).takeIf { it.isNotEmpty() }?.let { tail ->
                    decoder.formattedSpelling(tail)?.takeIf { it.isNotBlank() } ?: nativePinyinPreedit(tail) ?: tail
                } else decoder.formattedSpelling(draft)?.takeUnless { it.isBlank() }
                ?: if (!english && !literalDraft && !toolEditor && !t9Enabled &&
                    initialPro.optString("scheme", "full") == "full") nativePinyinPreedit(draft) else null
            rendered=RenderState(draft,rows.toList(),hint,candidateEvent,formatted)
            presentationSequence++
            renderSink(draft,rows,hint)
        }
    }
    fun canPresent(sequence: Long): Boolean = presentationSequence == sequence &&
        rendered.candidateEvent.let { it == null || it == epoch.get() }
    private val studio: (ImeStudioState)->Unit = { state -> synchronized(rendererLock) { renderedStudio=state;studioSink(state) } }
    /** Renderer attachment is read-only, immediate, and also works for quarantined sessions. */
    fun repaint() = synchronized(rendererLock) {
        val snapshot=rendered
        renderSink(snapshot.draft,snapshot.rows,snapshot.hint)
        renderedStudio?.let(studioSink)
        Unit
    }
    /** Read-only bounded local export; ambiguous draft+selection is refused. */
    fun localCardSource(done:(String,ImeLiveSnapshot)->Unit) { if(blocked)return;enqueue {
        val snapshot=capture();val state=snapshot.state
        if(state.optString("field")!="normal"||!state.optBoolean("verified"))return@enqueue
        if(raw.isNotEmpty()&&knownDocumentRevision!=state.getString("document_revision"))return@enqueue
        val doc=state.getString("document");val range=state.getJSONObject("selection")
        val start=doc.offsetByCodePoints(0,range.getInt("start"));val end=doc.offsetByCodePoints(0,range.getInt("end"))
        val selected=doc.substring(start,end)
        if(raw.isNotEmpty()&&selected.isNotEmpty())return@enqueue
        val text=selected.ifEmpty{raw}
        if(text.isNotBlank()&&text.codePointCount(0,text.length)<=1024)done(text,snapshot)
    } }
    fun setDraftCursor(position: Int) {
        if (blocked) return
        val event = invalidate()
        enqueue {
            lastSpaceAt=0
            val snapshot=capture()
            if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";samples.clear();draftCursor=-1;refresh(snapshot)}
            else draftCursor=position.coerceIn(0,raw.codePointCount(0,raw.length))
            render(raw,lastRows,"草稿光标已移动")
            query(event,false)
        }
    }
    private fun editDraft(snapshot: ImeLiveSnapshot, text: String, event: Long, delete: Boolean = false) {
        val count = raw.codePointCount(0,raw.length)
        val pos = if(draftCursor < 0) count else draftCursor.coerceIn(0,count)
        val remove = if(delete && pos > 0) 1 else 0
        refresh(snapshot, paint = false)
        draftCursor = if(pos == count) -1 else pos-remove+text.codePointCount(0,text.length)
        command(JSONObject().put("command","edit_composition").put("position",pos).put("delete_before",remove).put("text",text), candidateEvent = event)
    }
    private fun formulaDraft(value: String) = value.any { it in '0'..'9' } && value.all { it == '=' || it in ImeCalculation.SYMBOLS }
    // Local nine-key dictionary fallback via the decoder (exact code, then
    // longest matching prefix). Used only when the host/Rime lanes return no
    // Han for an ordinary (non-literal) digit draft, so a digit string never
    // replaces Chinese candidates. Actively-literal digits bypass this entirely.
    private fun localT9Han(source: String): List<String> {
        val digits = source.replace("'", "")
        if (digits.isEmpty() || digits.any { it !in '0'..'9' }) return emptyList()
        // Pure-Han only (see ImeLocalChineseSession): any() let mixed rows
        // through as T9 fallback candidates ahead of / instead of pure Han.
        fun han(code: String) = runCatching { decoder.localT9Words(code) }.getOrDefault(emptyList())
            .filter { ImeChineseCandidateOrder.isChineseCandidate(it) }
        val exact = han(digits)
        if (exact.isNotEmpty()) return exact
        for (end in digits.length - 1 downTo 2) {
            val code = digits.take(end)
            if (code.any { it !in '2'..'9' }) continue
            val prefix = han(code)
            if (prefix.isNotEmpty()) return prefix
        }
        return emptyList()
    }
    private fun adoptLocalT9Row(row: ImeLiveRow, current: ImeLiveSnapshot, event: Long): Boolean {
        if (!row.id.startsWith("t9local:") || row !in lastRows || row.revision != revision) return false
        segments = emptyMap(); candidatePage = null; samples.clear(); draftCursor = -1
        raw = row.text; literalDraft = true; lastRows = emptyList()
        refresh(current, paint = false)
        commitConverted(current, event)
        return true
    }
    // Optional wire extensions must be advertised before use. PR #1544's v1
    // command enum denies unknown fields; probing via dispatch would revoke the actor.
    private var androidFullProtocol = false
    private var nativePinyinReady = false
    private var request = 0L
    private var scope = JSONObject()
    private var previousWord = ""
    private var predictionRequest = 0L
    private var revision = "0"
    private var t9Rows: List<ImeLiveRow> = emptyList()
    private var t9Source = ""
    @Volatile private var readings = "" to emptyMap<String, String>()
    fun t9Spelling(source: String, rows: List<ImeLiveRow>): String? {
        val (input, byWord) = readings
        if (!t9Enabled || source != input) return null
        return rows.firstNotNullOfOrNull { byWord[it.text] }
    }
    // Ordinary nine-key digits (optionally split by 分词) are a code, not
    // output. Literal digits from the numeric pad / hold-swipe keep
    // literalDraft=true and remain committable as digits.
    private fun isT9CodeDigits(value: String): Boolean =
        value.isNotEmpty() && value.all { it in '0'..'9' || it == '\'' } && value.any { it in '0'..'9' }
    private fun t9DigitDraft(): Boolean = t9Enabled && !literalDraft && isT9CodeDigits(raw)
    private fun t9HanRow(): ImeLiveRow? {
        if (!t9DigitDraft()) return null
        return lastRows.firstOrNull { it.id.startsWith("t9local:") }
            ?: lastRows.firstOrNull {
                it.id != "0" && !it.id.startsWith("t9:") && it.revision == revision && it.text.any(::isPinyinHan)
            }
    }
    /** Drop a nine-key digit draft that has no selected Han candidate; never
     *  write the raw digit string to the host editor. */
    private fun discardT9DigitDraft() {
        raw = ""; ink = emptyList(); literalDraft = false; samples.clear(); draftCursor = -1
        lastRows = emptyList(); t9Rows = emptyList(); t9Source = ""; readings = "" to emptyMap()
        command(JSONObject().put("command", "cancel"))
        refresh(capture())
        render(raw, lastRows, "")
        paintStudio()
    }
    /** Finish a nine-key draft through its first Han candidate (native or local
     *  fallback), keeping candidate 0 (raw digits) out of lock_and_commit. */
    private fun commitT9HanRow(row: ImeLiveRow, focused: Long): Boolean {
        if (row.id.startsWith("t9local:")) {
            val current = capture()
            if (focused != focus.get() || closed.get()) return false
            segments = emptyMap(); candidatePage = null; samples.clear(); draftCursor = -1
            raw = row.text; literalDraft = true; lastRows = emptyList()
            refresh(current, paint = false)
            commitConverted(current, focused)
            return !blocked && raw.isEmpty() && focused == focus.get()
        }
        pushState(capture())
        val response = command(JSONObject().put("command", "lock_and_commit").put("revision", row.revision)
            .put("candidate", row.id).put("learning", JSONObject.NULL), tolerate = true)
        if (events(response).any { it.optString("event") == "rejected" }) {
            render(raw, lastRows, "候选已更新，请重新选择")
            return false
        }
        drain(focused)
        return !blocked && raw.isEmpty() && focused == focus.get()
    }
    private val initialPro = runCatching { JSONObject(proConfig) }.getOrElse { JSONObject() }
    private var traditional = initialPro.optBoolean("traditional",false)
    val glideEnabled: Boolean get() = !t9Enabled && (english || initialPro.optString("scheme", "full") == "full")
    val t9Enabled: Boolean get() = !english && !initialPro.optString("scheme").startsWith("wubi") && initialPro.optBoolean("t9",false)
    val clipboardEnabled: Boolean get() = initialPro.optBoolean("clipboard",false)
    val aiEnabled:Boolean get()=initialPro.optBoolean("ai_panel",false)
    private val aiGeneration=AtomicLong(0)
    private var aiTicket=""
    private var aiSource=""
    private var aiPreview=""
    private var aiStatus=""
    private var aiSelection=false
    private var aiBusy=false
    private var aiExpiry:java.util.concurrent.ScheduledFuture<*>?=null
    private fun resetAi(){aiExpiry?.cancel(false);aiExpiry=null;aiGeneration.incrementAndGet();aiTicket="";aiSource="";aiPreview="";aiStatus="";aiSelection=false;aiBusy=false}
    fun cancelAi(){enqueue{resetAi();command(JSONObject().put("command","cancel_ai"),paint=false,tolerate=true);paintStudio()}}
    fun sendToolPolish() = requestAi("polish", send = true)
    fun generateAi(operation:String) = requestAi(operation, send = false)
    private fun requestAi(operation:String, send:Boolean){if(blocked||!aiEnabled||operation !in listOf("ask","polish","expand","outline"))return;enqueue{
        if(aiBusy)return@enqueue
        // Retire pre-AI decoder publications before reserving the provider claim's
        // request number. A late publish_pro must not overtake that async claim.
        // This is candidate cancellation only: focus/write grants remain unchanged.
        epoch.incrementAndGet()
        refresh(capture());val generation=aiGeneration.get();val focused=focus.get()
        val result=command(JSONObject().put("command","plan_ai").put("scope",scope).put("operation",operation),paint=false,tolerate=true)
        val queued=events(result).firstOrNull{it.optString("event")=="ai_queued"}
        if(queued==null){aiStatus="请选择文字或先输入草稿（最多1024字）";paintStudio();return@enqueue}
        val ticket=queued.getString("ticket");aiExpiry=translationTimer.schedule({enqueue{if(generation==aiGeneration.get()){resetAi();aiStatus="预览已过期；原文保留";command(JSONObject().put("command","cancel_ai"),paint=false,tolerate=true);paintStudio()}}},60,TimeUnit.SECONDS);aiSource=queued.getString("source");aiSelection=queued.getBoolean("selection");aiBusy=true;aiStatus="生成中；不会自动写入";paintStudio()
        val frame=JSONObject().put("version",1).put("request",(++request).toString()).put("command",JSONObject().put("command","claim_ai").put("ticket",ticket)).toString()
        CompletableFuture.supplyAsync {
            val reply = JSONObject(cloudAi?.invoke(handle, frame) ?: error("provider_unavailable"))
            (reply.opt("value") as? String)?.takeIf { reply.optBoolean("ok") && it.isNotBlank() }
        }.whenComplete{value,error->enqueue{
            if(generation!=aiGeneration.get()||focused!=focus.get())return@enqueue
            aiBusy=false;pushState(capture())
            val response=command(JSONObject().put("command","publish_ai").put("ticket",ticket).put("text",if(error==null&&value!=null)value else JSONObject.NULL),paint=false,tolerate=true)
            if(events(response).any{it.optString("event")=="ai_preview"}&&value!=null&&error==null){aiTicket=ticket;aiPreview=value;aiStatus="仅预览（含生成60秒有效）；插入保留选区原文，替换覆盖选区"}else{aiExpiry?.cancel(false);aiExpiry=null;aiTicket="";aiPreview="";aiStatus="生成失败或已过期；原文保留"};paintStudio()
            if (send && aiTicket == ticket && aiPreview.isNotEmpty()) applyAi(false)
        }}
    }}
    fun applyAi(replace:Boolean){if(blocked||!aiEnabled)return;enqueue{
        if(aiTicket.isEmpty()||aiPreview.isEmpty()||replace&&!aiSelection)return@enqueue
        pushState(capture());val ticket=aiTicket;val approvedText=aiPreview;aiExpiry?.cancel(false);aiExpiry=null;aiTicket="";aiPreview=""
        val response=command(JSONObject().put("command","apply_ai").put("ticket",ticket).put("action",if(replace)"replace" else "insert"),paint=false,tolerate=true)
        aiStatus=if(events(response).any{it.optString("event")=="rejected"})"结果已过期，未写入" else "已请求一次事务写入";drain(focus.get(), toolResult = approvedText);paintStudio()
    }}
    @Volatile private var translationMode=initialPro.optBoolean("translation",false)
    val translationEnabled:Boolean get()=translationMode
    /** Exit semantics immediately; queued input retains order, draft is exported, never
     * silently committed to an editor whose capabilities may have changed. */
    fun leaveTool(temporary: Boolean) {
        translationMode=false
        cancelTranslation()
        cancelAi()
        if(temporary) enqueue { safeExit("已退出工具并恢复基础输入") }
    }
    private fun safeExit(reason:String) {
        if(blocked) { render(raw,emptyList(),"写入结果未知，请重新聚焦；不会自动重试"); return }
        val draft=raw
        // A late capture can fail after the service retired this session. Only
        // the caller that won close may export a draft or announce an exit.
        closeIfOpen()?.whenComplete { _,error ->
            if(error==null && !blocked) { preserveDraft(draft,reason); exited() }
            else render(draft,emptyList(),"清理未确认，请重新聚焦")
        }
    }
    @Volatile private var handwritingAllowed:Boolean = initialPro.optBoolean("handwriting",false)
    val handwritingEnabled:Boolean get()=handwritingAllowed
    /** The selected 26-key overlay-handwriting gesture is explicit opt-in for
     * local ink; keep it available even if the session was created before the
     * preference was persisted (or with the experimental toggle off). */
    fun allowHandwriting() { if (!handwritingAllowed) handwritingAllowed = true }
    private val translationTimer=Executors.newSingleThreadScheduledExecutor { r->Thread(r,"ImeTranslationTimer").apply{isDaemon=true} }
    private var translationJob:java.util.concurrent.ScheduledFuture<*>?=null
    private val translationGeneration=AtomicLong(0)
    @Volatile private var translating=false
    @Volatile private var translationPaused=false
    @Volatile private var translationTicket=""
    @Volatile private var translationPreview:String?=null
    private var translationStatus=""
    private var sourceLanguage="zh"
    private var targetLanguage="en"
    private var ink:List<List<Pair<Float,Float>> > = emptyList()
    private var committedInk:List<List<Pair<Float,Float>> > = emptyList()
    private fun paintStudio(){studio(ImeStudioState(raw,sourceLanguage,targetLanguage,translationPreview,translationStatus,ink,aiSource,aiPreview,aiStatus,aiSelection,aiBusy,draftCursor))}
    /** Explicit extension editor edits are drafts, never host writes. */
    fun editToolSource(text: String) {
        if (blocked || text.codePointCount(0, text.length) > 1024) return
        val event = invalidate()
        enqueue {
            sendTranslationWhenReady=false; resetAi()
            raw = text; literalDraft = true; draftCursor = -1; samples.clear()
            refresh(capture()); query(event); paintStudio()
        }
    }
    val editingToolDraft = initialPro.optBoolean("tool_editor", false)
    private val toolEditor get() = editingToolDraft
    fun adoptTranslationSource(){if(blocked)return;val event=invalidate();enqueue{val row=lastRows.firstOrNull{!it.id.contains(":")&&it.id!="prediction"&&it.id!="glide"}?:return@enqueue;if(row.revision!=revision)return@enqueue;raw=row.text;literalDraft=true;refresh(capture());query(event)}}
    private var sendTranslationWhenReady = false
    fun sendToolTranslation() {
        if (blocked || !translationEnabled) return
        enqueue {
            if (translationPreview != null) { commitTranslation(); return@enqueue }
            sendTranslationWhenReady = true
            refresh(capture()); queueTranslation()
        }
    }
    fun previewToolTranslation() { if(!blocked && translationEnabled) enqueue { refresh(capture()); queueTranslation() } }
    private var targetInitialized = false
    fun selectTranslationTarget(code: String, initial: Boolean = false) {
        if (blocked || code !in listOf("zh", "en", "ja", "ko")) return
        enqueue {
            // The settings lookup may finish after a tap or a renderer reattach.
            if (initial && (targetInitialized || raw.isNotEmpty())) return@enqueue
            targetInitialized = true
            if (code == targetLanguage) { paintStudio(); return@enqueue }
            targetLanguage = code
            sendTranslationWhenReady = false
            // Restoring a preference on an empty panel is presentation only.
            // Startup already validated the port; edits and sends still revalidate it.
            if (initial && toolEditor && raw.isEmpty()) { paintStudio(); return@enqueue }
            refresh(capture()); queueTranslation()
        }
    }
    fun cycleTranslationLanguage(source:Boolean){if(blocked)return;enqueue{val values=listOf("zh","en","ja","ko");if(source)sourceLanguage=values[(values.indexOf(sourceLanguage)+1)%4]else targetLanguage=values[(values.indexOf(targetLanguage)+1)%4];queueTranslation()}}
    fun cancelTranslation(){sendTranslationWhenReady=false;port.clearTranslation();translationPaused=true;translationGeneration.incrementAndGet();translationJob?.cancel(false);translationPreview=null;translationTicket="";translationStatus="已取消，原文保留";paintStudio();enqueue{command(JSONObject().put("command","cancel_translation"),paint=false)}}
    fun commitTranslation(){if(blocked)return;enqueue{if(translationPreview==null)return@enqueue;if(toolEditor){ val preview=translationPreview ?: return@enqueue; val snapshot=capture(); if(snapshot.state.getString("document_revision")!=knownDocumentRevision){translationPreview=null;translationTicket="";translationStatus="输入框已变化，未发送";paintStudio();return@enqueue}; if(port.previewTranslation(preview).get(800,TimeUnit.MILLISECONDS) && port.finishTranslation().get(800,TimeUnit.MILLISECONDS)){raw="";lastRows=emptyList();translationPreview=null;translationTicket="";translationStatus="已发送";invalidate();translationGeneration.incrementAndGet();translationJob?.cancel(false);refresh(capture());render(raw,lastRows,"");paintStudio()}else{translationStatus="输入框已变化，未发送";paintStudio()};return@enqueue };pushState(capture());val result=command(JSONObject().put("command","commit_translation").put("ticket",translationTicket),tolerate=true);if(events(result).none{it.optString("event")=="rejected"})drain(focus.get())}}
    private val inkGeneration = AtomicLong(0)
    fun recognizeInk(value:List<List<Pair<Float,Float>>>){if(blocked||!handwritingEnabled||value.size>32||value.any{it.size>256}||value.sumOf{it.size}>4096)return;val copied=TimedInk(value.map{it.toList()}, (value as? TimedInk)?.breaks.orEmpty());val generation=inkGeneration.incrementAndGet();invalidate();enqueue{
        if(generation!=inkGeneration.get())return@enqueue
        val snapshot=capture();if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";ink=emptyList()}
        refresh(snapshot)
        if(copied.isEmpty()){command(JSONObject().put("command","clear_handwriting"));ink=emptyList();paintStudio();return@enqueue}
        val strokes=JSONArray();copied.forEach{s->val points=JSONArray();s.take(256).forEach{points.put(JSONObject().put("x",it.first).put("y",it.second))};strokes.put(points)}
        val recognizer = recognizeHandwriting
        // Load/compute before reserving the native five-second ticket. All recognition
        // stays on this bounded session worker and never sends ink off-device.
        val candidates = if (recognizer != null) try { recognizer(copied) } catch (error: Exception) {
            render(raw,lastRows,"手写字库加载或识别失败：${error.message ?: error.javaClass.simpleName}，请重新安装应用后重试")
            return@enqueue
        } else null
        if(generation!=inkGeneration.get() || closed.get())return@enqueue
        var result=command(JSONObject().put("command","recognize_handwriting").put("scope",scope).put("ink",JSONObject().put("strokes",strokes)).put("external",recognizer != null),tolerate=true)
        if (candidates != null) {
            val planned = events(result).firstOrNull { it.optString("event") == "handwriting_planned" } ?: return@enqueue
            val rows = JSONArray(); candidates.take(8).forEach { rows.put(JSONObject().put("text", it.first).put("confidence", it.second)) }
            result = command(JSONObject().put("command", "publish_handwriting").put("ticket", planned.getString("ticket")).put("candidates", rows), tolerate=true)
        }
        if(events(result).none{it.optString("event")=="rejected"}) {
            ink=copied
            if (candidates?.isEmpty() == true) render(raw,lastRows,"未识别到汉字，请清空后按笔顺重写一个字")
        }
        paintStudio()
    }}
    private fun queueTranslation(){
        if(toolEditor && raw.isNotEmpty()) sourceLanguage=when {
            raw.any { it in '\u3040'..'\u30ff' } -> "ja"
            raw.any { it in '\uac00'..'\ud7af' } -> "ko"
            raw.any { it in '\u3400'..'\u9fff' } -> "zh"
            else -> "en"
        }
        translationPaused=false
        if(translationEnabled)command(JSONObject().put("command","cancel_translation"),paint=false,tolerate=true)
        translationJob?.cancel(false);val generation=translationGeneration.incrementAndGet();translationPreview=null;translationTicket=""
        if(!translationEnabled||raw.isEmpty()||formulaDraft(raw)||raw.codePointCount(0,raw.length)>1024||sourceLanguage==targetLanguage){translationStatus=if(sourceLanguage==targetLanguage)"请选择不同语言" else "";paintStudio();return}
        val plan=command(JSONObject().put("command","plan_translation").put("scope",scope).put("source",sourceLanguage).put("target",targetLanguage),paint=false,tolerate=true)
        val event=events(plan).firstOrNull{it.optString("event")=="translation_queued"}?:return
        val ticket=event.getString("ticket");val source=raw;val focused=focus.get();translationStatus="等待翻译（350ms防抖）";paintStudio()
        translationJob=translationTimer.schedule({enqueue{
            if(generation!=translationGeneration.get()||source!=raw||focused!=focus.get()||translating)return@enqueue
            pushState(capture());val frame=JSONObject().put("version",1).put("request",(++request).toString()).put("command",JSONObject().put("command","claim_translation").put("ticket",ticket)).toString()
            translating=true;translationStatus="翻译中";paintStudio()
            CompletableFuture.supplyAsync{
                if(initialPro.optBoolean("translation_cloud",false)){
                    val result=JSONObject(cloudTranslate?.invoke(handle,frame)?:error("provider_unavailable"));if(result.optBoolean("ok"))result.optString("value").takeIf{it.isNotEmpty()}else null
                }else{val result=JSONObject(native("translate_local",handle,frame));if(result.optBoolean("ok")&&!result.isNull("text"))result.getString("text")else null}
            }.whenComplete{value,error->translating=false;enqueue{
                if(generation!=translationGeneration.get()||source!=raw||focused!=focus.get()){if(raw.isNotEmpty()&&!translationPaused)queueTranslation();return@enqueue}
                pushState(capture())
                val result=command(JSONObject().put("command","publish_translation").put("ticket",ticket).put("text",if(error==null&&value!=null)value else JSONObject.NULL),tolerate=true,paint=false)
                if(events(result).any{it.optString("event")=="translation_preview"}){translationTicket=ticket;translationPreview=value;if(toolEditor && value!=null) port.previewTranslation(value).get(800,TimeUnit.MILLISECONDS);translationStatus=if(value==null)"翻译不可用，原文保留" else "译文仅预览，点击上屏"}else{translationStatus="译文已过期，原文保留"};paintStudio()
                if (sendTranslationWhenReady) {
                    sendTranslationWhenReady=false
                    if (translationPreview != null) commitTranslation()
                }
            }}
        }},event.getLong("delay_ms")+30,TimeUnit.MILLISECONDS)
    }
    private var semicolonMode = false
    private var literalDraft = false
    private var committedLiteral = false
    private var clearFieldWriting = false
    private var clearFieldRestoring = false
    private var clearDraftCursor=-1
    private var clearDraftLiteral=false
    /** The Service supplies evidence read synchronously at physical DOWN, not after worker delay. */
    fun acquireClearGesture(downSnapshot: ImeLiveSnapshot): () -> Unit {
        val owner = focus.get()
        val used = AtomicBoolean(false)
        val original = TouchDeleteLease(owner,downSnapshot.state.toString(),downSnapshot.before,downSnapshot.after)
        val draft = raw
        return {
            if (used.compareAndSet(false, true)) enqueue {
                if (blocked || owner != focus.get() || draft != raw) return@enqueue
                val snapshot = capture()
                if (original != TouchDeleteLease(owner, snapshot.state.toString(), snapshot.before, snapshot.after)) {
                    render(raw, lastRows, "清空已取消：编辑状态变化")
                    return@enqueue
                }
                // Run inline on the same worker: no gap for an unrelated action to mutate state.
                executeClearField(false, invalidate(), snapshot)
            }
        }
    }
    fun clearField(restore: Boolean = false) {
        val event=invalidate()
        enqueue { executeClearField(restore, event) }
    }
    private fun executeClearField(restore: Boolean, event: Long, leasedSnapshot: ImeLiveSnapshot? = null) {
            if (blocked) return
            if (toolEditor && raw.isEmpty() && !restore) return
            if (!restore) refresh(leasedSnapshot ?: capture()) else pushState(capture())
            val hadDraft=raw.isNotEmpty()
            if(hadDraft&&!restore){clearDraftCursor=draftCursor;clearDraftLiteral=literalDraft}
            val result=command(JSONObject().put("command",if(restore)"restore_clear_field" else "clear_field"),tolerate=true,paint=false)
            if(events(result).any{it.optString("event")=="rejected"}){render(raw,emptyList(),"清空/恢复凭据不可用");return}
            if(restore&&raw.isNotEmpty()){draftCursor=clearDraftCursor;literalDraft=clearDraftLiteral;query(event,false);paintStudio();return}
            if(hadDraft && !restore){raw="";samples.clear();ink=emptyList();literalDraft=false;draftCursor=-1;lastRows=listOf(ImeLiveRow("clear_recall","撤销清空草稿（15秒）",revision));render(raw,lastRows,"已清除拼音草稿，未修改宿主");paintStudio();return}
            clearFieldWriting=true;clearFieldRestoring=restore
            try { drain(focus.get()) } finally { clearFieldWriting=false;clearFieldRestoring=false }
    }
    private var undoArmed = false
    private var deleteGestureActive = false
    private var deleteGestureWriting = false
    private var deleteGestureEnded = false
    private data class TouchDeleteLease(val focus: Long, val state: String, val before: String, val after: String)
    private var touchDeleteLease: TouchDeleteLease? = null
    private var touchSteps = 0
    private var touchInvalid = false
    private fun ImeLiveSnapshot.lease(owner: Long) = TouchDeleteLease(owner, state.toString(), before, after)

    /** Absolute character count from DOWN. Only an acknowledged write can advance the lease. */
    fun previewDeleteGesture(steps: Int, finished: Boolean, cancel: Boolean) {
        if (toolEditor) return
        val owner = focus.get()
        invalidate() // Revoke decoder predictions for the pre-swipe document.
        enqueue {
            try {
                if (touchInvalid) return@enqueue
                touchInvalid = true // fail closed until UP on a stale anchor or rejected write
                if (blocked || raw.isNotEmpty() || owner != focus.get()) return@enqueue
                val target = if (cancel) 0 else steps.coerceIn(0, 128)
                if (target == touchSteps) { touchInvalid = false; return@enqueue }
                val snapshot = capture()
                if (touchDeleteLease == null) {
                    refresh(snapshot, paint = false)
                    touchDeleteLease = snapshot.lease(owner)
                    deleteGestureActive = true
                } else {
                    if (!deleteGestureActive || touchDeleteLease != snapshot.lease(owner)) return@enqueue
                    pushState(snapshot)
                }
                val result = command(JSONObject().put("command", "delete_gesture").put("steps", target)
                    .put("words", false), tolerate = true, paint = false)
                if (events(result).any { it.optString("event") == "rejected" }) return@enqueue
                deleteGestureWriting = true
                try { drain(owner) } finally { deleteGestureWriting = false }
                if (blocked || !deleteGestureActive) return@enqueue
                touchSteps = target
                touchInvalid = false
                lastRows = emptyList()
                render(raw, lastRows, "")
            } finally {
                if (finished || cancel) {
                    touchDeleteLease = null
                    touchSteps = 0
                    touchInvalid = false
                    deleteGestureActive = false
                }
            }
        }
    }

    fun deleteGesture(steps: Int, finished: Boolean = false, recall: Boolean = false) {
        if (toolEditor) return
        if (blocked) return
        invalidate()
        enqueue {
            if (raw.isNotEmpty()) { render(raw,lastRows,"请先确认草稿再选删"); return@enqueue }
            if (recall && !deleteGestureActive) { render(raw,emptyList(),"恢复凭据已失效"); return@enqueue }
            if (!deleteGestureActive || (deleteGestureEnded && !recall)) { refresh(capture()); deleteGestureActive = true; deleteGestureEnded=false }
            else pushState(capture())
            val result = command(JSONObject().put("command","delete_gesture").put("steps",if(recall)0 else steps.coerceIn(0,128)).put("words",true),tolerate=true,paint=false)
            if (events(result).any { it.optString("event")=="rejected" }) { deleteGestureActive=false;render(raw,emptyList(),"选删锚点已失效");return@enqueue }
            deleteGestureWriting=true
            try { drain(focus.get()) } finally { deleteGestureWriting=false }
            deleteGestureEnded=finished
            if(!blocked && deleteGestureActive) { lastRows=listOf(ImeLiveRow("delete_recall","恢复选删",revision));render(raw,lastRows,if(finished)"选删已完成；新输入后恢复失效" else "左滑扩大 · 右拉恢复 · 下滑全恢复") }
        }
    }
    private var knownDocumentRevision = ""
    // One-shot (source, input epoch, text) suppression for a tail:pack row whose
    // click-time authorization genuinely failed (review102 gap 3). Read and
    // written only on the serial worker; cleared by a new source/epoch so
    // the row can reappear once the input actually changes.
    private var packSuppressed: Triple<String, Long, String>? = null
    // Republish advances the draft revision even when the user made no edit.
    private var fuzzySuppressed: Pair<String, Long>? = null
    @Volatile private var lastRows: List<ImeLiveRow> = emptyList()
        set(value) {
            // Native pages, segment choices and late decoder results merge here.
            // Keep the same row objects for taps and space confirmation.
            field = if (value.size > 1 && fullPinyinStrip(raw))
                orderedLiveRows(value) else value
        }
    // Snapshot cache for the candidate hot path. Every value here was already
    // produced by a capture this actor performed for another purpose; nothing in
    // this cache ever triggers a fresh editor read (a main-thread handoff) on the
    // key -> candidate -> paint path.
    @Volatile private var publishedState = ""
    @Volatile private var lastSnapshot: ImeLiveSnapshot? = null
    @Volatile private var contextWindow = ""
    private val samples = mutableListOf<Triple<String, Float, Float>>()
    private var sampleFocus = -1L
    // Candidate publication can advance native revision without an edit. Bind samples
    // to the input epoch, then bind the selected snapshot separately in choose().
    private var sampleEpoch = -1L
    private val layoutEpoch = AtomicLong()
    private var sampleLayout = -1L
    // Applied ACK invalidates the native snapshot. Refreshing just for calibration
    // would revoke smart undo. Consume at most one confirmed batch after the next
    // ordinary input establishes a verified snapshot on the same document.
    private data class ConfirmedTouch(val focus: Long, val edit: Long, val layout: Long,
        val document: String, val points: List<Triple<String, Float, Float>>)
    private var confirmedTouch: ConfirmedTouch? = null
    private fun learnConfirmed(batch: ConfirmedTouch?, edit: Long, snapshot: ImeLiveSnapshot) {
        if (batch == null || batch.edit + 1 != edit || batch.document != snapshot.state.getString("document_revision")) return
        enqueue {
            for (sample in batch.points) {
                if (closed.get() || blocked || batch.focus != focus.get() || edit != epoch.get() || batch.layout != layoutEpoch.get()) break
                val result = command(JSONObject().put("command", "calibrate_touch").put("scope", scope)
                    .put("intended_key", sample.first).put("point", JSONObject().put("x", sample.second).put("y", sample.third)), tolerate = true, paint = false)
                if (events(result).none { it.optString("event") == "touch_calibrated" }) break
            }
        }
    }
    fun invalidateTouchLayout() { layoutEpoch.incrementAndGet() }
    fun start(config: String, prepareAssets: () -> Unit = {}) = enqueue {
        prepareAssets()
        handle = call("create", config).getString("handle")
        val capabilities = runCatching { JSONObject(native("capabilities", handle, "")) }
            .getOrNull()?.takeIf { it.optBoolean("ok") }
        androidFullProtocol = capabilities?.optBoolean("android_full_pinyin_v1") == true
        nativePinyinReady = capabilities?.optJSONObject("rank")?.optBoolean("native_pinyin_ready") == true
        val snapshot = capture()
        pushState(snapshot)
        command(JSONObject().put("command", "enter_editor").put("editor", snapshot.state.getString("editor"))
            .put("field", "normal").put("allow_learning", learning).put("target", "verified"))
        // Recovery uses the editor's privacy policy. Finish it on the serial worker
        // before any context or configuration command can race the journal load.
        if (learning && !(JSONObject(config).opt("personal_dir") as? String).isNullOrBlank()) {
            try {
                call("prepare_personal", "")
            } catch (_: Exception) {
                blocked = true
                render(raw, emptyList(), "个人学习数据恢复失败，请重新聚焦或关闭学习")
                return@enqueue
            }
        }
        if (learning && !toolEditor && capabilities?.optInt("scene_policy_version") == 1 &&
            hostScene in listOf("chat", "search", "address")) {
            command(JSONObject().put("command", "configure_scene").put("scene", hostScene), paint = false)
        }
        refresh(snapshot)
        val pro=JSONObject(proConfig);semicolonMode=!english&&pro.optString("scheme") in listOf("microsoft","sogou","ziguang")
        pro.remove("tool_editor") // Kotlin renderer ownership flag, not part of native ProConfig.
        command(JSONObject().put("command","configure_pro").put("config",pro))
        command(JSONObject().put("command", "configure_rank32").put("enabled", rank32Enabled), tolerate = true, paint = false)
        command(JSONObject().put("command","configure_ux").put("auto_space_letters",autoSpaceLetters).put("auto_space_digits",autoSpaceDigits))
        predict()
    }
    // Only the unclaimed queue tail is mutable. Any other actor message seals it,
    // so backspace, selection, focus and write barriers retain their FIFO positions.
    private class Letters(val text: StringBuilder, var event: Long)
    private val admission = Any()
    private var tail: Letters? = null

    fun input(value: String, literalDecimal: Boolean = false) {
        if (blocked || value.isEmpty()) return
        val event = invalidate()
        decoder.supersedeSpelling()
        val singleLetter = value.singleOrNull()?.let { it in 'a'..'z' || it in 'A'..'Z' } == true
        if (singleLetter && !toolEditor && !translationEnabled && !calibration) {
            synchronized(admission) {
                val batch = tail
                // Coalesce an arbitrary fast burst into one queued edit/query instead of
                // splitting at 40 chars; the worker publishes only the latest spelling.
                if (batch != null && batch.event + 1 == event && batch.text.length < 4096) {
                    batch.text.append(value)
                    batch.event = event
                    return
                }
                val letters = Letters(StringBuilder(value), event)
                tail = letters
                submitActor({}) {
                    synchronized(admission) { if (tail === letters) tail = null }
                    applyInput(letters.text.toString(), false, letters.event)
                }
            }
        } else enqueue { applyInput(value, literalDecimal, event) }
    }

    private fun applyInput(value: String, literalDecimal: Boolean, event: Long) {
        val snapshot = captureDraft()
        if (knownDocumentRevision.isNotEmpty() && knownDocumentRevision != snapshot.state.getString("document_revision")) {
            raw = ""
            samples.clear()
        }
        if (toolEditor && raw.codePointCount(0, raw.length) + value.codePointCount(0, value.length) > 1024) return
        val dualSemicolon = (value == ";" || value == "；") && semicolonMode && !literalDraft &&
            raw.length % 2 == 1 && raw.all { it in 'a'..'z' || it == ';' }
        val text = if (dualSemicolon) ";" else if (value == "。" && formulaDraft(raw)) "." else value
        // The composing 分词 key emits an apostrophe. Treat it as a draft boundary,
        // not as punctuation that accepts the current top candidate (xi → 习).
        val separator = text == "'" && !english && !literalDraft && !literalDecimal &&
            raw.isNotEmpty() && ImePinyinRecall.isSpelling(raw) &&
            (raw.last().isLetter() || raw.endsWith("'"))
        if (separator && raw.endsWith("'")) { query(event); return }
        if (!toolEditor && !translationEnabled && !dualSemicolon && !separator && text.length == 1 &&
            text[0] in ",.。，:;?!？！：；()[]{}（）【】\"'" && !formulaDraft(raw + text)) {
            punctuationNow(text, literalDecimal = literalDecimal)
            return
        }
        if (raw.isEmpty()) literalDraft = false
        // An actively literal key (T9 hold/swipe-up digit, numeric-layer digit)
        // must never be re-expanded into Han by the host T9 plan. Mark the
        // draft literal so query() can keep pure digits pure; the 分词
        // separator is the explicit way back to pinyin in the same draft.
        if (literalDecimal) literalDraft = true
        if (text == "'") literalDraft = false
        val last = raw.lastOrNull() ?: snapshot.before.lastOrNull()
        val literal = if (!english && text == "。" && last != null && last in '0'..'9') "." else text
        ink = emptyList()
        lastSpaceAt = 0
        if (toolEditor) resetAi()
        val batch = confirmedTouch
        confirmedTouch = null
        editDraft(snapshot, literal, event)
        query(event)
        if (toolEditor) paintStudio()
        if (!toolEditor && !translationEnabled && literal.singleOrNull()?.lowercaseChar() in 'a'..'z') learnConfirmed(batch, event, snapshot)
    }
    fun backspace(valid: () -> Boolean = { true }, completed: () -> Unit = {}) {
        if (blocked) { completed();return }
        val event = invalidate()
        enqueue(skipped = completed) {
            try {
            if(!valid()) return@enqueue
            lastSpaceAt=0
            // Predictions own neither the draft nor smart undo. Fall through to editor DEL.
            if (raw.isEmpty() && lastRows.any { it.id == "prediction" }) {
                lastRows = emptyList()
                undoArmed = false
                render(raw, lastRows, "")
            }
            if (raw.isNotEmpty()) {
                ink=emptyList()
                samples.clear(); val snapshot=captureDraft()
                if (!valid()) return@enqueue
                if(knownDocumentRevision!=snapshot.state.getString("document_revision"))raw=""
                else { editDraft(snapshot,"",event,true); query(event); return@enqueue }
                draftCursor=-1; refresh(snapshot); query(event)
            } else if (toolEditor) {
                paintStudio() // Empty tool drafts never undo/delete the host, including after send.
            } else if (undoArmed) {
                val snapshot=capture()
                if (!valid()) return@enqueue
                pushState(snapshot)
                val response=command(JSONObject().put("command", "smart_backspace"),tolerate=true)
                if(events(response).any{it.optString("event")=="rejected"}){undoArmed=false;if(valid()) deleteNow(snapshot,valid);return@enqueue}
                drain(focus.get(),valid)
                if (!blocked) { undoArmed = false; query(event) }
            } else {
                // No draft/undo transaction owns this key. Let QQ/WeChat's
                // editor interpret DEL (atomic @mention spans are deliberately
                // not admitted as plain-text transaction evidence).
                port.legacyBackspace(valid).get(2, TimeUnit.SECONDS)
                port.capture().get(2, TimeUnit.SECONDS)?.let { refresh(it) }
            }
            } finally { completed() }
        }
    }
    // Local segment choices are edits, not host-write grants. Bind the tail to
    // the exact row and source; stale taps cannot adopt a different spelling.
    private data class Segment(val source: String, val tail: String, val remainingLock: String? = null,
                               val locked: Boolean = false)
    private var segments = emptyMap<ImeLiveRow, Segment>()
    internal val supportsBoundaries get() = decoder.fullPinyinRecall && !english && !t9Enabled

    internal fun boundarySpelling(source: String): String =
        if (toolEditor) toolPinyinTail(source) else source.drop(ImeChineseCandidateOrder.prefixEnd(source))

    internal fun filterBoundary(source: String, prefix: String?) {
        if (blocked || !supportsBoundaries || source != raw) return
        val spelling = boundarySpelling(source)
        if (toolEditor && !ImePinyinRecall.isSpelling(spelling)) return
        if (prefix != null && ImePinyinRecall.remainder(spelling, prefix) == null) return
        val event = invalidate()
        enqueue {
            if (event != epoch.get() || source != raw) return@enqueue
            if (boundarySpelling(raw) != spelling || (!toolEditor && !fullPinyinStrip(spelling))) return@enqueue
            val snapshot = captureDraft()
            if (knownDocumentRevision != snapshot.state.getString("document_revision")) return@enqueue
            // Retire the previous commit handles, even when the spelling stays the same.
            refresh(snapshot, paint = false)
            candidatePage = null
            segments = emptyMap()
            lastRows = emptyList()
            render(source, lastRows, "", event)
            if (prefix == null) { query(event); return@enqueue }
            loadLockedPath(source, prefix, event)
        }
    }

    // A page may be pending or exhausted with no rows. Its explicit boundary
    // remains in force until the user changes the spelling or clears the filter.
    private var lockedMenuEpoch = -1L
    private fun loadLockedPath(source: String, prefix: String, event: Long) {
        // A continuation is not another user action: never invalidate a newer key.
        if (event != epoch.get() || source != raw || blocked) return
        val tail = ImePinyinRecall.remainder(boundarySpelling(source), prefix) ?: return
        lockedMenuEpoch = event
        candidatePage = CandidatePage(revision, event, focus.get(), 0,
            listOf(DecodeRange(prefix, 0, tail, single = '\'' !in prefix,
                lockedUnits = 1 + prefix.count { it == '\'' })), needsRetryBinding = true)
        nextPageLoader()?.invoke()
    }

    private fun orderedLiveRows(rows: List<ImeLiveRow>): List<ImeLiveRow> {
        val ordered = ImeChineseCandidateOrder.liveMenu(raw, rows, { row ->
            val segment = segments[row]
            if (segment != null && segment.source == raw && raw.endsWith(segment.tail))
                raw.length - segment.tail.length else row.consumeEnd
        }) { it.text }
        return ImeChineseCandidateOrder.diverseHead(ordered) { it.text }
    }

    // Query the dictionary independently of the bounded sentence menu. Probe IDs
    // are not grants: selection edits the draft through adoptSegment only.
    private fun recallNativeSingles(source: String, event: Long) {
        if (!fullPinyinStrip(source) || lockedMenuEpoch == event || source.length < 2) return
        val first = ImePinyinRecall.leading(source) ?: return
        val tail = ImePinyinRecall.remainder(source, first) ?: return
        if (tail.isEmpty() || tail.none { it in 'a'..'z' }) return
        val original = scope
        val rev = revision
        val owner = focus.get()
        fun current() = !closed.get() && !blocked && epoch.get() == event && focus.get() == owner &&
            raw == source && revision == rev && listOf("session", "generation", "revision").all {
                original.has(it) && scope.optString(it) == original.optString(it)
            }
        if (!current()) return
        val reply = command(JSONObject().put("command", "text_candidates").put("request",
            JSONObject().put("raw", first).put("scheme", "full").put("context", "")), paint = false, tolerate = true)
        if (!current()) return
        val labels = NativeFuzzyReply.singles(reply, request.toString(), original, first) ?: return
        val seen = lastRows.mapTo(hashSetOf()) { it.text }
        val added = labels.filterNot { it in seen }.mapIndexed { index, label ->
            ImeLiveRow("segment:prefix:$index", label, rev, consumeEnd = source.length - tail.length)
        }
        if (added.isEmpty()) return
        segments = added.associateWith { Segment(source, tail) }
        lastRows = lastRows + added
        render(source, lastRows, "事务候选", event)
    }

    private fun segmentRows(source: String, choices: Map<String, String>, whole: List<String>): List<ImeLiveRow> {
        val entries = linkedMapOf<ImeLiveRow, Segment>()
        fun add(label: String, tail: String) {
            val word = if (translationEnabled && source.endsWith('.') && tail.isEmpty()) label.removeSuffix(".") else label
            if (!ImeChineseCandidateOrder.isChineseCandidate(word) || !source.endsWith(tail) || tail.length >= source.length) return
            val row = ImeLiveRow("segment:${entries.size}", label, revision)
            entries[row] = Segment(source, tail)
        }
        whole.distinct().forEach { add(it, "") }
        choices.forEach { (label, tail) -> if (tail.isNotEmpty() && label !in whole) add(label, tail) }
        segments = entries
        return entries.keys.toList()
    }

    private fun adoptSegment(row: ImeLiveRow, current: ImeLiveSnapshot, event: Long, focused: Long): Boolean {
        if (!row.id.startsWith("segment:")) return false
        val segment = segments[row] ?: return true
        if (segment.source != raw || row.revision != revision || row !in lastRows || event != epoch.get() ||
            focused != focus.get() || knownDocumentRevision != current.state.getString("document_revision")) return true
        segments = emptyMap(); candidatePage = null; samples.clear(); draftCursor = -1
        raw = raw.take(ImeChineseCandidateOrder.prefixEnd(raw)) + row.text + segment.tail
        lastRows = emptyList()
        refresh(current, paint = false)
        if (segment.tail.isNotEmpty()) {
            render(raw, lastRows, "", event)
            if (segment.remainingLock != null) loadLockedPath(raw, segment.remainingLock, event)
            else query(event)
        } else {
            commitConverted(current, focused)
        }
        return true
    }

    private fun commitConverted(current: ImeLiveSnapshot, focused: Long) {
        // Converted drafts still go through the native claim/ACK, never direct InputConnection writes.
        val result = command(JSONObject().put("command", "lock_and_commit").put("revision", revision)
            .put("candidate", "0").put("learning", JSONObject.NULL), tolerate = true)
        if (events(result).none { it.optString("event") == "rejected" }) drain(focused)
        else refresh(current)
    }

    // Cached whole rows have no actor handle. Re-publish only the selected
    // spelling and require a fresh, exact, full-consumption authorization.
    private fun fuzzyRows(source: String, event: Long): List<ImeLiveRow> {
        if (source.length !in 2..6 || lockedMenuEpoch == event || lastRows.isEmpty()) return emptyList()
        val probes = decoder.nativeFuzzyVariants(source)
        if (probes.isEmpty()) return emptyList()
        val rev = revision
        val focused = focus.get()
        val original = scope
        fun current() = !closed.get() && !blocked && event == epoch.get() && focused == focus.get() &&
            raw == source && revision == rev && lockedMenuEpoch != event &&
            listOf("session", "generation", "revision").all { original.has(it) && scope.optString(it) == original.getString(it) }
        if (fuzzySuppressed == (source to event)) return emptyList()
        val seen = lastRows.mapTo(hashSetOf()) { it.text }
        val extra = mutableListOf<ImeLiveRow>()
        for (probe in probes.take(3)) {
            if (!current()) return emptyList()
            val response = command(JSONObject().put("command", "text_candidates").put("request",
                JSONObject().put("raw", probe).put("scheme", "full").put("context", "")), paint = false, tolerate = true)
            if (!current() || probes != decoder.nativeFuzzyVariants(source)) return emptyList()
            val text = NativeFuzzyReply.first(response, request.toString(), original, probe, seen) ?: continue
            seen.add(text)
            extra.add(ImeLiveRow("tail:fuzzy:$probe", text, rev))
        }
        return extra
    }

    private fun authorizeTail(row: ImeLiveRow, event: Long, focused: Long): ImeLiveRow? {
        val source = raw
        // Settings can change independently of the draft during either actor call.
        fun current(): Boolean {
            val allowed = when {
                row.id == "tail:pack" -> runCatching { decoder.localTerm(source) }.getOrNull() == row.text
                row.id.startsWith("tail:fuzzy:") -> row.id.removePrefix("tail:fuzzy:") in decoder.nativeFuzzyVariants(source)
                else -> true
            }
            return allowed && !closed.get() && !blocked && event == epoch.get() && focused == focus.get() && source == raw
        }
        if (row !in lastRows || row.revision != revision || !current()) return null
        val plan = command(JSONObject().put("command", "plan_host_candidates").put("scope", scope)
            .put("input", source).put("english", false), paint = false, tolerate = true)
        val ticket = events(plan).firstOrNull { it.optString("event") == "pro_planned" } ?: return null
        if (!current() || !ticket.optBoolean("host_tail_allowed")) return null
        val queries = ticket.getJSONArray("queries")
        val lane = (0 until queries.length()).firstOrNull { queries.getString(it) == source } ?: return null
        val results = JSONArray()
        repeat(queries.length()) { results.put(if (it == lane) JSONArray().put(row.text) else JSONArray()) }
        val reply = command(JSONObject().put("command", "publish_pro").put("ticket", ticket.getString("ticket"))
            .put("results", results).put("clock", candidateClock()), paint = false, tolerate = true)
        val updates = events(reply)
        if (!current() || updates.any { it.optString("event") == "rejected" }) return null
        val snapshot = updates.lastOrNull { it.optString("event") == "state" }?.optJSONObject("snapshot") ?: return null
        if (snapshot.optString("revision") != revision) return null
        val list = snapshot.getJSONArray("candidates")
        for (i in 0 until list.length()) {
            val item = list.getJSONObject(i)
            if (item.getString("text") == row.text && item.optInt("consume_end") == source.length)
                return ImeLiveRow(item.getString("id"), row.text, revision,
                    consumeEnd = item.optInt("consume_end", -1))
        }
        return null
    }

    fun choose(row: ImeLiveRow) {
        if (blocked) return
        lastSpaceAt=0
        val event = focus.get()
        // Reserve the tool edit before enqueueing: a later keystroke owns the next query.
        val selectionEpoch = if (toolEditor) invalidate() else epoch.get()
        val selectedLayout = layoutEpoch.get()
        enqueue {
            lastSpaceAt=0
            if(row.revision!=revision){render(raw,lastRows,"候选已更新，请重新选择");return@enqueue}
            if (toolEditor) {
                val suffix = toolPinyinTail(raw)
                var remainingLock: String? = null
                raw = when {
                    row.id.startsWith("segment:") -> {
                        val segment = segments[row]?.takeIf { it.source == raw && row in lastRows } ?: return@enqueue
                        remainingLock = segment.remainingLock
                        raw.dropLast(suffix.length) + row.text + segment.tail
                    }
                    row.id == "tool:raw" -> raw
                    else -> row.text
                }
                segments = emptyMap(); lastRows = emptyList(); literalDraft = true; draftCursor = -1
                refresh(capture(), paint = remainingLock == null)
                if (remainingLock != null) {
                    lastRows = emptyList()
                    render(raw, lastRows, "", selectionEpoch)
                    queueTranslation()
                    loadLockedPath(raw, remainingLock, selectionEpoch)
                } else query(selectionEpoch)
                paintStudio(); return@enqueue
            }
            val current = capture()
            if (event != focus.get() || closed.get()) return@enqueue
            if (knownDocumentRevision != current.state.getString("document_revision")) {
                // An editor without timely monitor updates changed underneath this
                // menu. Never commit the stale row or leave it permanently armed.
                samples.clear()
                refresh(current)
                if (raw.isNotEmpty()) query(selectionEpoch)
                return@enqueue
            }
            if (t9DigitDraft() && (row.id == "0" || row.text == raw)) {
                // Never commit the bare nine-key digit code through candidate 0.
                val candidate = t9HanRow()
                if (candidate == null) discardT9DigitDraft() else commitT9HanRow(candidate, event)
                return@enqueue
            }
            if (row.id.startsWith("math:")) {
                if (selectionEpoch != epoch.get() || row !in lastRows || translationEnabled) return@enqueue
                val math = ImeCalculation.from(raw)?.takeIf { it.expression == raw } ?: return@enqueue
                // Nothing has been sent to the host yet. A short result replaces the
                // draft; the equation candidate sends both operands and result once.
                raw = if (row.id == "math:result") math.result else math.equation
                literalDraft = true; draftCursor = -1; samples.clear(); lastRows = emptyList()
                refresh(current, paint = false)
                val response = command(JSONObject().put("command", "lock_and_commit").put("revision", revision)
                    .put("candidate", "0").put("learning", JSONObject.NULL), tolerate = true)
                if (events(response).none { it.optString("event") == "rejected" }) drain(event)
                else render(raw, lastRows, "候选已更新，请重新选择")
                return@enqueue
            }
            if (adoptLocalT9Row(row, current, event)) return@enqueue
            if (adoptSegment(row, current, selectionEpoch, event)) return@enqueue
            pushState(current)
            val evidence = if (row.id == "0" && learning && calibration && ink.isEmpty() &&
                sampleFocus == event && sampleEpoch == selectionEpoch && sampleLayout == selectedLayout && row.text == raw &&
                samples.size == raw.length && samples.indices.all { samples[it].first[0] == raw[it].lowercaseChar() })
                samples.takeLast(8) else emptyList()
            samples.clear()
            if (event != focus.get() || closed.get()) return@enqueue
            if (row.id == "0" && learning && ink.isEmpty()) command(JSONObject().put("command", "capture_rejection").put("revision", row.revision).put("chosen", "0"), tolerate = true)
            val authorized = if (!row.id.startsWith("tail:")) row else authorizeTail(row, selectionEpoch, event) ?: run {
                // Gap 3: a genuine authorization failure suppresses this exact
                // (source, input epoch, text) pack row so the re-query below does
                // not resurrect it in a click/fail loop. A stale rendered pack
                // row (pack disabled after rendering, gap 2) needs no separate
                // memory: localTerm no longer hits, so the re-query simply
                // does not reinsert it. Ordinary tail:<n> rows are unaffected.
                if (row.id == "tail:pack" && runCatching { decoder.localTerm(raw) }.getOrNull() == row.text)
                    packSuppressed = Triple(raw, selectionEpoch, row.text)
                if (row.id.startsWith("tail:fuzzy:")) fuzzySuppressed = raw to selectionEpoch
                if (selectionEpoch == epoch.get() && event == focus.get() && !blocked && !closed.get()) query(selectionEpoch)
                return@enqueue
            }
            val continuation = lastRows.firstOrNull()?.takeIf {
                row in lastRows && fullPinyinStrip(raw) && row.consumeEnd in 1 until raw.length &&
                    it.consumeEnd == raw.length && it.text.startsWith(row.text) && it.text.length > row.text.length
            }?.let { raw.drop(row.consumeEnd) to it.text.removePrefix(row.text) }
            val response = command(JSONObject().put("command", "lock_and_commit").put("revision", authorized.revision).put("candidate", authorized.id)
                .put("learning", if (learning) JSONObject().put("kind", "frequent_word") else JSONObject.NULL), tolerate = true)
            if (events(response).any { it.optString("event") == "rejected" }) { render(raw,lastRows,"候选已更新，请重新选择"); return@enqueue }
            drain(event, continuation = continuation, afterCommit = {
                if (evidence.isNotEmpty() && selectedLayout == layoutEpoch.get())
                    confirmedTouch = ConfirmedTouch(event, selectionEpoch, selectedLayout, knownDocumentRevision, evidence)
            })
        }
    }
    fun insertLiteral(text: String, finishWord: Boolean = false) {
        if (toolEditor) { input(text); return }
        if(blocked || text.isEmpty() || text.codePointCount(0,text.length)>4096)return
        val focused=focus.get()
        invalidate();enqueue {
            lastSpaceAt=0
            if(focused!=focus.get())return@enqueue
            if (finishWord && !finishPendingWord(focused)) return@enqueue
            if(raw.isNotEmpty()){render(raw,lastRows,"请先确认草稿");return@enqueue}
            // The actor still owns authorization and acknowledgement, but literal keys
            // must never publish the transient raw snapshot to the candidate strip.
            literalDraft = true; raw = text; draftCursor = -1
            refresh(capture(), paint = !finishWord)
            command(JSONObject().put("command", "lock_and_commit").put("revision", revision)
                .put("candidate", "0").put("learning", JSONObject.NULL), tolerate = true, paint = !finishWord)
            drain(focused)
        }
    }
    fun space() {
        if (toolEditor || translationEnabled) { input(" "); return }
        if (blocked) return
        val now = System.nanoTime()/1_000_000
        val owner = focus.get()
        val edit = epoch.get()
        enqueue {
            if (blocked || owner != focus.get()) return@enqueue
            val snapshotBefore = capture()
            if(doubleSpaceEnabled && raw.isEmpty() && lastSpaceAt>0 && now-lastSpaceAt in 0..400 && knownDocumentRevision==snapshotBefore.state.getString("document_revision")) {
                lastSpaceAt=0; refresh(snapshotBefore)
                val result=command(JSONObject().put("command","double_space").put("language",if(english)"english" else "chinese"),tolerate=true)
                if(events(result).none{it.optString("event")=="rejected"}) { drain(focus.get());return@enqueue }
            }
            if (t9DigitDraft()) {
                // Ordinary nine-key Space commits the first Han candidate,
                // never a bare digit string standing in for Chinese.
                val han = t9HanRow() ?: return@enqueue
                commitT9HanRow(han, focus.get())
                if (!blocked && raw.isEmpty()) lastSpaceAt = now
                return@enqueue
            }
            val needsConversion = supportsBoundaries && !literalDraft && ImePinyinSpace.spelling(raw)
            val preferred = if (needsConversion) lastRows.firstOrNull {
                it.id != "0" && it.revision == revision && !it.text.equals(raw, ignoreCase = true)
            } else lastRows.firstOrNull()
            if (preferred == null && lockedMenuEpoch == edit && raw.isNotEmpty()) {
                if (edit == epoch.get() && candidatePage == null)
                    render(raw, lastRows, "该分音节暂无候选，可返回上一级或继续输入", edit)
                return@enqueue
            }
            // Explicit rail choices outrank speculative whole-sentence conversion.
            // An ordinary unlocked prefix still permits the fast sentence path.
            if (preferred != null && segments[preferred]?.locked == true) {
                adoptSegment(preferred, snapshotBefore, edit, owner)
                return@enqueue
            }
            if (needsConversion && (preferred == null || preferred.id.startsWith("segment:"))) {
                if (knownDocumentRevision != snapshotBefore.state.getString("document_revision")) return@enqueue
                // Retire this edit's speculative queries, never the next queued keystroke.
                epoch.compareAndSet(edit, edit + 1)
                val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(900)
                val converted = runCatching {
                    ImePinyinSpace.convert(raw) { part ->
                        val remaining = deadline - System.nanoTime()
                        check(remaining > 0 && !closed.get() && owner == focus.get())
                        decoder.decodeCorrection(part).get(remaining, TimeUnit.NANOSECONDS).firstOrNull()
                    }
                }.getOrNull()
                if (closed.get() || owner != focus.get()) return@enqueue
                if (converted != null) {
                    val current = capture()
                    if (knownDocumentRevision != current.state.getString("document_revision")) return@enqueue
                    if (owner != focus.get() || closed.get()) return@enqueue
                    segments = emptyMap(); candidatePage = null; samples.clear(); draftCursor = -1
                    raw = converted; lastRows = emptyList()
                    refresh(current, paint = false)
                    commitConverted(current, owner)
                    return@enqueue
                }
                if (preferred == null) {
                    render(raw, lastRows, "未找到整句候选，可继续编辑或按回车提交原文")
                    query(epoch.get(), false)
                    return@enqueue
                }
            }
            val displayed = preferred?.let {
                if (it.id.startsWith("math:")) ImeLiveRow("0", raw, revision) else it
            }
            val row = if (english) { val snapshot=capture();if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";samples.clear()};raw += " "; refresh(snapshot); lastRows.firstOrNull { it.id == "0" } }
                else if (raw.isEmpty()) { raw = " "; refresh(capture()); lastRows.firstOrNull() }
                else displayed
            if (row == null) return@enqueue
            if (adoptSegment(row, snapshotBefore, epoch.get(), focus.get())) return@enqueue
            pushState(capture())
            val response = command(JSONObject().put("command", "lock_and_commit").put("revision", row.revision).put("candidate", row.id).put("learning", JSONObject.NULL), tolerate = true)
            if (events(response).any { it.optString("event") == "rejected" }) { render(raw,lastRows,"候选已更新，请重新选择"); return@enqueue }
            drain(focus.get())
            if(!blocked && raw.isEmpty())lastSpaceAt=now
        }
    }
    private data class DecodeRange(val spelling: String, val offset: Int, val tail: String = "",
                                   val single: Boolean = false, val cached: List<String>? = null,
                                   val lockedUnits: Int? = null, val remainingLock: String? = null)

    // The actor's bounded publish protocol is not the end of the private Rime menu.
    // Drain absolute native ranges, then a separate first-syllable menu even when
    // the whole input produced good phrases (unlike the no-hit fallback).
    private fun remainingRanges(spelling: String, overflow: List<String> = emptyList(), strip: Boolean? = null): List<DecodeRange> = buildList {
        if (spelling.any { it !in 'a'..'z' && it != '\'' }) return@buildList
        // The actor applies length quotas even inside the 16-row wire limit.
        // Cache only missing primary rows, ahead of the next native offset.
        overflow.chunked(32).forEach { add(DecodeRange(spelling, 0, cached = it)) }
        if (!(strip ?: fullPinyinStrip(spelling))) return@buildList
        decoder.nextOffset(spelling)?.let { add(DecodeRange(spelling, it)) }
        val first = ImePinyinRecall.leading(spelling) ?: return@buildList
        val tail = ImePinyinRecall.remainder(spelling, first) ?: return@buildList
        if (tail.isNotEmpty()) add(DecodeRange(first, 0, tail, single = true))
    }

    private class CandidatePage(val revision: String, val epoch: Long, val focus: Long, val next: Int,
                                val ranges: List<DecodeRange> = emptyList(),
                                val nativeRows: List<ImeLiveRow>? = null, val skippedPages: Int = 0,
                                 var needsRetryBinding: Boolean = skippedPages > 0,
                                 val nativeIds: Set<String>? = null) {
        val requested = java.util.concurrent.atomic.AtomicBoolean(false)
    }
    @Volatile private var candidatePage: CandidatePage? = null
    internal val expandedPageOnly get() = candidatePage?.next == 0

    private fun extendMenu(ticket: CandidatePage, current: () -> Boolean, retry: () -> Unit,
                           releaseRequest: () -> Unit) {
        val range = ticket.ranges.first()
        val source = raw
        // Locked paths must use the same dictionary as native full-pinyin typing.
        // Only labels cross this boundary; selection still goes through adoptSegment.
        val units = range.lockedUnits
        val nativePage = if (units != null && requireNativeFullPinyin && !toolEditor && handle.isNotEmpty()) {
            if (!current()) return retry()
            val original = scope
            val reply = command(JSONObject().put("command", "text_candidates").put("request",
                JSONObject().put("raw", range.spelling).put("scheme", "full").put("context", "")),
                paint = false, tolerate = true)
            if (!current() || listOf("session", "generation", "revision").any {
                    !original.has(it) || original.optString(it) != scope.optString(it)
                }) return retry()
            val labels = NativeFuzzyReply.matching(reply, request.toString(), original, range.spelling, units)
            ImeDecodedPage(labels.orEmpty(), emptyMap(), null)
        } else null
        val future = if (nativePage != null) CompletableFuture.completedFuture(nativePage) else synchronized(decodeAdmission) {
            if (!current()) return retry()
            range.cached?.let { CompletableFuture.completedFuture(ImeDecodedPage(it, emptyMap(), null)) }
                ?: try {
                    decoder.decodePage(range.spelling, range.offset, range.single)
                } catch (error: Exception) {
                    CompletableFuture<ImeDecodedPage>().apply { completeExceptionally(error) }
                }
        }
        future.whenComplete { page, error -> enqueue(skipped = retry) {
            if (!current() || source != raw) { retry(); return@enqueue }
            if (error != null) {
                retry()
                // Publish a previously unseen cursor once. Repainting every failure
                // can retrigger near-end loading in the expanded strip.
                if (ticket.needsRetryBinding && current()) {
                    ticket.needsRetryBinding = false
                    render(raw, lastRows, "", ticket.epoch)
                }
                return@enqueue
            }
            val known = lastRows.mapTo(hashSetOf()) { it.text }
            val entries = segments.filter { (row, segment) ->
                row.revision == ticket.revision && segment.source == source
            }.toMutableMap()
            val append = mutableListOf<ImeLiveRow>()
            fun add(label: String, tail: String) {
                // A decoder can ignore apostrophes or offer completions. Neither may
                // consume a different number of syllables than the user locked.
                val count = ImeChineseCandidateOrder.hanCount(label)
                if (range.lockedUnits != null && count != range.lockedUnits) return
                if (count == 0 || (range.single && count != 1) ||
                    !source.endsWith(tail) || tail.length >= source.length || !known.add(label)) return
                val row = ImeLiveRow("segment:${lastRows.size + append.size}", label, revision)
                entries[row] = Segment(source, tail, range.remainingLock, locked = range.lockedUnits != null)
                append.add(row)
            }
            if (range.cached != null) {
                for (label in page.whole) if (known.add(label))
                    append.add(ImeLiveRow("tail:${lastRows.size + append.size}", label, revision))
            } else page.whole.forEach { add(it, range.tail) }
            if (range.lockedUnits == null && !range.single && range.tail.isEmpty() && range.spelling == source.drop(ImeChineseCandidateOrder.prefixEnd(source)))
                page.partial.forEach { (label, tail) -> add(label, tail) }
            val previousSize = lastRows.size
            lastRows = lastRows + append
            // A whole page can disappear during complete-syllable validation.
            // Only retain edit handles that survived the merged display order.
            val visible = lastRows.toHashSet()
            segments = entries.filterKeys { it in visible }
            val rest = ticket.ranges.drop(1)
            var ranges = page.next?.takeIf { it > range.offset }?.let { listOf(range.copy(offset = it)) + rest } ?: rest
            // No phrase matched the locked path, even after paging. Offer just
            // its first unit and carry the other explicit choices into selection.
            if (ranges.isEmpty() && lastRows.isEmpty() && (range.lockedUnits ?: 0) > 1) {
                val first = range.spelling.substringBefore('\'')
                val tail = ImePinyinRecall.remainder(boundarySpelling(source), first)
                if (!tail.isNullOrEmpty()) ranges = listOf(DecodeRange(first, 0, tail, single = true,
                    lockedUnits = 1, remainingLock = range.spelling.substringAfter('\'')))
            }
            // Advancing offsets can still produce only duplicates or filtered rows.
            // Yield after a bounded burst, keeping the next offset for another load.
            val advance = lastRows.size == previousSize && ranges.isNotEmpty() && ticket.skippedPages + 1 < 32
            candidatePage = if (ranges.isEmpty()) null else CandidatePage(revision, ticket.epoch, ticket.focus, 0,
                ranges, skippedPages = if (advance) ticket.skippedPages + 1 else 0)
            if (advance) retryablePageLoader(ticket.revision)?.invoke(releaseRequest) ?: releaseRequest()
            else render(raw, lastRows, "", ticket.epoch)
        } }
    }

    fun nextPageLoader(expectedRevision: String? = null): (() -> Unit)? =
        retryablePageLoader(expectedRevision)?.let { load -> { load {} } }

    /** Each callback belongs to exactly one session, composition revision and page. */
    fun retryablePageLoader(expectedRevision: String? = null): ((() -> Unit) -> Unit)? {
        val ticket = candidatePage ?: return null
        if (closed.get() || blocked || epoch.get() != ticket.epoch || focus.get() != ticket.focus ||
            expectedRevision != null && expectedRevision != ticket.revision) return null
        return load@{ retry ->
            if (closed.get() || blocked || candidatePage !== ticket ||
                epoch.get() != ticket.epoch || focus.get() != ticket.focus) {
                retry()
                return@load
            }
            if (!ticket.requested.compareAndSet(false, true)) {
                retry()
                return@load
            }
            fun retryPage() {
                ticket.requested.set(false)
                retry()
            }
            enqueue(skipped = ::retryPage) {
                var delegated = false
                try {
                    fun current() = candidatePage === ticket && revision == ticket.revision &&
                        epoch.get() == ticket.epoch && focus.get() == ticket.focus && !blocked && !closed.get()
                    if (!current()) return@enqueue
                    ticket.nativeIds?.let { grants ->
                        // Count actor grants, never labels: filtering, local terms and the raw slot
                        // can all change the displayed count without advancing the actor cursor.
                        val ids = grants.toMutableSet()
                        var more = true
                        val additions = ticket.nativeRows?.drop(6) ?: run {
                            check(request < Long.MAX_VALUE)
                            val token = (++request).toString()
                            val cmd = JSONObject().put("command", "extend_native_candidates")
                                .put("scope", scope).put("revision", ticket.revision)
                                .put("offset", grants.size).put("limit", 24)
                            val frame = JSONObject().put("version", 1).put("request", token).put("command", cmd)
                            val reply = JSONObject(call("dispatch", frame.toString()).getString("response"))
                            if (!current() || reply.optString("request") != token || reply.optInt("version") != 1) return@enqueue
                            val batch = events(reply)
                            if (batch.any { it.optString("event") == "state" && it.optString("phase") == "outcome_unknown" }) quarantine()
                            if (batch.any { it.optString("event") in setOf("state", "rejected") }) return@enqueue
                            val page = batch.singleOrNull { it.optString("event") == "native_candidate_page" } ?: return@enqueue
                            val owner = page.getJSONObject("scope")
                            if (owner.length() != scope.length() || scope.keys().asSequence().any { owner.opt(it) != scope.get(it) } ||
                                page.optString("revision") != ticket.revision || page.optInt("offset", -1) != grants.size) return@enqueue
                            more = page.getBoolean("has_more")
                            val list = page.getJSONArray("candidates")
                            if (list.length() > 24 || more && list.length() == 0) return@enqueue
                            (0 until list.length()).map { index ->
                                val row = list.getJSONObject(index)
                                val id = row.getString("id")
                                val text = row.getString("text")
                                if (id.toULongOrNull() == null || id == "0" || !ids.add(id) || text.isEmpty() ||
                                    row.getInt("consume_end") !in 1..raw.length) return@enqueue
                                ImeLiveRow(id, text, ticket.revision,
                                    consumeEnd = row.optInt("consume_end", -1))
                            }
                        }
                        if (!current()) return@enqueue
                        val previous = lastRows
                        val labels = previous.mapTo(hashSetOf()) { it.text }
                        val merged = previous + additions.filter { visibleTypingRow(it) && labels.add(it.text) }
                        // The setter already orders full-pinyin rows.
                        lastRows = if (fullPinyinStrip(raw)) merged else orderedLiveRows(merged)
                        val advance = more && lastRows == previous && ticket.skippedPages < 32
                        candidatePage = if (more) CandidatePage(ticket.revision, ticket.epoch, ticket.focus, 1,
                            skippedPages = if (advance) ticket.skippedPages + 1 else 0, nativeIds = ids) else null
                        if (advance) retryablePageLoader(ticket.revision)?.let { load -> load(retry); return@enqueue }
                        render(raw, lastRows, "事务候选", ticket.epoch)
                        return@enqueue
                    }
                    if (ticket.next == 0) {
                        extendMenu(ticket, ::current, ::retryPage, retry)
                        delegated = true
                        return@enqueue
                    }
                    ticket.nativeRows?.let { ordered ->
                        val previousSize = lastRows.size
                        lastRows = (lastRows + ordered.drop(6).filter { row -> lastRows.none { it.text == row.text } })
                            .distinctBy { it.id }.filter(::visibleTypingRow)
                        val advance = lastRows.size == previousSize && ticket.ranges.isNotEmpty()
                        candidatePage = if (ticket.ranges.isNotEmpty())
                            CandidatePage(ticket.revision, ticket.epoch, ticket.focus, 0, ticket.ranges, needsRetryBinding = advance) else null
                        if (advance) retryablePageLoader(ticket.revision)?.let { load -> load(retry); return@enqueue }
                        render(raw, lastRows, "事务候选", ticket.epoch)
                        return@enqueue
                    }
                    val result = command(JSONObject().put("command", "candidate_page")
                        .put("revision", ticket.revision).put("page", ticket.next), paint = false, tolerate = true)
                    val event = events(result).firstOrNull { it.optString("event") == "candidate_page" }
                    if (!current() || event == null || event.optString("revision") != ticket.revision ||
                        event.optInt("page", -1) != ticket.next) return@enqueue
                    val list = event.optJSONArray("candidates") ?: return@enqueue
                    val pages = event.optInt("pages", -1)
                    if (pages <= ticket.next) return@enqueue
                    val rows = (0 until list.length()).map {
                        val row = list.optJSONObject(it) ?: return@enqueue
                        val id = row.optString("id").ifEmpty { return@enqueue }
                        ImeLiveRow(id, row.getString("text"), ticket.revision,
                            consumeEnd = row.optInt("consume_end", -1))
                    }
                    // A prefix supplied by the actor may also occur on later
                    // pages. Keep its local edit action, never a second write action.
                    val localLabels = lastRows.filter { it.id.startsWith("segment:") }.mapTo(hashSetOf()) { it.text }
                    val previousSize = lastRows.size
                    lastRows = (lastRows + rows.filter { visibleTypingRow(it) && it.text !in localLabels &&
                        lastRows.none { shown -> shown.id == it.id || shown.text == it.text } }).distinctBy { it.id }
                    // Unchanged geometry cannot trigger another scroll. Bound the chain in case
                    // a faulty provider repeatedly advertises additional empty pages.
                    val advance = lastRows.size == previousSize && ticket.skippedPages < 32
                    candidatePage = if (ticket.next + 1 < pages)
                        CandidatePage(ticket.revision, ticket.epoch, ticket.focus, ticket.next + 1, ticket.ranges,
                            skippedPages = if (advance) ticket.skippedPages + 1 else 0)
                    else if (ticket.ranges.isNotEmpty()) CandidatePage(ticket.revision, ticket.epoch, ticket.focus, 0, ticket.ranges) else null
                    if (advance && candidatePage != null) {
                        retryablePageLoader(ticket.revision)?.let { load -> load(retry); return@enqueue }
                    }
                    render(raw, lastRows, "事务候选", ticket.epoch)
                } catch (error: Exception) {
                    // A page read does not change the visible candidates or require an editor reset.
                    android.util.Log.w("OpenLessIme", "candidate page failed: ${error.javaClass.simpleName}")
                } finally {
                    if (!delegated && candidatePage === ticket) retryPage()
                }
            }
        }
    }
    fun candidateAction(row:ImeLiveRow, action:String) { if(blocked||row.id=="0"||row.id.contains(":"))return; invalidate(); enqueue {
        if(row.revision!=revision)return@enqueue
        pushState(capture())
        command(JSONObject().put("command","candidate_action").put("revision",row.revision).put("candidate",row.id).put("action",action),tolerate=true)
    } }
    fun toggleScript(onChanged: (Boolean) -> Unit = {}) { if(blocked)return;val event=invalidate();enqueue {
        pushState(capture());traditional=!traditional
        command(JSONObject().put("command","set_script").put("traditional",traditional),paint=false)
        scriptChanged(traditional);onChanged(traditional)
        refresh(capture());query(event)
    } }
    fun selectT9(row:ImeLiveRow) {if(blocked)return;val event=invalidate();enqueue {
        if(row.revision!=revision||raw!=t9Source)return@enqueue
        pushState(capture())
        command(JSONObject().put("command","select_t9").put("scope",scope).put("input",raw).put("prefix",row.id.substringAfter(":")),paint=false)
        query(event)
    } }
    fun showClipboard(text:String?=null,sensitive:Boolean=true) {if(blocked||!clipboardEnabled)return;enqueue {
        if(raw.isNotEmpty())return@enqueue
        refresh(capture())
        val body=JSONObject().put("command",if(text==null)"clipboard_list" else "clipboard_add")
        if(text!=null)body.put("text",text).put("sensitive",sensitive)
        paintClipboard(command(body,paint=false))
    } }
    private fun paintClipboard(response:JSONObject) {
        val values=events(response).firstOrNull{it.optString("event")=="clipboard_history"}?.getJSONArray("rows")?:return
        lastRows=(0 until values.length()).flatMap{val c=values.getJSONObject(it);val id=c.getLong("id").toString();listOf(
            ImeLiveRow("clip:$id",(if(c.getBoolean("pinned"))"★ " else "")+c.getString("text"),revision),
            ImeLiveRow("clip_pin:$id:${!c.getBoolean("pinned")}",if(c.getBoolean("pinned"))"取消置顶" else "置顶",revision),
            ImeLiveRow("clip_delete:$id","删除",revision))}+ImeLiveRow("clip_clear","清空全部历史",revision)
        render(raw,lastRows,"本会话剪贴板（最多20条，非置顶1小时过期）")
    }
    fun clipboardAction(row:ImeLiveRow) {if(blocked)return;enqueue {
        if(row.revision!=revision||raw.isNotEmpty())return@enqueue
        pushState(capture());val parts=row.id.split(":")
        val body=JSONObject().put("command",when(parts[0]){"clip"->"clipboard_paste";"clip_pin"->"clipboard_pin";"clip_delete"->"clipboard_delete";else->"clipboard_clear"})
        if(parts.size>1)body.put("id",parts[1]);if(parts[0]=="clip_pin")body.put("pinned",parts[2]=="true")
        val response=command(body,paint=false,tolerate=true)
        if(parts[0]=="clip")drain(focus.get())else paintClipboard(response)
    } }
    private fun recommendClipboard(): Boolean {
        if(blocked||raw.isNotEmpty())return false
        pushState(capture())
        val response=command(JSONObject().put("command","recommend_clipboard").put("persistent",clipboardHistory()),paint=false,tolerate=true)
        val event=events(response).firstOrNull{it.optString("event")=="suggestions"}?:return false
        val values=event.getJSONArray("suggestions");val offer=event.getString("offer")
        if (values.length() == 0) return false
        lastRows=(0 until values.length()).map{ImeLiveRow("suggestion:$offer:$it",values.getJSONObject(it).getString("label"),revision)}
        render(raw,lastRows,"本机历史建议（自动推荐已开启；本会话不重复推荐同一内容）")
        return true
    }
    fun offerSuggestions(text:String) { if(blocked||text.length>4096)return;enqueue {
        if(raw.isNotEmpty())return@enqueue
        refresh(capture())
        val result=command(JSONObject().put("command","offer_suggestions").put("text",text))
        val event=events(result).firstOrNull{it.optString("event")=="suggestions"}?:return@enqueue
        val values=event.getJSONArray("suggestions");val offer=event.getString("offer")
        lastRows=(0 until values.length()).map{ImeLiveRow("suggestion:$offer:$it",values.getJSONObject(it).getString("label"),revision)}
        render(raw,lastRows,"一次性建议（仅本次输入）")
    } }
    fun chooseSuggestion(row:ImeLiveRow) {if(blocked)return;enqueue {
        if(row.revision!=revision)return@enqueue
        val parts=row.id.split(":");if(parts.size!=3)return@enqueue
        lastRows=emptyList();render(raw,lastRows,"建议已消费")
        pushState(capture())
        command(JSONObject().put("command","consume_suggestion").put("offer",parts[1]).put("index",parts[2].toInt()),tolerate=true)
        drain(focus.get())
    } }
    fun moveCursor(delta:Int) {
        if(blocked||delta==0)return
        val event=invalidate()
        enqueue {
            lastSpaceAt=0
            val snapshot=capture()
            if(raw.isNotEmpty()) {
                if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";draftCursor=-1;samples.clear();refresh(snapshot)}
                else { val length=raw.codePointCount(0,raw.length);draftCursor=((if(draftCursor<0)length else draftCursor)+delta.coerceIn(-16,16)).coerceIn(0,length) }
                render(raw,lastRows,"草稿光标已移动");query(event,false);return@enqueue
            }
            if (toolEditor) return@enqueue
            refresh(snapshot);command(JSONObject().put("command","move_cursor").put("delta",delta.coerceIn(-16,16)));drain(focus.get())
        }
    }
    fun symbolLayout(channel:String,done:(List<String>)->Unit){enqueue{pushState(capture());val result=command(JSONObject().put("command","symbol_layout").put("channel",channel),tolerate=true,paint=false);events(result).firstOrNull{it.optString("event")=="symbol_layout"}?.optJSONArray("symbols")?.let{rows->done((0 until rows.length()).map{rows.getString(it)})}}}
    fun resetSymbolFrequency(){enqueue{command(JSONObject().put("command","reset_symbol_frequency"),paint=false)}}
    fun symbolInput(channel:String,symbol:String,done:(List<String>)->Unit={}){if(toolEditor){input(symbol);return};if(blocked)return;invalidate();enqueue{punctuationNow(symbol,channel);if(!blocked)symbolLayout(channel,done)}}
    private fun finishPendingWord(focused: Long): Boolean {
        if (raw.isEmpty()) return true
        if (t9DigitDraft()) {
            val candidate = t9HanRow()
            if (candidate == null) {
                discardT9DigitDraft()
                return !blocked && raw.isEmpty() && focused == focus.get()
            }
            return commitT9HanRow(candidate, focused)
        }
        val row = lastRows.firstOrNull()?.let {
            if (it.id.startsWith("math:")) ImeLiveRow("0", raw, revision) else it
        } ?: return false
        pushState(capture())
        val result = command(JSONObject().put("command", "lock_and_commit").put("revision", row.revision)
            .put("candidate", row.id).put("learning", JSONObject.NULL), tolerate = true)
        if (events(result).any { it.optString("event") == "rejected" }) return false
        drain(focused)
        return !blocked && raw.isEmpty() && focused == focus.get()
    }
    private fun punctuationNow(symbol:String,channel:String?=null, literalDecimal: Boolean = false) {
        lastSpaceAt=0
        if (!finishPendingWord(focus.get())) return
        refresh(capture());val action=JSONObject().put("command",if(channel==null)"punctuation" else "symbol_input").put("symbol",symbol).put("language",if(english || literalDecimal)"english" else "chinese");if(channel!=null)action.put("channel",channel);command(action);drain(focus.get())
    }
    fun observeExternalChange() {
        if (blocked) return
        invalidate(true)
        enqueue { previousWord = ""; raw = ""; ink=emptyList();literalDraft=false; samples.clear(); refresh(capture());paintStudio() }
    }
    // Built once on the actor worker; the native layout computes key-relative offsets.
    private val spatialPriors by lazy(LazyThreadSafetyMode.NONE) {
        JSONArray().apply {
            for (letter in 'a'..'z') put(JSONObject().put("key", letter.toString()).put("probability", 1.0 / 26))
        }
    }
    fun touch(key: String, x: Float, y: Float) {
        if (x !in 0f..1f || y !in 0f..1f) return
        if (blocked || !learning || !calibration || toolEditor || key.length != 1 || key[0] !in 'a'..'z') return
        val edit = epoch.get(); val layout = layoutEpoch.get(); val owner = focus.get()
        enqueue {
            if (scope.length() == 0 || raw.isEmpty()) return@enqueue
            if (learning && calibration && !toolEditor) {
                if (sampleFocus != owner || sampleLayout != layout || sampleEpoch + 1 != edit || samples.size + 1 != raw.length) samples.clear()
                sampleFocus = owner; sampleEpoch = edit; sampleLayout = layout
                if (samples.size < 256) samples.add(Triple(key, x, y))
                val priors = spatialPriors
                command(JSONObject().put("command", "spatial_decode").put("scope", scope)
                    .put("point", JSONObject().put("x", x).put("y", y)).put("priors", priors).put("limit", 6),
                    tolerate = true, paint = false)
            }
        }
    }
    fun glide(points: List<Pair<Float, Float>>) {
        if (blocked || !glideEnabled || points.size !in 2..256) return
        val event = invalidate()
        val layout = layoutEpoch.get()
        fun current() = !closed.get() && epoch.get() == event && layoutEpoch.get() == layout
        enqueue {
            if (!current()) return@enqueue
            val sourceRevision = revision
            val trace = JSONArray(); points.forEach { trace.put(JSONObject().put("x", it.first).put("y", it.second)) }
            val response = command(JSONObject().put("command", "native_glide_decode").put("scope", scope).put("points", trace).put("english", english).put("limit", 6), tolerate = true, paint = false)
            val candidates = events(response).firstOrNull { it.optString("event") == "glide_decoded" }
                ?.getJSONObject("result")?.getJSONArray("candidates") ?: JSONArray()
            var work = CompletableFuture.completedFuture(emptyList<String>())
            for (i in 0 until minOf(6, candidates.length())) {
                val word = candidates.getJSONObject(i).getString("word")
                work = work.thenCompose { rows ->
                    if (!current()) CompletableFuture.completedFuture(rows)
                    else if (english) CompletableFuture.completedFuture(rows + word)
                    else decodeCurrent(event) { decoder.decodeGlide(word) }.handle { decoded, error ->
                        rows + if (error == null) decoded.filter { text -> text.any { it in '\u3400'..'\u9fff' } }.take(3) else emptyList()
                    }
                }
            }
            work.thenAccept { decoded -> if (current()) enqueue publish@{
                if (!current() || revision != sourceRevision) return@publish
                if (decoded.isEmpty()) { query(event); return@publish }
                glideEpoch = event
                glideLayout = layout
                candidatePage = null
                lastRows = decoded.distinct().take(16).map { ImeLiveRow("glide", it, revision) }
                render(raw, lastRows, "滑行建议（选择上屏，替换当前草稿）", event)
            } }
        }
    }
    private var glideEpoch = -1L
    private var glideLayout = -1L
    fun chooseGlide(row: ImeLiveRow) = adopt(row, false)
    fun choosePrediction(row: ImeLiveRow) = adopt(row, true)
    private fun adopt(row: ImeLiveRow, requireEmpty: Boolean) {
        if (blocked) return
        val event = focus.get()
        enqueue {
            if (row.id == "glide" && (glideEpoch != epoch.get() || glideLayout != layoutEpoch.get() || row !in lastRows)) return@enqueue
            if (toolEditor) { choose(row); return@enqueue }
            if (row.revision != revision || (requireEmpty && raw.isNotEmpty())) return@enqueue
            val snapshot = capture()
            if (knownDocumentRevision.isNotEmpty() && knownDocumentRevision != snapshot.state.getString("document_revision")) { raw="";samples.clear();refresh(snapshot);predict(snapshot);return@enqueue }
            samples.clear(); literalDraft=true; raw = row.text; refresh(snapshot)
            command(JSONObject().put("command", "lock_and_commit").put("revision", revision).put("candidate", "0").put("learning", JSONObject.NULL))
            drain(event, glideCommit = row.id == "glide")
        }
    }
    fun confirm() {
        if (blocked) return
        if (t9Enabled && isT9CodeDigits(raw)) {
            val focused = focus.get()
            invalidate(); enqueue {
                if (blocked || focused != focus.get()) return@enqueue
                if (t9DigitDraft()) {
                    val candidate = t9HanRow()
                    if (candidate == null) discardT9DigitDraft() else commitT9HanRow(candidate, focused)
                } else commitRawNow(focused)
            }
            return
        }
        lastRows.firstOrNull()?.let { if (it.id.startsWith("math:")) commitRaw() else choose(it) }
    }
    fun hasDraft(): Boolean = raw.isNotEmpty()
    fun commitRaw() {
        if (toolEditor) { input("\n"); return }
        if (blocked) return
        val focused = focus.get()
        invalidate(); enqueue { commitRawNow(focused) }
    }

    // Queue behind admitted keystrokes, even if the UI has not seen a draft yet.
    fun finishPinyinForSwitch(): CompletableFuture<Boolean> {
        val done = CompletableFuture<Boolean>()
        val focused = focus.get()
        enqueue(skipped = { done.complete(false) }) {
            try {
                if (!english && !toolEditor && ink.isEmpty()) commitRawNow(focused)
                done.complete(!blocked && focused == focus.get() && (english || toolEditor || ink.isNotEmpty() || raw.isEmpty()))
            } catch (error: Throwable) {
                done.completeExceptionally(error)
                throw error
            }
        }
        return done
    }

    private fun commitRawNow(focused: Long) {
        lastSpaceAt = 0
        if (focused != focus.get() || raw.isEmpty()) return
        if (t9DigitDraft()) {
            val candidate = t9HanRow()
            if (candidate == null) discardT9DigitDraft() else commitT9HanRow(candidate, focused)
            return
        }
        refresh(capture())
        val response = command(JSONObject().put("command", "lock_and_commit")
            .put("revision", revision).put("candidate", "0").put("learning", JSONObject.NULL), tolerate = true)
        if (events(response).none { it.optString("event") == "rejected" }) drain(focused)
    }
    fun clearDraft() { invalidate(); enqueue { raw = ""; ink=emptyList();literalDraft=false; samples.clear(); command(JSONObject().put("command", "cancel")); refresh(capture());paintStudio() } }
    fun clearPersonal(done: () -> Unit = {}) = enqueue {
        previousWord = ""; predictionRequest++
        // Only done() consumes the persisted request. A partial clear is not success.
        val flushed = try {
            val cleared = listOf("clear_touch_calibration", "clear_rejections", "delete_all_learning",
                "clear_rank32_learning", "reset_symbol_frequency").all { name ->
                val reply = command(JSONObject().put("command", name), tolerate = true, paint = false)
                !blocked && events(reply).none {
                    it.optString("event") in setOf("rejected", "rank32_persistence_failure", "outcome_unknown") ||
                        it.optString("code") == "rank32_persistence_failure" || !it.optBoolean("ok", true)
                }
            }
            cleared && call("flush_personal", "").getBoolean("ok")
        } catch (_: Exception) { false }
        if (!flushed) {
            render(raw, lastRows, "清除学习未落盘，请求已保留")
            return@enqueue
        }
        samples.clear(); confirmedTouch = null; render(raw, lastRows, "已清除本地实验会话学习与校准"); done()
    }
    /** Called synchronously by the existing voice gesture. Never wait on UI: only succeeds
     * when no pending operation/draft/barrier exists; then native destroy is a bounded idle call. */
    fun imageInsertionReady(source:String):Boolean = !blocked && !closed.get() && (raw.isEmpty()||raw==source) && pending.get()==0L && handle.isNotEmpty()
    /** Explicit image confirmation consumes only the snapshotted local draft, never host text. */
    fun handoffImage(source:String):Boolean {
        if(!imageInsertionReady(source)||!closed.compareAndSet(false,true))return false
        return try{translationTimer.shutdownNow();destroyNative();worker.shutdown();raw="";drained.complete(Unit);true}
        catch(error:Throwable){quarantine();drained.completeExceptionally(error);worker.shutdown();false}
    }
    fun handoffIdle(): Boolean {
        if (blocked || raw.isNotEmpty() || pending.get() != 0L || handle.isEmpty()) return false
        if (!closed.compareAndSet(false, true)) return false
        return try { translationTimer.shutdownNow();destroyNative(); worker.shutdown(); drained.complete(Unit); true }
        catch (error: Throwable) { quarantine();drained.completeExceptionally(error);render(raw,emptyList(),"原生清理未确认，请重启输入法");worker.shutdown();false }
    }
    fun close(): CompletableFuture<Unit> = closeIfOpen() ?: drained
    private fun closeIfOpen(): CompletableFuture<Unit>? {
        if (!closed.compareAndSet(false, true)) return null
        runCatching { port.clearTranslation() }
        translationTimer.shutdownNow();translationGeneration.incrementAndGet()
        epoch.incrementAndGet(); focus.incrementAndGet(); raw = ""; ink=emptyList();committedInk=emptyList();translationPreview=null;lastRows = emptyList()
        if (handle.isNotEmpty()) runCatching { call("revoke", "") }
        try { worker.execute {
            try { destroyNative(); raw="";lastRows=emptyList();samples.clear(); confirmedTouch=null; drained.complete(Unit) }
            catch (error: Throwable) { quarantine(); drained.completeExceptionally(error) }
            finally { worker.shutdown() }
        } } catch (error: java.util.concurrent.RejectedExecutionException) {
            quarantine()
            drained.completeExceptionally(error)
        }
        return drained
    }
    private fun invalidate(revoke: Boolean = false): Long {
        lastSpaceAt=0
        val event = epoch.incrementAndGet()
        if (revoke) { focus.incrementAndGet(); if (handle.isNotEmpty()) runCatching { call("revoke", "") } }
        return event
    }
    private fun capture(): ImeLiveSnapshot = port.capture().get(2, TimeUnit.SECONDS) ?: error("editor_unverifiable")
    /** Reuses the snapshot this keystroke already verified. Never blocks on the editor thread. */
    private fun cachedSnapshot(): ImeLiveSnapshot = lastSnapshot ?: capture()
    /**
     * Remembers a snapshot the actor already holds: the committed text tail used by
     * contextual re-ranking and next-word prediction, plus the wire state the native
     * actor was told about. Both are pure in-memory operations.
     */
    private fun remember(snapshot: ImeLiveSnapshot) {
        lastSnapshot = snapshot
        // Committed text is only ever handed to local prediction, and only for a field
        // that may use personalized input at all.
        val allowed = contextEnabled && !english && !toolEditor
        val tail = if (allowed) RimePrediction.tail(snapshot.before) else ""
        if (tail != contextWindow) { contextWindow = tail; decoder.updateContext(tail) }
    }
    /**
     * Publishes an editor snapshot to the native actor. A keystroke changes the local
     * composition only, so a byte-identical snapshot is already known to the actor and
     * re-sending it (including its full document) is pure latency on the candidate path.
     */
    private fun pushState(wire: String) {
        if (wire == publishedState) return
        call("state", wire)
        publishedState = wire
    }
    private fun pushState(snapshot: ImeLiveSnapshot) { remember(snapshot); pushState(snapshot.wireState) }
    private fun captureDraft(): ImeLiveSnapshot = (if (translationEnabled) port.capture() else port.captureDraft())
        .get(2, TimeUnit.SECONDS) ?: error("editor_unverifiable")
    private fun refresh(snapshot: ImeLiveSnapshot, paint: Boolean = true) {
        resetAi()
        translationGeneration.incrementAndGet();translationJob?.cancel(false);translationPreview=null;translationTicket=""
        undoArmed = false
        deleteGestureActive = false
        knownDocumentRevision = snapshot.state.getString("document_revision")
        pushState(snapshot)
        // When cursor context is closed, the editor surrounding text must not reach
        // the native scoring path at all. Selection/composition stay exact so
        // editor verification and commit authority are unchanged; only the
        // contextual before/after withheld from scoring is blanked.
        val scoringBefore = if (contextEnabled) snapshot.before else ""
        val scoringAfter = if (contextEnabled) snapshot.after else ""
        command(JSONObject().put("command", "refresh_context").put("document_revision", snapshot.state.getString("document_revision"))
            .put("selection", snapshot.state.getJSONObject("selection")).put("composition", raw).put("before", scoringBefore).put("after", scoringAfter), paint = paint)
    }
    private fun query(event: Long, translate: Boolean = true, preferredTail: String? = null) {
        if (event != epoch.get()) return
        if (toolEditor) {
            resetAi()
            // Publish every local edit, including numeric/formula drafts that
            // bypass decoder work below. Never leave extension text/AI preview stale.
            paintStudio()
            if (raw.isEmpty()) queueTranslation()
        }
        if(raw.isEmpty()){draftCursor=-1;predict(lastSnapshot);return}
        if(formulaDraft(raw) && (!t9Enabled || raw.any{it !in '0'..'9'})) {
            if (translate) queueTranslation()
            val math = if (!toolEditor && !translationEnabled) ImeCalculation.from(raw)?.takeIf { it.expression == raw } else null
            lastRows = if (math == null) emptyList() else listOf(
                ImeLiveRow("math:result", math.suffix, revision), ImeLiveRow("math:equation", math.equation, revision))
            render(raw, lastRows, "", event)
            if(raw.endsWith("=")) command(JSONObject().put("command","calculate"),tolerate=true)
            if (toolEditor) paintStudio()
            return
        }
        if(translate)queueTranslation()
        val source=raw
        // Pure active digits in nine-key mode stay digits: never send them to
        // the host plan (which would expand 64426-style codes to pinyin/Han),
        // publish no syllable strip, and offer only the raw digit row. Normal
        // (non-literal) T9 taps keep literalDraft=false and are unaffected.
        if (!toolEditor && t9Enabled && literalDraft && source.isNotEmpty() && source.all { it in '0'..'9' }) {
            t9Source = source; t9Rows = emptyList(); readings = source to emptyMap()
            lastRows = listOf(ImeLiveRow("0", source, revision))
            render(source, lastRows, "", event)
            return
        }
        // In an extension, adopted Chinese is still a local draft prefix. Decode
        // the next pinyin segment independently instead of treating the entire
        // mixed Chinese/Latin buffer as literal English. These rows only edit
        // this draft; they never carry native editor-write authority.
        val dotted = translationEnabled && !toolEditor && source.endsWith('.')
        val stem = if (dotted) source.dropLast(1) else source
        val spelling = stem.takeLastWhile { it in 'a'..'z' || it == '\'' }
        val suffix = if (dotted) spelling + "." else spelling
        if (spelling.isNotEmpty() && (dotted || suffix.length < source.length) &&
            fullPinyinStrip(suffix) && ImeChineseCandidateOrder.prefixEnd(source) == source.length - suffix.length) {
            val expected = revision
            decodeCurrent(event) { decoder.decode(suffix) }.thenCompose { rows ->
                ImePinyinRecall.improve(suffix, rows, { !closed.get() && event == epoch.get() }, decoder.wholeChoices(suffix, rows)) { variant ->
                    decodeCurrent(event) { decoder.decodeCorrection(variant) }
                }
            }.whenComplete { values, error -> enqueue {
                if (event != epoch.get() || source != raw || expected != revision) return@enqueue
                val choices = if (error == null) decoder.partialChoices(suffix).toMutableMap() else mutableMapOf()
                choices.keys.removeAll(decoder.wholeChoices(suffix, values.orEmpty()))
                // Preserve partial tails when merged/corrected rows repeat their labels.
                val verified = values.orEmpty().filter { it !in choices }
                val rows = segmentRows(source, choices, ImePinyinSpace.rankSpelling(suffix, verified))
                val ranges = remainingRanges(suffix)
                candidatePage = if (ranges.isEmpty()) null else CandidatePage(revision, event, focus.get(), 0, ranges)
                lastRows = rows.ifEmpty { listOf(ImeLiveRow("0", source, revision)) }
                render(source, lastRows, "", event)
            } }
            return
        }
        if (toolEditor && !english && !t9Enabled) {
            if (suffix.isEmpty()) {
                lastRows = emptyList()
                render(source, lastRows, "", event)
                return
            }
            val expected = revision
            decodeCurrent(event) { decoder.decode(suffix) }.whenComplete { values,error -> enqueue {
                if(event!=epoch.get() || source!=raw || expected!=revision)return@enqueue
                val choices = if (error == null) decoder.partialChoices(suffix) else emptyMap()
                val whole = decoder.wholeChoices(suffix, values.orEmpty())
                val verified = values.orEmpty().filter { it !in choices || it in whole }
                val rows = (if (decoder.fullPinyinRecall) ImePinyinSpace.rankSpelling(suffix, verified) else verified).take(128)
                lastRows = segmentRows(source, choices, rows) + ImeLiveRow("tool:raw",suffix,revision)
                render(raw,lastRows,"扩展区草稿候选",event);paintStudio()
            } }
            return
        }
        if (requireNativeFullPinyin && handle.isNotEmpty() && !english && !literalDraft && !toolEditor &&
            initialPro.optString("scheme", "full") == "full" && !t9Enabled &&
            ImePinyinRecall.isSpelling(source)) {
            // Dispatch owns the serial actor. Only the display deadline may run
            // alongside it; never issue another native command or arm a row here.
            val sequence = presentationSequence
            val preview = try {
                translationTimer.schedule({
                    synchronized(rendererLock) {
                        if (!closed.get() && !blocked && event == epoch.get() &&
                            sequence == presentationSequence && rendered.draft != source) {
                            render(source, emptyList(), "", event)
                        }
                    }
                }, 48, TimeUnit.MILLISECONDS)
            } catch (e: java.util.concurrent.RejectedExecutionException) {
                if (closed.get()) return else throw e
            }
            try {
                if (event == epoch.get() && !closed.get()) {
                    val response = command(JSONObject().put("command", "query_native_candidates")
                        .put("scope", scope).put("revision", revision), tolerate = true, candidateEvent = event, preferredTail = preferredTail)
                    if (event == epoch.get() && source == raw && !blocked &&
                        events(response).none { it.optString("event") == "rejected" }) {
                        val term = runCatching { decoder.localTerm(source) }.getOrNull()
                        val snapshot = events(response).lastOrNull { it.optString("event") == "state" }
                            ?.optJSONObject("snapshot")
                        // Gap 1: display promotion is not full consumption. Only an
                        // existing actor row whose consume_end covers the whole
                        // source may keep its handle and bypass authorizeTail;
                        // a same-text partial row keeps its original identity
                        // (it stays in the menu below as the native row) and the
                        // pack word takes the tail:pack path, re-authorized at
                        // click time. Gap 3: a still-identical suppressed triple
                        // is not reinserted.
                        val suppressed = packSuppressed
                        if (suppressed != null && (suppressed.first != source || suppressed.second != event || suppressed.third != term))
                            packSuppressed = null
                        if (term != null && snapshot?.optString("revision") == revision &&
                            packSuppressed == null &&
                            (lastRows.isEmpty() || lastRows.first().text != term)) {
                            val candidates = snapshot.getJSONArray("candidates")
                            val existing = (0 until candidates.length()).map { candidates.getJSONObject(it) }
                                .firstOrNull { it.getString("text") == term && it.optInt("consume_end", -1) == source.length }
                            val row = existing?.let { ImeLiveRow(it.getString("id"), term, revision) }
                                ?: ImeLiveRow("tail:pack", term, revision)
                            // When the pack word was promoted onto its exact full
                            // native row, drop the later duplicates as before. When
                            // it fell back to tail:pack, filterNot would delete a
                            // same-text partial native row and its consumption
                            // identity, so keep every non-first row untouched.
                            lastRows = if (lastRows.isEmpty()) listOf(row)
                                else if (existing != null) listOf(lastRows.first(), row) + lastRows.drop(1).filterNot { it.text == term }
                                else listOf(lastRows.first(), row) + lastRows.drop(1)
                            render(source, lastRows, "事务候选", event)
                        }
                        if (snapshot?.optString("revision") == revision) {
                            if (fuzzySuppressed != (source to event)) fuzzySuppressed = null
                            val extra = fuzzyRows(source, event)
                            if (extra.isNotEmpty()) {
                                lastRows = lastRows.take(3) + extra + lastRows.drop(3)
                                render(source, lastRows, "事务候选", event)
                            }
                            recallNativeSingles(source, event)
                        }
                    }
                }
            } finally {
                preview.cancel(false)
            }
            return
        }
        // Separate host-managed modes need a one-shot planning ticket. This is never
        // reached as a fallback from a failed native full-pinyin request above.
        val plan = command(JSONObject().put("command", "plan_host_candidates")
            .put("scope", scope).put("input", source).put("english", english || literalDraft), paint = false)
        val planned=events(plan).first{it.optString("event")=="pro_planned"};val ticket=planned.getString("ticket");val queries=planned.getJSONArray("queries")
        t9Source=source;val syllables=planned.optJSONArray("syllables")?:JSONArray()
        t9Rows=if(syllables.length()==0)emptyList()else listOf(ImeLiveRow("t9:","全部",revision))+(0 until syllables.length()).map{ImeLiveRow("t9:"+syllables.getString(it),syllables.getString(it),revision)}
        var work=CompletableFuture.completedFuture(emptyList<List<String>>())
        // Sequential bounded queries: the private decoder deliberately coalesces parallel jobs.
        for(i in 0 until queries.length()) {
            val query=queries.getString(i)
            work=work.thenCompose { accumulated ->
                if(closed.get()||event!=epoch.get())CompletableFuture.completedFuture(accumulated+listOf(emptyList<String>()))
                else decodeCurrent(event) {
                    // Fuzzy/initial queries may contribute whole sentences, but
                    // their preedit and consumed offsets belong to another string.
                    if (fullPinyinStrip(source) && !query.equals(source, ignoreCase = true)) decoder.decodeVariant(query)
                    else decoder.decode(query)
                }.handle { rows, error -> accumulated + listOf(when {
                    error != null -> emptyList()
                    query == source && fullPinyinStrip(source) -> rows
                    else -> rows.take(128)
                }) }
            }
        }
        val androidFull = androidFullProtocol && fullPinyinStrip(source)
        val primary = (0 until queries.length()).firstOrNull { queries.getString(it) == source }
        // Leading i/u/v have no standard full-pinyin syllable. The private decoder
        // repairs the spelling itself, but a synthetic decoder or an empty engine
        // answer must still yield a non-empty menu instead of hiding the strip.
        val repairAliases = if (!english && !t9Enabled && !literalDraft && !toolEditor &&
            initialPro.optString("scheme", "full") == "full")
            ImePinyinFallback.aliasSpellings(source) else emptyList()
        if (fullPinyinStrip(source) && primary != null) work = work.thenCompose { rows ->
            if (rows[primary].isEmpty() && repairAliases.isNotEmpty()) return@thenCompose CompletableFuture.completedFuture(rows)
            ImePinyinRecall.improve(source, rows[primary], { !closed.get() && event == epoch.get() }, decoder.wholeChoices(source, rows[primary])) { variant ->
                // Use the bounded, non-learning whole-word probe, never its preedit or offsets.
                decodeCurrent(event) { decoder.decodeCorrection(variant) }
            }.thenApply { improved -> rows.mapIndexed { i, values -> if (i == primary) decoder.rankSaved(source, improved) else values } }
        }
        val fallbackLane = primary ?: if (queries.length() > 0) 0 else null
        if (fallbackLane != null && repairAliases.isNotEmpty()) work = work.thenCompose { rows ->
            if (rows.getOrNull(fallbackLane)?.isNotEmpty() == true) return@thenCompose CompletableFuture.completedFuture(rows)
            var probe = CompletableFuture.completedFuture(emptyList<String>())
            for (alias in repairAliases) {
                probe = probe.thenCompose { found ->
                    if (found.isNotEmpty() || closed.get() || event != epoch.get() || source != raw)
                        CompletableFuture.completedFuture(found)
                    else decodeCurrent(event) { decoder.decodeVariant(alias) }.handle { values, error ->
                        if (error == null) values.orEmpty().filter { it.isNotEmpty() } else emptyList()
                    }
                }
            }
            probe.thenApply { found ->
                val extra = if (found.isEmpty()) ImePinyinFallback.fallbackCandidates(source) else found
                if (extra.isEmpty() || fallbackLane !in rows.indices) rows else rows.mapIndexed { i, values ->
                    if (i == fallbackLane) extra.distinct().take(16) else values
                }
            }
        }
        work.thenCompose { rows ->
            // Re-rank the verified page against the committed context tail. Pure
            // reordering on the decode lane from a cached context string: no editor
            // read, no extra actor hop, and the row set is never changed.
            val ranked = withContextRank(rows, primary)
            if (!fullPinyinStrip(source)) CompletableFuture.completedFuture(ranked to null)
            else ImePinyinRecall.fallback(source, ranked, { !closed.get() && event == epoch.get() }) { prefix ->
                decodeCurrent(event) { decoder.decodePrefix(prefix) }
            }.thenApply { ranked to it }
        }.whenComplete { resultRows,error ->
            if(closed.get()||event!=epoch.get()||error!=null)return@whenComplete
            val (rows, prefix) = resultRows
            enqueue {
                if(event!=epoch.get()||source!=raw)return@enqueue
                // The keystroke that scheduled this decode already verified and
                // published its editor snapshot. Re-reading the editor here would put
                // a main-thread round trip in front of every candidate page.
                if (publishedState.isEmpty()) pushState(captureDraft().wireState)
                if (event != epoch.get()) return@enqueue
                val date = candidateClock()
                val partial = if (fullPinyinStrip(source)) decoder.partialChoices(source).toMutableMap() else mutableMapOf()
                // Only the decoder's verified whole set can override a private
                // partial choice. Host publication alone does not prove consumption.
                if (primary != null) partial.keys.removeAll(decoder.wholeChoices(source, rows[primary]))
                if (prefix != null) prefix.characters.forEach { partial[it] = source.drop(prefix.consumeEnd) }
                // PR #1544 consumes the ticket before rejecting any query over
                // 16 rows. One common spelling must not lose its entire menu.
                val result = JSONArray()
                // The live decoder caps the first screen at FIRST_SCREEN_CANDIDATES
                // verified rows; publishing more would only reintroduce per-keystroke
                // verification cost. Remaining rows page by absolute native offset.
                val wireLimit = if (androidFullProtocol) ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES else 16
                val legacyPrefix = prefix?.takeUnless { androidFull }
                rows.forEachIndexed { i, values ->
                    val safeValues = if (i == primary) values.filter { it !in partial } else values
                    result.put(JSONArray(if (legacyPrefix == null) safeValues.take(wireLimit)
                        else if (i == fallbackLane) legacyPrefix.characters else emptyList()))
                }
                val publish = JSONObject().put("command","publish_pro").put("ticket",ticket).put("results",result).put("clock",date)
                if (androidFull) publish.put("android_full", true)
                if (androidFull && prefix != null) publish.put("prefix", JSONObject().put("consume_end", prefix.consumeEnd)
                    .put("characters", JSONArray(prefix.characters)))
                if (t9Enabled) {
                    val byWord = mutableMapOf<String, String>()
                    rows.forEachIndexed { i, words ->
                        val query = queries.getString(i)
                        if (ImeChineseCodes.t9(query) == source.replace("'", "")) {
                            words.forEach { byWord.putIfAbsent(it, query) }
                        }
                    }
                    readings = source to byWord
                }
                val overflow = if (primary != null && planned.optBoolean("host_tail_allowed") && prefix == null &&
                    !english && !t9Enabled && !literalDraft && !toolEditor && initialPro.optString("scheme", "full") == "full")
                    rows[primary].filter { it.isNotEmpty() && it != source && it.length <= 4096 && it !in partial }.distinct()
                else emptyList()
                command(publish, tolerate = true, candidateEvent = event, partial = partial, overflow = overflow,
                    prefixOnly = legacyPrefix != null, allowRanges = planned.optBoolean("host_tail_allowed"))
                // Ordinary (non-literal) nine-key taps must never degrade to a
                // bare digit string: if the host/Rime lanes returned no Han,
                // fall back to the local nine-key dictionary (exact code, then
                // the longest matching prefix) so e.g. 64426 still offers 汉字.
                // Actively-literal digit drafts never reach this branch: query()
                // keeps them pure above, and literalDraft excludes them here.
                if (t9Enabled && !literalDraft && source.isNotEmpty() && source.all { it in '0'..'9' } && rows.flatMap { it }.none { w -> w.any(::isPinyinHan) }) {
                    val han = localT9Han(source)
                    if (han.isNotEmpty()) {
                        t9Rows = emptyList()
                        lastRows = han.mapIndexed { i, text -> ImeLiveRow("t9local:$i", text, revision) }
                        render(source, lastRows, "", event)
                    } else if(event==epoch.get() && t9Rows.isNotEmpty() && raw==t9Source){lastRows=lastRows+t9Rows.map{it.copy(revision=revision)};render(raw,lastRows,"事务候选 · 音节筛选",event)}
                } else if(event==epoch.get() && t9Rows.isNotEmpty() && raw==t9Source){lastRows=lastRows+t9Rows.map{it.copy(revision=revision)};render(raw,lastRows,"事务候选 · 音节筛选",event)}
            }
        }
    }
    private fun drain(event: Long, valid: () -> Boolean = { true }, toolResult: String? = null, glideCommit: Boolean = false, continuation: Pair<String, String>? = null, afterCommit: (() -> Unit)? = null) {
        val grant = call("take", "").optJSONObject("write") ?: return
        var receipt: ImeLiveReceipt? = null
        try {
            writerOwner.beginWrite()
            val execution = try { port.execute(grant) { snapshot ->
                (!toolEditor || toolResult == grant.getString("text")) &&
                    !closed.get() && event == focus.get() && valid() && JSONObject(native("claim", handle, JSONObject().put("token", grant.getJSONObject("token")).put("state", snapshot.state).put("grant",grant).toString())).optBoolean("ok", false)
            } } catch (error: Throwable) { writerOwner.endWrite(); throw error }
            receipt = execution.whenComplete { value, error ->
                // Also observes receipts arriving after timeout/close; no renderer is involved.
                if (error != null || value == null || value.outcome == "outcome_unknown") quarantine()
                writerOwner.endWrite()
            }.get(2, TimeUnit.SECONDS)
        } catch (_: Exception) { quarantine() }
        val outcome = receipt?.outcome ?: "outcome_unknown"
        if (outcome == "outcome_unknown") quarantine()
        var consumed = false
        try {
            check(outcome != "applied" || receipt?.snapshot != null) { "state_unconfirmed" }
            receipt?.snapshot?.let { knownDocumentRevision = it.state.getString("document_revision"); pushState(it) }
            val ack = command(JSONObject().put("command", "ack_host_write").put("token", grant.getJSONObject("token")).put("outcome", outcome), tolerate = true, paint = false, revoked = closed.get() || event != focus.get())
            check(events(ack).none { it.optString("event") == "rejected" } && events(ack).any {
                val token = it.optJSONObject("token")
                val expected = grant.getJSONObject("token")
                it.optString("event") == "acked" && it.optString("outcome") == outcome &&
                    token != null && token.length() == expected.length() &&
                    expected.keys().asSequence().all { key -> token.opt(key) == expected.get(key) }
            }) { "ack_unconfirmed" }
            consumed = events(ack).any { it.optString("event") == "acked" && it.optJSONObject("consumed") != null }
        } catch (error: Throwable) { quarantine(); throw error }
        if (outcome == "outcome_unknown") { blocked = true; render(raw, emptyList(), "无法确认是否已写入，请检查文本并重新聚焦；不会自动重试"); return }
        if (outcome != "applied" || event != focus.get()) { if(deleteGestureWriting)deleteGestureActive=false; render(raw, emptyList(), "输入目标已变化，请重新聚焦"); return }
        val snapshot = receipt?.snapshot ?: run { if(deleteGestureWriting)deleteGestureActive=false; return }
        if (toolEditor && toolResult != null) {
            // The panel owns no host range to undo. Retire its source only after ACK.
            raw = ""; draftCursor = -1; samples.clear(); lastRows = emptyList()
            refresh(snapshot, paint = false)
            aiStatus = "已发送"
            render(raw, lastRows, ""); paintStudio()
            return
        }
        if (clearFieldWriting) {
            if(clearFieldRestoring){refresh(snapshot);render(raw,emptyList(),"已精确恢复文本与选区");return}
            val armed=command(JSONObject().put("command","arm_clear_field"),tolerate=true,paint=false)
            if(events(armed).none{it.optString("event")=="rejected"}){lastRows=listOf(ImeLiveRow("clear_recall","撤销清空（15秒）",revision));render(raw,lastRows,"已清空；新输入/切框后恢复失效")}
            return
        }
        if (deleteGestureWriting) {
            if (touchDeleteLease != null) touchDeleteLease = snapshot.lease(event)
            val armed=command(JSONObject().put("command","arm_delete_gesture"),tolerate=true,paint=false)
            if(events(armed).any { it.optString("event")=="rejected" }) { deleteGestureActive=false;render(raw,emptyList(),"恢复凭据校验失败") }
            return
        }
        if (learning && !english && !toolEditor) {
            val text = grant.optString("text")
            val word = if (grant.getString("kind") == "commit" && receipt.replaced.isEmpty() &&
                RimePrediction.word(text) && snapshot.before.endsWith(text)) text else ""
            if (contextEnabled && word.isNotEmpty() && previousWord.isNotEmpty() && snapshot.before.endsWith(previousWord + word)) {
                runCatching { decoder.recordPair(previousWord, word) }
            }
            previousWord = word
        }
        if(grant.getString("kind")=="commit"){committedInk=ink;ink=emptyList(); if (consumed) afterCommit?.invoke()}
        if(grant.getString("kind")=="undo")ink=committedInk
        translationPreview=null;translationTicket="";paintStudio()
        if (grant.getString("kind") in listOf("punctuation","cursor","suggestion")) { raw="";lastRows=emptyList();refresh(snapshot);predict(snapshot) }
        else if (grant.getString("kind") == "delete") { raw="";refresh(snapshot);predict(snapshot) }
        else if (grant.getString("kind") == "undo") {
            literalDraft=committedLiteral
            command(JSONObject().put("command", "restore_undo_editing").put("document_revision", snapshot.state.getString("document_revision"))
                .put("selection", snapshot.state.getJSONObject("selection")).put("before", if (contextEnabled) snapshot.before else "").put("after", if (contextEnabled) snapshot.after else ""))
        } else {
            committedLiteral=literalDraft||english
            raw = if (grant.getString("kind") == "commit")
                retireLocalDraft(raw, grant.getInt("consume_end"), localDocument)
            else retireLocalDraft(raw, grant.getInt("consume_end"), false)
            // The old cursor was measured in the pre-commit spelling. The remaining
            // tail is a new draft, so subsequent edits must start at its end.
            draftCursor = -1
            if (raw.isEmpty()) samples.clear()
            if (raw.isNotEmpty() && consumed) {
                // Applied ACK retires the old candidate snapshot. Rebase on the
                // verified editor read-back before decoding the unconsumed tail.
                // Do not advance past a key already admitted behind this ACK.
                // Its own FIFO edit will supersede this tail by source/revision.
                refresh(snapshot)
                query(epoch.get(), preferredTail = continuation?.takeIf { it.first == raw }?.second)
                paintStudio()
                return
            }
            val armed = command(JSONObject().put("command", "arm_undo_commit").put("token", grant.getJSONObject("token"))
                .put("document_revision", snapshot.state.getString("document_revision")).put("selection", snapshot.state.getJSONObject("selection")).put("replaced_text", receipt.replaced), tolerate = true)
            undoArmed = events(armed).any { it.optString("event") == "undo_armed" }
            lastRows = emptyList(); render(raw, lastRows, "已上屏；紧接退格可恢复编辑")
            // Selection replacements and glide corrections reserve backspace for exact undo.
            if (raw.isEmpty() && receipt.replaced.isEmpty() && !glideCommit) predict(snapshot)
        }
        paintStudio()
    }
    private fun deleteNow(snapshot: ImeLiveSnapshot, valid: () -> Boolean = { true }) {
        if (!valid()) return
        raw="";samples.clear();refresh(snapshot)
        command(JSONObject().put("command","delete_backward"))
        drain(focus.get(),valid)
    }
    /** Contextual re-rank of one query page; keeps the page identity and ordering contract. */
    private fun withContextRank(rows: List<List<String>>, primary: Int?): List<List<String>> {
        val context = contextWindow
        if (!contextEnabled || primary == null || context.isEmpty() || primary !in rows.indices) return rows
        val ranked = runCatching { decoder.rankContext(context, rows[primary]) }.getOrDefault(rows[primary])
        if (ranked === rows[primary] || ranked == rows[primary]) return rows
        return rows.toMutableList().also { it[primary] = ranked }
    }
    private fun predict(known: ImeLiveSnapshot? = null) {
        paintStudio()
        // Next-word prediction reads committed text; a field that may not use it gets no
        // clipboard suggestion either, because both expose the surrounding document.
        if (!contextEnabled) {
            // Drop rows a previous composition left behind instead of showing candidates
            // that were derived from text this field must not use.
            if (lastRows.isNotEmpty()) { lastRows = emptyList(); render(raw, lastRows, "事务输入就绪") }
            return
        }
        val request = ++predictionRequest
        if(initialPro.optBoolean("clipboard_auto",false) && clipboardEnabled && recommendClipboard()) return
        if (!decoder.predictionsEnabled || toolEditor) return
        // Next-word prediction reads the snapshot this session just verified (commit
        // ACK or draft refresh) instead of re-entering the editor main thread.
        val snapshot = known ?: cachedSnapshot()
        remember(snapshot)
        val dictionary = JSONArray()
        RimePrediction.contextKey(snapshot.before)?.let { key ->
            RimePrediction.continuations(key).forEachIndexed { i, word ->
                dictionary.put(JSONObject().put("left",key).put("next",word).put("weight",95 - i * 12))
            }
        }
        // Grammar-driven continuations are offered to the native reranker too, so
        // 「的/地/得」 and verb-object tails compete with its model instead of only
        // being appended locally. The frame stays inside the 16-row wire budget.
        RimePrediction.structural(snapshot.before).forEach { (key, word, score) ->
            if (dictionary.length() < 16)
                dictionary.put(JSONObject().put("left", key).put("next", word).put("weight", score.toInt()))
        }
        val event = epoch.get()
        val response = command(JSONObject().put("command","predict_next").put("scope",scope)
            .put("dictionary",dictionary).put("limit",6), tolerate=true)
        val actor = events(response).filter { it.optString("event") == "predicted" }.flatMap {
            val list = it.getJSONArray("candidates")
            List(list.length()) { i -> list.getJSONObject(i).getString("text") }
        }
        val before = snapshot.before
        val version = revision
        val personal = if (contextEnabled && learning && !english && !toolEditor && before.lastOrNull() in '一'..'鿿')
            runCatching { decoder.personalNext(before) }.getOrDefault(emptyList()) else emptyList()
        val englishRows = if (english) RimePrediction.EnglishRows(before, actor) else null
        fun publish(rime: List<String>) {
            val merged = englishRows?.withSupplement(rime)
                ?: RimePrediction.next(before, actor, rime, personal)
            val visible = if (traditional && !english) RimePrediction.traditionalRows(merged, native) else merged
            lastRows = visible.map { ImeLiveRow("prediction", it, version) }
            render(raw,lastRows,if(lastRows.isEmpty()) "事务输入就绪" else "下一词建议", event)
        }
        publish(emptyList())
        if (englishRows?.needsSupplement == false) return
        // A late or empty Rime result must not erase local suggestions or a newer draft.
        // The guard used to require the identical list object, which the actor's
        // own state frame (inside command()) could replace before the async
        // result landed, silently dropping the Rime rows. Rows that are empty
        // or purely predictions of this request are safe to supersede.
        if (before.isNotEmpty()) runCatching { decoder.predict(before) }.getOrNull()?.whenComplete { values, error ->
            if (error == null && !values.isNullOrEmpty() && event == epoch.get()) enqueue {
                if (request == predictionRequest && event == epoch.get() && revision == version &&
                    raw.isEmpty() && lastRows.all { it.id == "prediction" }) publish(values)
            }
        }
    }
    private fun call(op: String, payload: String): JSONObject {
        val reply = JSONObject(native(op, handle, payload))
        if (!reply.optBoolean("ok")) error("native_${reply.optString("error", "failed")}")
        return reply
    }
    private fun fullPinyinStrip(source: String) = decoder.fullPinyinRecall && !english && !t9Enabled &&
        !literalDraft && !toolEditor && ImePinyinRecall.isSpelling(source)

    private fun visibleTypingRow(row: ImeLiveRow) = !fullPinyinStrip(raw) || ImePinyinRecall.showCandidate(raw, row.text)
    private fun visibleTypingRow(row: ImeLiveRow, strip: Boolean) = !strip || ImePinyinRecall.showCandidate(raw, row.text)

    private fun candidateClock(): JSONObject {
        val clock = java.util.GregorianCalendar()
        return JSONObject().put("year", clock.get(java.util.Calendar.YEAR)).put("month", clock.get(java.util.Calendar.MONTH) + 1)
            .put("day", clock.get(java.util.Calendar.DAY_OF_MONTH)).put("hour", clock.get(java.util.Calendar.HOUR_OF_DAY))
            .put("minute", clock.get(java.util.Calendar.MINUTE))
    }

    private fun command(command: JSONObject, tolerate: Boolean = false, paint: Boolean = true, revoked: Boolean = false,
                        candidateEvent: Long? = null, partial: Map<String, String> = emptyMap(),
                        overflow: List<String> = emptyList(), prefixOnly: Boolean = false, allowRanges: Boolean = false, preferredTail: String? = null): JSONObject {
        if (closed.get() && !revoked) error("closed")
        check(request < Long.MAX_VALUE)
        val frame = JSONObject().put("version", 1).put("request", (++request).toString()).put("command", command)
        val response = JSONObject(call(if (revoked) "dispatch_revoked" else "dispatch", frame.toString()).getString("response"))
        val responseEvents = events(response)
        if (responseEvents.any { it.optString("event") == "state" && it.optString("phase") == "outcome_unknown" }) quarantine()
        for (event in responseEvents) {
            if (event.optString("event") == "state") {
                scope = event.getJSONObject("scope")
                val snapshot = event.optJSONObject("snapshot")
                if (snapshot != null) {
                    revision = snapshot.getString("revision"); raw = snapshot.getJSONObject("raw").getString("text")
                    if(raw.isEmpty())draftCursor=-1
                    if (!paint) continue
                    val nativeCandidates = snapshot.getJSONArray("candidates")
                    val providerRows = (0 until nativeCandidates.length()).map { nativeCandidates.getJSONObject(it) }
                    val strip = fullPinyinStrip(raw)
                    val orderedRows = if (strip) ImeChineseCandidateOrder.nativeMenu(raw, providerRows) else providerRows
                    // Promote only a fresh full-span grant for the original sentence suffix.
                    val displayRows = if (strip && preferredTail != null) orderedRows.sortedByDescending {
                        it.optString("text") == preferredTail && it.optInt("consume_end", -1) == raw.length
                    } else orderedRows
                    val candidates = JSONArray(displayRows)
                    val nativeScroll = command.optString("command") == "query_native_candidates" && candidateEvent != null &&
                        responseEvents.none { it.optString("event") == "rejected" }
                    val cachedRows = if (displayRows != providerRows || nativeScroll && displayRows.size > 6) displayRows.map {
                        ImeLiveRow(it.getString("id"), it.getString("text"), revision, consumeEnd = it.optInt("consume_end", -1))
                    } else null
                    val rows = mutableListOf<ImeLiveRow>()
                    val count = if (candidates.length() > 6) 6 else candidates.length()
                    for (i in 0 until count) rows.add(ImeLiveRow(candidates.getJSONObject(i).getString("id"), candidates.getJSONObject(i).getString("text"), revision, command.optString("command") == "publish_handwriting",
                        consumeEnd = candidates.getJSONObject(i).optInt("consume_end", -1)))
                    val original = ImeLiveRow("0", raw, revision)
                    if (snapshot.getString("preferred") == "0") rows.add(0, original) else rows.add(original)
                    if (paint) {
                        val published = if (overflow.isEmpty() && !prefixOnly) emptySet() else
                            (0 until candidates.length()).mapTo(hashSetOf()) { candidates.getJSONObject(it).getString("text") }
                        val ranges = if (allowRanges && candidateEvent != null && command.optString("command") == "publish_pro" &&
                            responseEvents.none { it.optString("event") == "rejected" }) remainingRanges(raw, overflow.filterNot { it in published }, strip) else emptyList()
                        candidatePage = when {
                            nativeScroll -> CandidatePage(revision, candidateEvent ?: epoch.get(), focus.get(), 1,
                                nativeRows = cachedRows?.takeIf { it.size > 6 },
                                nativeIds = providerRows.mapTo(hashSetOf()) { it.getString("id") })
                            candidates.length() > 6 -> CandidatePage(revision, candidateEvent ?: epoch.get(), focus.get(), 1, ranges, cachedRows)
                            candidateEvent != null && ranges.isNotEmpty() -> CandidatePage(revision, candidateEvent, focus.get(), 0, ranges)
                            else -> null
                        }
                        lastRows = if (raw.isEmpty() && candidates.length() == 0) emptyList()
                            else if (candidates.length() > 6) {
                                val first = rows.filter { it.id != "0" }.take(6)
                                if (snapshot.getString("preferred") == "0") listOf(original) + first else first + original
                            } else rows.distinctBy { it.id }
                        if (strip) lastRows = lastRows.filter { visibleTypingRow(it, strip) }
                        // A bare nine-key digit string is a code, not output:
                        // never expose row 0 (raw digits) as a candidate.
                        if (t9DigitDraft()) lastRows = lastRows.filterNot { it.id == "0" && it.text == raw }
                        // Publish the new revision once. Exposing the native prefix
                        // first would briefly arm a host commit for a local edit.
                        if (partial.isNotEmpty() && candidateEvent == epoch.get() &&
                            responseEvents.none { it.optString("event") == "rejected" }) {
                            val wholeLabels = if (prefixOnly || command.optString("command") == "publish_pro") emptySet() else providerRows
                                .filter { it.optInt("consume_end", -1) == raw.length }
                                .mapTo(hashSetOf()) { it.getString("text") }
                            val choices = partial.filterKeys { it !in wholeLabels && (!prefixOnly || it in published) }
                            val local = segmentRows(raw, choices, emptyList())
                            lastRows = if (prefixOnly) local else lastRows.filterNot { it.text in choices } + local
                        }
                        // Retire old commit handles immediately. Only the display snapshot
                        // survives until publish_pro supplies the new menu and spelling.
                        if (command.optString("command") == "edit_composition" && raw.isNotEmpty()) {
                            val suffix = raw.drop(ImeChineseCandidateOrder.prefixEnd(raw))
                            val continuing = !english && !literalDraft && rendered.draft.isNotEmpty() &&
                                (ImePinyinRecall.isSpelling(suffix) || (t9Enabled && suffix.isNotEmpty() && suffix.all { it in '2'..'9' }))
                            if ((if (suffix == raw) strip else fullPinyinStrip(suffix)) || continuing) continue
                        }
                        if (!blocked) render(raw, lastRows, "事务候选", candidateEvent)
                    }
                }
            }
        }
        if (!tolerate && events(response).any { it.optString("event") == "rejected" }) error("core_rejected")
        return response
    }
    private fun events(response: JSONObject): List<JSONObject> { val array = response.getJSONArray("events"); return (0 until array.length()).map { array.getJSONObject(it) } }
    private fun destroyNative() {
        if (handle.isEmpty()) return
        repeat(3) { runCatching { JSONObject(native("destroy",handle,"")) }.getOrNull()?.let { reply ->
            if (reply.optBoolean("ok",false) || reply.optString("error") == "destroyed") { handle=""; return }
        } }
        error("cleanup_unconfirmed")
    }
    private fun enqueue(skipped: () -> Unit = {}, action: () -> Unit) = synchronized(admission) {
        tail = null
        submitActor(skipped, action)
    }

    private fun submitActor(skipped: () -> Unit, action: () -> Unit) {
        if (closed.get()) { skipped(); return }
        pending.incrementAndGet()
        try { worker.execute {
            try { if (!closed.get() && !blocked) action() else skipped() }
            catch (error: Throwable) {
                android.util.Log.w("OpenLessIme", "actor event failed: ${error.javaClass.simpleName}; blocked=$blocked")
                if(!blocked && error.message=="editor_unverifiable") safeExit("编辑器不再支持事务输入，已切回基础输入；本次及排队按键未执行，请重试")
                else render(raw, emptyList(), if (blocked) "结果未知，请重新聚焦；不会自动重试" else "输入未完成，请重试或收起工具恢复基础输入")
            }
            finally { pending.decrementAndGet() }
        } } catch (_: java.util.concurrent.RejectedExecutionException) { pending.decrementAndGet(); skipped() }
    }
}
