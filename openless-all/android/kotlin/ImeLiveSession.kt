package com.openless.app

import org.json.JSONObject
import org.json.JSONArray
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/** UI-independent integration model. NativeWrite never leaves this model/real editor port. */
data class ImeLetterBounds(val key:Char,val left:Int,val top:Int,val right:Int,val bottom:Int)
data class ImeLiveSnapshot(val state: JSONObject, val before: String, val after: String)
data class ImeLiveReceipt(val outcome: String, val snapshot: ImeLiveSnapshot?, val replaced: String)
data class ImeLiveRow(val id: String, val text: String, val revision: String)
data class ImeStudioState(val raw:String,val source:String,val target:String,val preview:String?,val status:String,val ink:List<List<Pair<Float,Float>>>,val aiSource:String="",val aiPreview:String="",val aiStatus:String="",val aiSelection:Boolean=false,val aiBusy:Boolean=false)
interface ImeLivePort {
    fun capture(): CompletableFuture<ImeLiveSnapshot?>
    fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt>
    fun legacyBackspace(): CompletableFuture<Unit>
}
class ImeDecodedRows(rows: List<String>, val evidence: List<JSONObject?>) : ArrayList<String>(rows)
interface ImeLiveDecoder {
    fun decode(raw: String): CompletableFuture<List<String>>
    fun decodeIncremental(raw: String, enabled: Boolean): CompletableFuture<List<String>> = decode(raw)
    fun predict(before: String): CompletableFuture<List<String>> = CompletableFuture.completedFuture(emptyList())
}
/** Session barrier, independent of renderer lifetime. Never wait for the UI thread. */
class ImeWriterOwner {
    private var closing = 0
    private var inFlight = 0
    private var unknown = false
    val blocked: Boolean @Synchronized get() = closing > 0 || inFlight > 0 || unknown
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
    private val render: (String, List<ImeLiveRow>, String) -> Unit,
    private val exited: () -> Unit,
    private val learning: Boolean = false,
    private val calibration: Boolean = false,
    private val english: Boolean = false,
    private val proConfig: String = "{}",
    private val studio: (ImeStudioState)->Unit = {},
    private val cloudTranslate: ((String,String)->String)? = null,
    private val cloudAi: ((String,String)->String)? = null,
    private val clipboardHistory: ()->JSONArray = {JSONArray()},
    private val writerOwner: ImeWriterOwner = ImeWriterOwner()
) {
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "OpenLessImeLive").apply { isDaemon = true } }
    private val budget = Semaphore(32)
    private val closed = AtomicBoolean(false)
    private val drained = CompletableFuture<Unit>()
    private fun quarantine() { blocked = true; writerOwner.quarantine() }
    private val epoch = AtomicLong(0) // candidate-request sequence, not a write revocation
    private val focus = AtomicLong(0) // native editor/cursor revocation only
    private val pending = AtomicLong(0)
    @Volatile var blocked: Boolean = false; private set
    @Volatile private var handle = ""
    @Volatile private var raw = ""
    @Volatile var draftCursor = -1; private set
    @Volatile private var lastSpaceAt = 0L
    @Volatile var doubleSpaceEnabled = false
    var autoSpaceLetters = false
    var autoSpaceDigits = false
    fun configureUx(doubleSpace: Boolean, letters: Boolean, digits: Boolean) {
        doubleSpaceEnabled=doubleSpace;autoSpaceLetters=letters;autoSpaceDigits=digits
        enqueue { command(JSONObject().put("command","configure_ux").put("auto_space_letters",letters).put("auto_space_digits",digits),paint=false) }
    }
    fun repaint() { enqueue { render(raw,lastRows,"事务候选") } }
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
        cancelTouch()
        enqueue {
            lastSpaceAt=0
            val snapshot=capture()
            if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";samples.clear();draftCursor=-1;refresh(snapshot)}
            else draftCursor=position.coerceIn(0,raw.codePointCount(0,raw.length))
            render(raw,lastRows,"草稿光标已移动")
            query(event,false)
        }
    }
    private fun editDraft(snapshot: ImeLiveSnapshot, text: String, delete: Boolean = false) {
        val count = raw.codePointCount(0,raw.length)
        val pos = if(draftCursor < 0) count else draftCursor.coerceIn(0,count)
        val remove = if(delete && pos > 0) 1 else 0
        // One revision per ordinary tail tap: a redundant refresh would revoke the
        // collector's previous evidence before the append is observed.
        if (!delete && pos == count && raw.length < 64 && text.length == 1 && text[0] in 'a'..'z') {
            raw += text; draftCursor = -1; refresh(snapshot); return
        }
        refresh(snapshot)
        draftCursor = if(pos == count) -1 else pos-remove+text.codePointCount(0,text.length)
        command(JSONObject().put("command","edit_composition").put("position",pos).put("delete_before",remove).put("text",text))
    }
    private fun formulaDraft(value: String) = value.any { it in '0'..'9' } && value.all { it in "0123456789.+-*/()=" }
    private var request = 0L
    private var scope = JSONObject()
    private var revision = "0"
    private var t9Rows: List<ImeLiveRow> = emptyList()
    private var t9Source = ""
    private val initialPro = runCatching { JSONObject(proConfig) }.getOrElse { JSONObject() }
    private var traditional = initialPro.optBoolean("traditional",false)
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
    fun generateAi(operation:String){if(blocked||!aiEnabled||operation !in listOf("ask","polish","expand","outline"))return;enqueue{
        if(aiBusy)return@enqueue
        refresh(capture());val generation=aiGeneration.get();val focused=focus.get()
        val result=command(JSONObject().put("command","plan_ai").put("scope",scope).put("operation",operation),paint=false,tolerate=true)
        val queued=events(result).firstOrNull{it.optString("event")=="ai_queued"}
        if(queued==null){aiStatus="请选择文字或先输入草稿（最多1024字）";paintStudio();return@enqueue}
        val ticket=queued.getString("ticket");aiExpiry=translationTimer.schedule({enqueue{if(generation==aiGeneration.get()){resetAi();aiStatus="预览已过期；原文保留";command(JSONObject().put("command","cancel_ai"),paint=false,tolerate=true);paintStudio()}}},60,TimeUnit.SECONDS);aiSource=queued.getString("source");aiSelection=queued.getBoolean("selection");aiBusy=true;aiStatus="生成中；不会自动写入";paintStudio()
        val frame=JSONObject().put("version",1).put("request",(++request).toString()).put("command",JSONObject().put("command","claim_ai").put("ticket",ticket)).toString()
        CompletableFuture.supplyAsync{val reply=JSONObject(cloudAi?.invoke(handle,frame)?:error("provider_unavailable"));if(reply.optBoolean("ok"))reply.optString("value").takeIf{it.isNotEmpty()}else null}.whenComplete{value,error->enqueue{
            if(generation!=aiGeneration.get()||focused!=focus.get())return@enqueue
            aiBusy=false;call("state",capture().state.toString())
            val response=command(JSONObject().put("command","publish_ai").put("ticket",ticket).put("text",if(error==null&&value!=null)value else JSONObject.NULL),paint=false,tolerate=true)
            if(events(response).any{it.optString("event")=="ai_preview"}&&value!=null&&error==null){aiTicket=ticket;aiPreview=value;aiStatus="仅预览（含生成60秒有效）；插入保留选区原文，替换覆盖选区"}else{aiExpiry?.cancel(false);aiExpiry=null;aiTicket="";aiPreview="";aiStatus="生成失败或已过期；原文保留"};paintStudio()
        }}
    }}
    fun applyAi(replace:Boolean){if(blocked||!aiEnabled)return;enqueue{
        if(aiTicket.isEmpty()||aiPreview.isEmpty()||replace&&!aiSelection)return@enqueue
        call("state",capture().state.toString());val ticket=aiTicket;aiExpiry?.cancel(false);aiExpiry=null;aiTicket="";aiPreview=""
        val response=command(JSONObject().put("command","apply_ai").put("ticket",ticket).put("action",if(replace)"replace" else "insert"),paint=false,tolerate=true)
        aiStatus=if(events(response).any{it.optString("event")=="rejected"})"结果已过期，未写入" else "已请求一次事务写入";paintStudio();drain(focus.get())
    }}
    val translationEnabled:Boolean get()=initialPro.optBoolean("translation",false)
    val handwritingEnabled:Boolean get()=initialPro.optBoolean("handwriting",false)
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
    private fun paintStudio(){studio(ImeStudioState(raw,sourceLanguage,targetLanguage,translationPreview,translationStatus,ink,aiSource,aiPreview,aiStatus,aiSelection,aiBusy))}
    fun adoptTranslationSource(){if(blocked)return;val event=invalidate();enqueue{val row=lastRows.firstOrNull{!it.id.contains(":")&&it.id!="prediction"&&it.id!="glide"}?:return@enqueue;if(row.revision!=revision)return@enqueue;raw=row.text;literalDraft=true;refresh(capture());query(event)}}
    fun cycleTranslationLanguage(source:Boolean){if(blocked)return;enqueue{val values=listOf("zh","en","ja","ko");if(source)sourceLanguage=values[(values.indexOf(sourceLanguage)+1)%4]else targetLanguage=values[(values.indexOf(targetLanguage)+1)%4];queueTranslation()}}
    fun cancelTranslation(){translationPaused=true;translationGeneration.incrementAndGet();translationJob?.cancel(false);translationPreview=null;translationTicket="";translationStatus="已取消，原文保留";paintStudio();enqueue{command(JSONObject().put("command","cancel_translation"),paint=false)}}
    fun commitTranslation(){if(blocked)return;enqueue{if(translationPreview==null)return@enqueue;call("state",capture().state.toString());val result=command(JSONObject().put("command","commit_translation").put("ticket",translationTicket),tolerate=true);if(events(result).none{it.optString("event")=="rejected"})drain(focus.get())}}
    fun recognizeInk(value:List<List<Pair<Float,Float>>>){if(blocked||!handwritingEnabled||value.size>32||value.any{it.size>256}||value.sumOf{it.size}>4096)return;val copied=value.map{it.toList()};invalidate();enqueue{
        val snapshot=capture();if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";ink=emptyList()}
        refresh(snapshot)
        if(copied.isEmpty()){command(JSONObject().put("command","clear_handwriting"));ink=emptyList();paintStudio();return@enqueue}
        val strokes=JSONArray();copied.forEach{s->val points=JSONArray();s.take(256).forEach{points.put(JSONObject().put("x",it.first).put("y",it.second))};strokes.put(points)}
        val result=command(JSONObject().put("command","recognize_handwriting").put("scope",scope).put("ink",JSONObject().put("strokes",strokes)).put("external",false),tolerate=true)
        if(events(result).none{it.optString("event")=="rejected"})ink=copied;paintStudio()
    }}
    private fun queueTranslation(){
        translationPaused=false
        if(translationEnabled)command(JSONObject().put("command","cancel_translation"),paint=false,tolerate=true)
        translationJob?.cancel(false);val generation=translationGeneration.incrementAndGet();translationPreview=null;translationTicket=""
        if(!translationEnabled||raw.isEmpty()||raw.codePointCount(0,raw.length)>1024||sourceLanguage==targetLanguage){translationStatus=if(sourceLanguage==targetLanguage)"请选择不同语言" else "";paintStudio();return}
        val plan=command(JSONObject().put("command","plan_translation").put("scope",scope).put("source",sourceLanguage).put("target",targetLanguage),paint=false,tolerate=true)
        val event=events(plan).firstOrNull{it.optString("event")=="translation_queued"}?:return
        val ticket=event.getString("ticket");val source=raw;val focused=focus.get();translationStatus="等待翻译（350ms防抖）";paintStudio()
        translationJob=translationTimer.schedule({enqueue{
            if(generation!=translationGeneration.get()||source!=raw||focused!=focus.get()||translating)return@enqueue
            call("state",capture().state.toString());val frame=JSONObject().put("version",1).put("request",(++request).toString()).put("command",JSONObject().put("command","claim_translation").put("ticket",ticket)).toString()
            translating=true;translationStatus="翻译中";paintStudio()
            CompletableFuture.supplyAsync{
                if(initialPro.optBoolean("translation_cloud",false)){
                    val result=JSONObject(cloudTranslate?.invoke(handle,frame)?:error("provider_unavailable"));if(result.optBoolean("ok"))result.optString("value").takeIf{it.isNotEmpty()}else null
                }else{val result=JSONObject(native("translate_local",handle,frame));if(result.optBoolean("ok")&&!result.isNull("text"))result.getString("text")else null}
            }.whenComplete{value,error->translating=false;enqueue{
                if(generation!=translationGeneration.get()||source!=raw||focused!=focus.get()){if(raw.isNotEmpty()&&!translationPaused)queueTranslation();return@enqueue}
                call("state",capture().state.toString())
                val result=command(JSONObject().put("command","publish_translation").put("ticket",ticket).put("text",if(error==null&&value!=null)value else JSONObject.NULL),tolerate=true,paint=false)
                if(events(result).any{it.optString("event")=="translation_preview"}){translationTicket=ticket;translationPreview=value;translationStatus=if(value==null)"翻译不可用，原文保留" else "译文仅预览，点击上屏"}else{translationStatus="译文已过期，原文保留"};paintStudio()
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
    fun clearField(restore: Boolean = false) {
        val event=invalidate()
        enqueue {
            if (blocked) return@enqueue
            if (!restore) refresh(capture()) else call("state",capture().state.toString())
            val hadDraft=raw.isNotEmpty()
            if(hadDraft&&!restore){clearDraftCursor=draftCursor;clearDraftLiteral=literalDraft}
            val result=command(JSONObject().put("command",if(restore)"restore_clear_field" else "clear_field"),tolerate=true,paint=false)
            if(events(result).any{it.optString("event")=="rejected"}){render(raw,emptyList(),"清空/恢复凭据不可用");return@enqueue}
            if(restore&&raw.isNotEmpty()){draftCursor=clearDraftCursor;literalDraft=clearDraftLiteral;query(event,false);paintStudio();return@enqueue}
            if(hadDraft && !restore){raw="";samples.clear();ink=emptyList();literalDraft=false;draftCursor=-1;lastRows=listOf(ImeLiveRow("clear_recall","撤销清空草稿（15秒）",revision));render(raw,lastRows,"已清除拼音草稿，未修改宿主");paintStudio();return@enqueue}
            clearFieldWriting=true;clearFieldRestoring=restore
            try { drain(focus.get()) } finally { clearFieldWriting=false;clearFieldRestoring=false }
        }
    }
    private var undoArmed = false
    private var deleteGestureActive = false
    private var deleteGestureWriting = false
    private var deleteGestureEnded = false
    fun deleteGesture(steps: Int, finished: Boolean = false, recall: Boolean = false) {
        if (blocked) return
        invalidate()
        enqueue {
            if (raw.isNotEmpty()) { render(raw,lastRows,"请先确认草稿再选删"); return@enqueue }
            if (recall && !deleteGestureActive) { render(raw,emptyList(),"恢复凭据已失效"); return@enqueue }
            if (!deleteGestureActive || (deleteGestureEnded && !recall)) { refresh(capture()); deleteGestureActive = true; deleteGestureEnded=false }
            else call("state", capture().state.toString())
            val result = command(JSONObject().put("command","delete_gesture").put("steps",if(recall)0 else steps.coerceIn(0,128)).put("words",true),tolerate=true,paint=false)
            if (events(result).any { it.optString("event")=="rejected" }) { deleteGestureActive=false;render(raw,emptyList(),"选删锚点已失效");return@enqueue }
            deleteGestureWriting=true
            try { drain(focus.get()) } finally { deleteGestureWriting=false }
            deleteGestureEnded=finished
            if(!blocked && deleteGestureActive) { lastRows=listOf(ImeLiveRow("delete_recall","恢复选删",revision));render(raw,lastRows,if(finished)"选删已完成；新输入后恢复失效" else "左滑扩大 · 右拉恢复 · 下滑全恢复") }
        }
    }
    private var knownDocumentRevision = ""
    @Volatile private var lastRows: List<ImeLiveRow> = emptyList()
    private val samples = mutableListOf<Triple<String, Float, Float>>()
    fun start(config: String, prepareAssets: () -> Unit = {}) = enqueue {
        prepareAssets()
        handle = call("create", config).getString("handle")
        val snapshot = capture()
        call("state", snapshot.state.toString())
        command(JSONObject().put("command", "enter_editor").put("editor", snapshot.state.getString("editor"))
            .put("field", "normal").put("allow_learning", learning).put("target", "verified"))
        refresh(snapshot)
        val pro=JSONObject(proConfig);semicolonMode=!english&&pro.optString("scheme") in listOf("microsoft","sogou","ziguang")
        command(JSONObject().put("command","configure_pro").put("config",pro))
        command(JSONObject().put("command","configure_ux").put("auto_space_letters",autoSpaceLetters).put("auto_space_digits",autoSpaceDigits))
        predict()
    }
    fun input(value: String) {
        if (blocked || value.isEmpty()) return
        val event = invalidate()
        enqueue {
            val snapshot = capture()
            if (knownDocumentRevision.isNotEmpty() && knownDocumentRevision != snapshot.state.getString("document_revision")) { raw = ""; samples.clear() }
            val dualSemicolon=semicolonMode&&!literalDraft&&raw.all{it in 'a'..'z'||it==';'}&&raw.length%2==1&&(value==";"||value=="；")
            val text=if(dualSemicolon)";"else if(value=="。" && formulaDraft(raw) && raw.any{it.isDigit()})"." else value
            if(!translationEnabled&&!dualSemicolon&&!formulaDraft(raw+text)&&text.codePointCount(0,text.length)==1&&text in listOf(",",".","。","，",":",";","?","!","？","！","：","；","(",")","[","]","{","}","（","）","【","】","\"","'")){punctuationNow(text);return@enqueue}
            if(raw.isEmpty())literalDraft=false
            val last = raw.lastOrNull() ?: snapshot.before.lastOrNull()
            // The layout already supplies localized glyphs. Do not rewrite URL/English
            // bytes here; retain the existing decimal exception for the Pinyin period key.
            val literal = if (!english && text == "。" && last != null && last in '0'..'9') "." else text
            ink=emptyList()
            lastSpaceAt = 0
            editDraft(snapshot,literal); query(event)
        }
    }
    fun backspace() {
        if (blocked) return
        val event = invalidate()
        enqueue {
            lastSpaceAt=0
            if (raw.isNotEmpty()) {
                ink=emptyList()
                samples.clear(); val snapshot=capture()
                if(knownDocumentRevision!=snapshot.state.getString("document_revision"))raw=""
                else { editDraft(snapshot,"",true); query(event); return@enqueue }
                draftCursor=-1; refresh(snapshot); query(event)
            } else if (undoArmed) {
                val snapshot=capture();call("state", snapshot.state.toString())
                val response=command(JSONObject().put("command", "smart_backspace"),tolerate=true)
                if(events(response).any{it.optString("event")=="rejected"}){undoArmed=false;deleteNow(snapshot);return@enqueue}
                drain(focus.get())
                if (!blocked) { undoArmed = false; query(event) }
            } else { deleteNow(capture()) }
        }
    }
    fun choose(row: ImeLiveRow) {
        if (blocked) return
        lastSpaceAt=0
        val event = focus.get()
        enqueue {
            lastSpaceAt=0
            if(row.revision!=revision){render(raw,lastRows,"候选已更新，请重新选择");return@enqueue}
            call("state", capture().state.toString())
            val touchRaw = row.id == "0" && learning && calibration && ink.isEmpty() && samples.isNotEmpty() && samples.joinToString("") { it.first } == raw
            if (event != focus.get() || closed.get()) return@enqueue
            if (row.id == "0" && learning && ink.isEmpty()) command(JSONObject().put("command", "capture_rejection").put("revision", row.revision).put("chosen", "0"), tolerate = true)
            val response = if (touchRaw) command(JSONObject().put("command","commit_touch_raw").put("revision",row.revision), tolerate=true)
            else command(JSONObject().put("command", "lock_and_commit").put("revision", row.revision).put("candidate", row.id)
                .put("learning", if (learning) JSONObject().put("kind", "frequent_word") else JSONObject.NULL), tolerate = true)
            if (events(response).any { it.optString("event") == "rejected" }) { render(raw,lastRows,"候选已更新，请重新选择"); return@enqueue }
            drain(event)
        }
    }
    fun insertLiteral(text: String) {
        if(blocked || text.isEmpty() || text.codePointCount(0,text.length)>4096)return
        val focused=focus.get()
        invalidate();enqueue {
            lastSpaceAt=0
            if(focused!=focus.get())return@enqueue
            if(raw.isNotEmpty()){render(raw,lastRows,"请先确认草稿");return@enqueue}
            literalDraft=true;raw=text;draftCursor=-1;refresh(capture())
            command(JSONObject().put("command","lock_and_commit").put("revision",revision).put("candidate","0").put("learning",JSONObject.NULL),tolerate=true)
            drain(focused)
        }
    }
    fun space() {
        if (translationEnabled) { input(" "); return }
        if (blocked) return
        val now = System.nanoTime()/1_000_000
        enqueue {
            val snapshotBefore = capture()
            if(doubleSpaceEnabled && raw.isEmpty() && lastSpaceAt>0 && now-lastSpaceAt in 0..400 && knownDocumentRevision==snapshotBefore.state.getString("document_revision")) {
                lastSpaceAt=0; refresh(snapshotBefore)
                val result=command(JSONObject().put("command","double_space").put("language",if(english)"english" else "chinese"),tolerate=true)
                if(events(result).none{it.optString("event")=="rejected"}) { drain(focus.get());return@enqueue }
            }
            val displayed = lastRows.firstOrNull()
            val row = if (english) { val snapshot=capture();if(knownDocumentRevision!=snapshot.state.getString("document_revision")){raw="";samples.clear()};raw += " "; refresh(snapshot); lastRows.firstOrNull { it.id == "0" } }
                else if (raw.isEmpty()) { raw = " "; refresh(capture()); lastRows.firstOrNull() } else displayed
            if (row == null) return@enqueue
            call("state", capture().state.toString())
            val response = command(JSONObject().put("command", "lock_and_commit").put("revision", row.revision).put("candidate", row.id).put("learning", JSONObject.NULL), tolerate = true)
            if (events(response).any { it.optString("event") == "rejected" }) { render(raw,lastRows,"候选已更新，请重新选择"); return@enqueue }
            drain(focus.get())
            if(!blocked && raw.isEmpty())lastSpaceAt=now
        }
    }
    fun showPage(page:Int) { if(blocked)return;enqueue {
        val result=command(JSONObject().put("command","candidate_page").put("revision",revision).put("page",page),paint=false)
        val e=events(result).firstOrNull{it.optString("event")=="candidate_page"}?:return@enqueue
        val list=e.getJSONArray("candidates");val r=e.getString("revision")
        val rows=(0 until list.length()).map { ImeLiveRow(list.getJSONObject(it).getString("id"),list.getJSONObject(it).getString("text"),r) }+ImeLiveRow("0",raw,r)
        lastRows=pageRows(if(e.getString("preferred")=="0")listOf(rows.last())+rows.dropLast(1)else rows,page,e.getInt("pages"));render(raw,lastRows,"候选第 ${page+1} 页")
    } }
    private fun pageRows(rows:List<ImeLiveRow>,page:Int,pages:Int):List<ImeLiveRow> = rows +
        (if(page>0)listOf(ImeLiveRow("page:${page-1}","‹ 上一页",revision))else emptyList()) +
        (if(page+1<pages)listOf(ImeLiveRow("page:${page+1}","下一页 ›",revision))else emptyList())
    fun candidateAction(row:ImeLiveRow, action:String) { if(blocked||row.id=="0"||row.id.contains(":"))return; invalidate(); enqueue {
        if(row.revision!=revision)return@enqueue
        call("state",capture().state.toString())
        command(JSONObject().put("command","candidate_action").put("revision",row.revision).put("candidate",row.id).put("action",action),tolerate=true)
    } }
    fun toggleScript() { if(blocked)return;val event=invalidate();enqueue {
        call("state",capture().state.toString());traditional=!traditional
        command(JSONObject().put("command","set_script").put("traditional",traditional),paint=false)
        refresh(capture());query(event)
    } }
    fun selectT9(row:ImeLiveRow) {if(blocked)return;val event=invalidate();enqueue {
        if(row.revision!=revision||raw!=t9Source)return@enqueue
        call("state",capture().state.toString())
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
        call("state",capture().state.toString());val parts=row.id.split(":")
        val body=JSONObject().put("command",when(parts[0]){"clip"->"clipboard_paste";"clip_pin"->"clipboard_pin";"clip_delete"->"clipboard_delete";else->"clipboard_clear"})
        if(parts.size>1)body.put("id",parts[1]);if(parts[0]=="clip_pin")body.put("pinned",parts[2]=="true")
        val response=command(body,paint=false,tolerate=true)
        if(parts[0]=="clip")drain(focus.get())else paintClipboard(response)
    } }
    private fun recommendClipboard(){
        if(blocked||raw.isNotEmpty())return
        call("state",capture().state.toString())
        val response=command(JSONObject().put("command","recommend_clipboard").put("persistent",clipboardHistory()),paint=false,tolerate=true)
        val event=events(response).firstOrNull{it.optString("event")=="suggestions"}?:return
        val values=event.getJSONArray("suggestions");val offer=event.getString("offer")
        lastRows=(0 until values.length()).map{ImeLiveRow("suggestion:$offer:$it",values.getJSONObject(it).getString("label"),revision)}
        render(raw,lastRows,"本机历史建议（自动推荐已开启；本会话不重复推荐同一内容）")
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
        call("state",capture().state.toString())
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
            refresh(snapshot);command(JSONObject().put("command","move_cursor").put("delta",delta.coerceIn(-16,16)));drain(focus.get())
        }
    }
    fun symbolLayout(channel:String,done:(List<String>)->Unit){enqueue{call("state",capture().state.toString());val result=command(JSONObject().put("command","symbol_layout").put("channel",channel),tolerate=true,paint=false);events(result).firstOrNull{it.optString("event")=="symbol_layout"}?.optJSONArray("symbols")?.let{rows->done((0 until rows.length()).map{rows.getString(it)})}}}
    fun resetSymbolFrequency(){enqueue{command(JSONObject().put("command","reset_symbol_frequency"),paint=false)}}
    fun symbolInput(channel:String,symbol:String,done:(List<String>)->Unit={}){if(blocked)return;invalidate();enqueue{punctuationNow(symbol,channel);if(!blocked)symbolLayout(channel,done)}}
    private fun punctuationNow(symbol:String,channel:String?=null) {
        lastSpaceAt=0
        if(raw.isNotEmpty()){
            val row=lastRows.firstOrNull()?:return
            call("state",capture().state.toString())
            val result=command(JSONObject().put("command","lock_and_commit").put("revision",row.revision).put("candidate",row.id).put("learning",JSONObject.NULL),tolerate=true)
            if(events(result).any{it.optString("event")=="rejected"})return
            drain(focus.get());if(blocked||raw.isNotEmpty())return
        }
        refresh(capture());val action=JSONObject().put("command",if(channel==null)"punctuation" else "symbol_input").put("symbol",symbol).put("language",if(english)"english" else "chinese");if(channel!=null)action.put("channel",channel);command(action);drain(focus.get())
    }
    fun observeExternalChange() {
        if (blocked) return
        invalidate(true)
        enqueue { raw = ""; ink=emptyList();literalDraft=false; samples.clear(); refresh(capture());paintStudio() }
    }
    private var layout = emptyList<ImeLetterBounds>()
    private var layoutGen = 0L
    private var tapSequence = 0L
    private var geometryOrigin = 0 to 0
    private var geometryScale = 0f to 0f
    fun configureLetters(bounds: List<ImeLetterBounds>) {
        if (bounds == layout || bounds.size != 26) return
        layout = bounds
        enqueue {
            samples.clear()
            val left = bounds.minOf { it.left }; val top = bounds.minOf { it.top }
            val sx = 10f / (bounds.maxOf { it.right } - left); val sy = 3f / (bounds.maxOf { it.bottom } - top)
            geometryOrigin = left to top
            geometryScale = sx to sy
            val keys = JSONArray()
            bounds.forEach { b ->
                val x = ((b.left+b.right)*0.5f-left)*sx; val y = ((b.top+b.bottom)*0.5f-top)*sy
                keys.put(JSONObject().put("letter",b.key.code).put("cluster",0).put("center",JSONArray(listOf(x,y)))
                    .put("min",JSONArray(listOf((b.left-left)*sx,(b.top-top)*sy))).put("max",JSONArray(listOf((b.right-left)*sx,(b.bottom-top)*sy))))
            }
            val gen = (++layoutGen).toString()
            command(JSONObject().put("command","configure_correction").put("layout_gen",gen).put("schema_gen",gen)
                .put("syllables",JSONArray()).put("keys",keys).put("clusters",JSONArray("[{\"min\":[0,0],\"max\":[10,3]}]")),tolerate=true,paint=false)
        }
    }
    fun cancelTouch() { enqueue { samples.clear(); tap('a',0f,0f,true) } }
    private fun tap(key: Char,x:Float,y:Float,cancelled:Boolean) {
        if (layoutGen == 0L || raw.isEmpty()) return
        command(JSONObject().put("command","correction_tap_final").put("scope",scope).put("layout_gen",layoutGen.toString())
            .put("sequence",(++tapSequence).toString()).put("raw_offset",raw.lastIndex.coerceAtMost(255)).put("letter",key.code)
            .put("point",JSONArray(listOf(x,y))).put("pointer_count",if(cancelled)0 else 1).put("cancelled",cancelled),tolerate=true,paint=false)
    }
    fun touch(key: String, x: Float, y: Float) {
        if (blocked || key.length != 1 || key[0] !in 'a'..'z') return
        enqueue {
            if (scope.length() == 0 || raw.isEmpty()) return@enqueue
            if (samples.size < 256) samples.add(Triple(key, x, y))
            val px = (x - geometryOrigin.first) * geometryScale.first
            val py = (y - geometryOrigin.second) * geometryScale.second
            tap(key[0], px, py, draftCursor in 0 until raw.length || raw.last() != key[0])
        }
    }
    fun glide(points: List<Pair<Float, Float>>) {
        if (blocked || points.size !in 2..256) return
        enqueue {
            val trace = JSONArray(); points.forEach { trace.put(JSONObject().put("x", it.first).put("y", it.second)) }
            val response = command(JSONObject().put("command", "native_glide_decode").put("scope", scope).put("points", trace).put("english", english).put("limit", 6))
            val rows = mutableListOf<ImeLiveRow>()
            val stamp = epoch.get(); val rev = revision; val latin = english
            var chain = CompletableFuture.completedFuture(Unit)
            events(response).forEach { if (it.optString("event") == "glide_decoded") {
                val candidates = it.getJSONObject("result").getJSONArray("candidates")
                for (i in 0 until candidates.length()) {
                    val word = candidates.getJSONObject(i).getString("word")
                    chain = chain.thenCompose {
                        if (stamp != epoch.get() || closed.get()) CompletableFuture.completedFuture(Unit)
                        else (if (latin) CompletableFuture.completedFuture(listOf(word)) else decoder.decode(word)).thenApply { decoded ->
                            decoded.filter { text -> latin || text.any { it in '\u3400'..'\u9fff' } }.take(3).forEach { text -> if (rows.none { it.text == text }) rows.add(ImeLiveRow("glide", text, rev)) }
                        }
                    }
                }
            } }
            chain.thenRun { enqueue { if(stamp==epoch.get() && rev==revision) {
                lastRows=rows.take(16)
                render(raw, lastRows, "滑行建议（选择上屏，替换当前草稿）")
            } } }
        }
    }
    fun chooseGlide(row: ImeLiveRow) = adopt(row, false)
    fun choosePrediction(row: ImeLiveRow) = adopt(row, true)
    private fun adopt(row: ImeLiveRow, requireEmpty: Boolean) {
        if (blocked) return
        val event = focus.get()
        enqueue {
            if (row.revision != revision || (requireEmpty && raw.isNotEmpty())) return@enqueue
            val snapshot = capture()
            if (knownDocumentRevision.isNotEmpty() && knownDocumentRevision != snapshot.state.getString("document_revision")) { raw="";samples.clear();refresh(snapshot);predict();return@enqueue }
            samples.clear(); literalDraft=true; raw = row.text; refresh(snapshot)
            command(JSONObject().put("command", "lock_and_commit").put("revision", revision).put("candidate", "0").put("learning", JSONObject.NULL))
            drain(event)
        }
    }
    fun confirm() { lastRows.firstOrNull()?.let { choose(it) } }
    // Enter is the raw escape; Space continues to accept the visible preferred row.
    fun enterDraft() {
        val config = JSONObject(proConfig)
        if (!english && !config.optBoolean("t9") && config.optString("scheme", "full") == "full" &&
            raw.isNotEmpty() && raw.all { it in 'a'..'z' || it in 'A'..'Z' }) {
            commitRaw()
        } else confirm()
    }
    fun hasDraft(): Boolean = raw.isNotEmpty()
    fun commitRaw() { lastRows.firstOrNull { it.id == "0" }?.let { choose(it) } }
    fun clearDraft() { invalidate(); enqueue { raw = ""; ink=emptyList();literalDraft=false; samples.clear(); command(JSONObject().put("command", "cancel")); refresh(capture());paintStudio() } }
    fun clearPersonal(done: () -> Unit = {}) = enqueue {
        command(JSONObject().put("command", "clear_touch_calibration"))
        command(JSONObject().put("command", "clear_rejections"))
        command(JSONObject().put("command", "delete_all_learning"))
        command(JSONObject().put("command", "reset_symbol_frequency"))
        samples.clear(); render(raw, lastRows, "已清除本地实验会话学习与校准"); done()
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
    fun close(): CompletableFuture<Unit> {
        if (!closed.compareAndSet(false, true)) return drained
        translationTimer.shutdownNow();translationGeneration.incrementAndGet()
        epoch.incrementAndGet(); focus.incrementAndGet(); raw = ""; ink=emptyList();committedInk=emptyList();translationPreview=null;lastRows = emptyList()
        if (handle.isNotEmpty()) runCatching { call("revoke", "") }
        worker.execute {
            try { destroyNative(); raw="";lastRows=emptyList();samples.clear(); drained.complete(Unit) }
            catch (error: Throwable) { quarantine(); drained.completeExceptionally(error) }
            finally { worker.shutdown() }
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
    private fun refresh(snapshot: ImeLiveSnapshot) {
        resetAi()
        translationGeneration.incrementAndGet();translationJob?.cancel(false);translationPreview=null;translationTicket=""
        undoArmed = false
        deleteGestureActive = false
        knownDocumentRevision = snapshot.state.getString("document_revision")
        call("state", snapshot.state.toString())
        command(JSONObject().put("command", "refresh_context").put("document_revision", snapshot.state.getString("document_revision"))
            .put("selection", snapshot.state.getJSONObject("selection")).put("composition", raw).put("before", snapshot.before).put("after", snapshot.after))
    }
    private fun query(event: Long, translate: Boolean = true) {
        if(raw.isEmpty()){draftCursor=-1;predict();return}
        if(formulaDraft(raw) && (!t9Enabled || raw.any{it !in '0'..'9'})) {
            if(raw.endsWith("=")) command(JSONObject().put("command","calculate"),tolerate=true)
            return
        }
        if(translate)queueTranslation()
        val source=raw
        val plan=command(JSONObject().put("command","plan_pro").put("scope",scope).put("input",source).put("english",english||literalDraft),paint=false)
        val planned=events(plan).first{it.optString("event")=="pro_planned"};val ticket=planned.getString("ticket");val queries=planned.getJSONArray("queries")
        t9Source=source;val syllables=planned.optJSONArray("syllables")?:JSONArray()
        t9Rows=if(syllables.length()==0)emptyList()else listOf(ImeLiveRow("t9:","全部",revision))+(0 until syllables.length()).map{ImeLiveRow("t9:"+syllables.getString(it),syllables.getString(it),revision)}
        val evidence=JSONArray()
        var work=CompletableFuture.completedFuture(emptyList<List<String>>())
        // Sequential bounded queries: the private decoder deliberately coalesces parallel jobs.
        for(i in 0 until queries.length()) {
            val query=queries.getString(i)
            work=work.thenCompose { accumulated ->
                if(closed.get()||event!=epoch.get())CompletableFuture.completedFuture(accumulated+listOf(emptyList<String>()))
                else decoder.decodeIncremental(query,i==0).handle { rows,error ->
                    val facts=JSONArray(); if(error==null)rows.take(16).indices.forEach { facts.put((rows as? ImeDecodedRows)?.evidence?.getOrNull(it) ?: JSONObject.NULL) }
                    evidence.put(facts)
                    val lane = if(error==null)rows.take(16)else emptyList()
                    if (i==0 && queries.length()>1) enqueue {
                        if(event==epoch.get() && source==raw) publishLane("publish_primary",ticket,listOf(lane),JSONArray().put(facts))
                    }
                    accumulated+listOf(lane)
                }
            }
        }
        work.whenComplete { rows,error ->
            if(closed.get()||event!=epoch.get()||error!=null)return@whenComplete
            enqueue {
                if(event!=epoch.get()||source!=raw)return@enqueue
                publishLane("publish_pro",ticket,rows,evidence)
                if(raw==t9Source){lastRows=lastRows+t9Rows.map{it.copy(revision=revision)};render(raw,lastRows,"事务候选 · 音节筛选")}
            }
        }
    }
    private fun publishLane(op:String,ticket:String,rows:List<List<String>>,evidence:JSONArray) {
        call("state",capture().state.toString())
        val clock=java.util.GregorianCalendar();val date=JSONObject().put("year",clock.get(java.util.Calendar.YEAR)).put("month",clock.get(java.util.Calendar.MONTH)+1).put("day",clock.get(java.util.Calendar.DAY_OF_MONTH)).put("hour",clock.get(java.util.Calendar.HOUR_OF_DAY)).put("minute",clock.get(java.util.Calendar.MINUTE))
        val result=JSONArray();rows.forEach{result.put(JSONArray(it))}
        command(JSONObject().put("command",op).put("ticket",ticket).put("results",result).put("evidence",evidence).put("clock",date),tolerate=true)
    }
    private fun drain(event: Long) {
        val grant = call("take", "").optJSONObject("write") ?: return
        var receipt: ImeLiveReceipt? = null
        try {
            writerOwner.beginWrite()
            val execution = try { port.execute(grant) { snapshot ->
                !closed.get() && event == focus.get() && JSONObject(native("claim", handle, JSONObject().put("token", grant.getJSONObject("token")).put("state", snapshot.state).put("grant",grant).toString())).optBoolean("ok", false)
            } } catch (error: Throwable) { writerOwner.endWrite(); throw error }
            receipt = execution.whenComplete { value, error ->
                // Also observes receipts arriving after timeout/close; no renderer is involved.
                if (error != null || value == null || value.outcome == "outcome_unknown") quarantine()
                writerOwner.endWrite()
            }.get(2, TimeUnit.SECONDS)
        } catch (_: Exception) { quarantine() }
        val outcome = receipt?.outcome ?: "outcome_unknown"
        if (outcome == "outcome_unknown") quarantine()
        try {
            check(outcome != "applied" || receipt?.snapshot != null) { "state_unconfirmed" }
            receipt?.snapshot?.let { knownDocumentRevision = it.state.getString("document_revision"); call("state", it.state.toString()) }
            val ack = command(JSONObject().put("command", "ack_host_write").put("token", grant.getJSONObject("token")).put("outcome", outcome), tolerate = true, paint = false, revoked = closed.get() || event != focus.get())
            check(events(ack).none { it.optString("event") == "rejected" } && events(ack).any {
                val token = it.optJSONObject("token")
                val expected = grant.getJSONObject("token")
                it.optString("event") == "acked" && it.optString("outcome") == outcome &&
                    token != null && token.length() == expected.length() &&
                    expected.keys().asSequence().all { key -> token.opt(key) == expected.get(key) }
            }) { "ack_unconfirmed" }
        } catch (error: Throwable) { quarantine(); throw error }
        if (outcome == "outcome_unknown") { blocked = true; render(raw, emptyList(), "无法确认是否已写入，请检查文本并重新聚焦；不会自动重试"); return }
        if (outcome != "applied" || event != focus.get()) { if(deleteGestureWriting)deleteGestureActive=false; render(raw, emptyList(), "输入目标已变化，请重新聚焦"); return }
        val snapshot = receipt?.snapshot ?: run { if(deleteGestureWriting)deleteGestureActive=false; return }
        if (clearFieldWriting) {
            if(clearFieldRestoring){refresh(snapshot);render(raw,emptyList(),"已精确恢复文本与选区");return}
            val armed=command(JSONObject().put("command","arm_clear_field"),tolerate=true,paint=false)
            if(events(armed).none{it.optString("event")=="rejected"}){lastRows=listOf(ImeLiveRow("clear_recall","撤销清空（15秒）",revision));render(raw,lastRows,"已清空；新输入/切框后恢复失效")}
            return
        }
        if (deleteGestureWriting) {
            val armed=command(JSONObject().put("command","arm_delete_gesture"),tolerate=true,paint=false)
            if(events(armed).any { it.optString("event")=="rejected" }) { deleteGestureActive=false;render(raw,emptyList(),"恢复凭据校验失败") }
            return
        }
        if(grant.getString("kind")=="commit"){committedInk=ink;ink=emptyList()}
        if(grant.getString("kind")=="undo")ink=committedInk
        translationPreview=null;translationTicket="";paintStudio()
        if (grant.getString("kind") in listOf("punctuation","cursor","suggestion")) { raw="";lastRows=emptyList();refresh(snapshot);predict() }
        else if (grant.getString("kind") == "delete") { raw="";refresh(snapshot);predict() }
        else if (grant.getString("kind") == "undo") {
            literalDraft=committedLiteral
            command(JSONObject().put("command", "restore_undo_editing").put("document_revision", snapshot.state.getString("document_revision"))
                .put("selection", snapshot.state.getJSONObject("selection")).put("before", snapshot.before).put("after", snapshot.after))
        } else {
            committedLiteral=literalDraft||english
            val count = grant.getInt("consume_end"); raw = raw.substring(raw.offsetByCodePoints(0, count.coerceAtMost(raw.codePointCount(0, raw.length))))
            if (raw.isEmpty()) samples.clear()
            val armed = command(JSONObject().put("command", "arm_undo_commit").put("token", grant.getJSONObject("token"))
                .put("document_revision", snapshot.state.getString("document_revision")).put("selection", snapshot.state.getJSONObject("selection")).put("replaced_text", receipt.replaced), tolerate = true)
            undoArmed = events(armed).any { it.optString("event") == "undo_armed" }
            lastRows = emptyList(); render(raw, lastRows, "已上屏；紧接退格可恢复编辑")
            if (raw.isEmpty() && undoArmed) predict()
        }
        paintStudio()
    }
    private fun deleteNow(snapshot: ImeLiveSnapshot) {
        raw="";samples.clear();refresh(snapshot)
        command(JSONObject().put("command","delete_backward"))
        drain(focus.get())
    }
    private fun predict() {
        paintStudio()
        if(initialPro.optBoolean("clipboard_auto",false)&&clipboardEnabled){recommendClipboard();return}
        val snapshot=capture()
        val stamp=epoch.get()
        if(snapshot.before.isEmpty()) { publishPrediction(snapshot,emptyList());return }
        decoder.predict(snapshot.before).thenAccept { values -> enqueue {
            if(stamp==epoch.get() && raw.isEmpty() && snapshot.state.getString("document_revision")==knownDocumentRevision) publishPrediction(snapshot, values)
        } }
    }
    private fun publishPrediction(snapshot:ImeLiveSnapshot,values:List<String>) {
        val dictionary=JSONArray()
        values.take(16).forEachIndexed { index,text ->
            dictionary.put(JSONObject().put("left",snapshot.before).put("next",text).put("weight",1000-index))
        }
        val response = command(JSONObject().put("command","predict_next").put("scope",scope).put("dictionary",dictionary).put("limit",6), tolerate=true)
        val rows = mutableListOf<ImeLiveRow>()
        events(response).forEach { event -> if(event.optString("event")=="predicted") { val list=event.getJSONArray("candidates"); for(i in 0 until list.length()) rows.add(ImeLiveRow("prediction",list.getJSONObject(i).getString("text"),revision)) } }
        lastRows=rows; render(raw,rows,if(rows.isEmpty()) "事务输入就绪" else "下一词建议")
    }
    private fun call(op: String, payload: String): JSONObject {
        val reply = JSONObject(native(op, handle, payload))
        if (!reply.optBoolean("ok")) error("native_${reply.optString("error", "failed")}")
        return reply
    }
    private fun command(command: JSONObject, tolerate: Boolean = false, paint: Boolean = true, revoked: Boolean = false): JSONObject {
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
                    val rows = mutableListOf<ImeLiveRow>(); val candidates = snapshot.getJSONArray("candidates")
                    for (i in 0 until candidates.length()) rows.add(ImeLiveRow(candidates.getJSONObject(i).getString("id"), candidates.getJSONObject(i).getString("text"), revision))
                    val original = ImeLiveRow("0", raw, revision)
                    if (snapshot.getString("preferred") == "0") rows.add(0, original) else rows.add(original)
                    if (paint) {
                        var count = 0
                        val firstPage = rows.filter { it.id == "0" || count++ < 6 }
                        val prior = if (command.optString("command") == "publish_pro") lastRows.filter { it in firstPage } else emptyList()
                        val leased = prior + firstPage.filterNot { it in prior }
                        lastRows = when {
                            raw.isEmpty() && candidates.length() == 0 -> emptyList()
                            candidates.length() > 6 -> pageRows(leased,0,(candidates.length()+5)/6)
                            else -> leased
                        }
                        if (!blocked) render(raw, lastRows, "事务候选")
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
    private fun enqueue(action: () -> Unit) {
        if (closed.get()) return
        if (!budget.tryAcquire()) { render(raw,lastRows,"输入队列繁忙，本次事件未接收，请稍后重试"); return }
        pending.incrementAndGet()
        try { worker.execute {
            try { if (!closed.get() && !blocked) action() }
            catch (_: Throwable) { render(raw, emptyList(), if (blocked) "结果未知，请重新聚焦" else "实验输入暂不可用，请关闭实验模式或重新聚焦") }
            finally { pending.decrementAndGet(); budget.release() }
        } } catch (_: java.util.concurrent.RejectedExecutionException) { pending.decrementAndGet(); budget.release() }
    }
}
