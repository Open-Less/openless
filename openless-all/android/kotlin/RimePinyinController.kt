package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Build
import android.os.Trace
import android.os.Looper
import android.util.Log
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.inputmethod.EditorInfo
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

// Perfetto sections carry no arguments, text, or key values. No per-key file log.
private inline fun <T> imeStage(name: String, action: () -> T): T {
    Trace.beginSection(name)
    try { return action() } finally { Trace.endSection() }
}

/**
 * Explicit field-type signal for [RimePinyinController.setHostScene], shared
 * with the controller's lazy derivation fallback so both paths classify
 * identically. Reads only input type/options: never editor text or package
 * name. Password/no-personalized-learning and unknown types stay null.
 */
internal object RimeHostSceneClassifier {
    fun hostSceneFor(inputType: Int, imeOptions: Int): String? {
        if (!ImeLearningPolicy.allowsLearning(inputType, imeOptions)) return null
        return when (inputType and InputType.TYPE_MASK_VARIATION) {
            InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS -> "email"
            InputType.TYPE_TEXT_VARIATION_URI -> "uri"
            InputType.TYPE_TEXT_VARIATION_SHORT_MESSAGE,
            InputType.TYPE_TEXT_VARIATION_LONG_MESSAGE -> "chat"
            else -> when {
                imeOptions and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_SEARCH -> "search"
                imeOptions and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_SEND -> "chat"
                else -> null
            }
        }
    }
}

/** The common Rime engine owns composition; the host owns target-editor writes. */
internal class RimePinyinController(
    context: Context,
    private val request: (String,String,String) -> org.json.JSONObject = { op,session,arg -> OpenLessRime.request(op,session,arg) },
    private val initialize: () -> Unit = { OpenLessRime.initialize(context) },
    private val ready: () -> Boolean = { OpenLessRime.isReady },
    private val engineGeneration: () -> Long = { OpenLessRime.sessionGeneration },
    // Host context for EditorInfo-based scene derivation (the IME service in
    // production; a plain application context in tests, which derives null).
    private val hostContext: Context = context,
) {
    private val context = context.applicationContext
    private val savedPhrases by lazy { ImeQuickPhrases(this.context) }
    private val main = Handler(Looper.getMainLooper())
    private val worker = RimeTaskQueue.executor
    private val cloudWorker = Executors.newSingleThreadExecutor()
    @Volatile private var generation = 0L
    @Volatile private var requestId = 0L
    @Volatile private var learning = false
    @Volatile private var encoding = ""
    @Volatile private var preeditText = ""
    @Volatile private var cursor = -1
    private var workerCursor = -1
    // Worker-owned spelling survives maintenance which destroys native sessions.
    private var workerInput = ""
    private val pendingRequests = AtomicInteger(0)
    @Volatile private var publishedRequestId = 0L
    fun hasCompositionWork(): Boolean = encoding.isNotEmpty() || recovery != null || pendingRequests.get() > 0 || requestId != publishedRequestId
    fun inputRevision(): Long = requestId
    fun currentCursor(): Int = cursor
    @Volatile private var statusHint: String? = null
    @Volatile private var candidates: List<String> = emptyList()
    @Volatile private var cloudChoices: Set<String> = emptySet()
    private var corrections = emptySet<String>()
    private var boundary: String? = null
    @Volatile private var candidateRevision = 0L
    @Volatile private var candidateSession = ""
    @Volatile private var candidateEngineGeneration = -1L
    private var session = ""
    private var sessionGeneration = 0L
    private val pending = ImePendingWrite()
    private val pendingLiteral = ImePendingWrite()
    private var pendingSession = ""
    private var pendingGeneration = -1L
    private var commit: (String) -> ImePendingWrite.Outcome = { ImePendingWrite.Outcome.NOT_SENT }
    private enum class Recovery(val hint: String) {
        UNKNOWN("写入结果未知，请检查正文"), ACK("已写入，词库确认失败"), UNSENT("未派发，写入失败")
    }
    @Volatile private var recovery: Recovery? = null
    private fun failureState(): Recovery? = when {
        pending.phase == ImePendingWrite.Phase.UNKNOWN || pendingLiteral.phase == ImePendingWrite.Phase.UNKNOWN -> Recovery.UNKNOWN
        pending.phase == ImePendingWrite.Phase.NEED_ACK -> Recovery.ACK
        pending.text.isNotEmpty() || pendingLiteral.text.isNotEmpty() -> Recovery.UNSENT
        else -> null
    }
    fun outcomeUnknown() = recovery == Recovery.UNKNOWN
    fun discardAction(update: (List<String>) -> Unit): () -> Unit {
        val owner = generation
        return { if (owner == generation && outcomeUnknown()) { clear(); update(emptyList()) } }
    }
    private val associations by lazy { StrokeUserFrequency.associations(context) }
    private var previousWord = ""
    @Volatile private var predictionContext = ""
    @Volatile private var hostScene: String? = null
    // Explicit scene (setHostScene) wins; otherwise derive from the live
    // EditorInfo when the host is an InputMethodService. Only unambiguous
    // field types classify (search action, email/URI variations, chat
    // variations/send action); password/no-personalized-learning and every
    // other type stay unknown (null) and keep the verified behaviour. The
    // controller reads only type/options, never editor text or package.
    private fun derivedHostScene(): String? {
        val info = (hostContext as? InputMethodService)?.currentInputEditorInfo ?: return null
        return RimeHostSceneClassifier.hostSceneFor(info.inputType, info.imeOptions)
    }
    private val effectiveHostScene: String? get() = hostScene ?: derivedHostScene()
    private val allowsPredictionContext: Boolean get() =
        learning && effectiveHostScene !in setOf("search", "email", "uri")
    // Search fields get no next-word rows (unrelated to the query); email/URI
    // fields additionally skip spelling correction (aliasMenu/probeMenu) so a
    // literal address is never force-corrected.
    private val allowsNextWordPrediction: Boolean get() =
        learning && effectiveHostScene != "search" && effectiveHostScene !in setOf("email", "uri")
    private val allowsCorrection: Boolean get() = effectiveHostScene !in setOf("email", "uri")
    fun bindCommit(handler: (String) -> Boolean) { commit = { if (handler(it)) ImePendingWrite.Outcome.APPLIED else ImePendingWrite.Outcome.NOT_SENT } }
    fun bindDelivery(handler: (String) -> ImePendingWrite.Outcome) { commit = handler }
    fun currentEncoding(): String = encoding
    fun currentPreedit(): String = preeditText.ifEmpty { encoding }
    fun statusHint(): String? = recovery?.hint ?: statusHint
    fun isEmpty(): Boolean = encoding.isEmpty()
    fun preload() { OpenLessRime.preloadAsync(context) }
    fun setLearningAllowed(allowed: Boolean) {
        val changed = learning != allowed
        learning = allowed
        // Any learning toggle starts a fresh editor session: never carry the
        // previous session's prediction context into the new mode. `clear()`
        // already resets the context; the explicit reset keeps the intent
        // visible and covers a same-value re-bind.
        clear()
        if (changed || !allowed) resetAssociationContext()
    }
    /**
     * Ordinary-input scene for this session ("chat"/"search"/"email"/"uri";
     * null = unknown). A scene switch drops the previous session's prediction
     * context so next-word rows never leak across fields. Chat (and unknown)
     * keep the verified behaviour; search suppresses next-word rows; email/URI
     * additionally suppress forced correction. Callers that know the field
     * type (e.g. the IME service) should push it here on field start; the
     * controller never reads host/editor text itself.
     */
    fun setHostScene(scene: String?) {
        val normalized = scene?.lowercase()?.takeIf { it.isNotBlank() }
        if (hostScene == normalized) return
        hostScene = normalized
        resetAssociationContext()
        predictionRows = emptyList()
    }
    fun currentHostScene(): String? = effectiveHostScene
    fun refresh(update: (List<String>) -> Unit) { submit("state", "", update) }
    private fun deliver(text: String, epoch: Long): ImePendingWrite.Outcome {
        var outcome = ImePendingWrite.Outcome.NOT_SENT
        onEditor(epoch) { outcome = ImePendingWrite.Outcome.UNKNOWN; outcome = commit(text); true }
        return outcome
    }
    private fun flushWrites(epoch: Long): org.json.JSONObject? {
        var acknowledged: org.json.JSONObject? = null
        pending.flush({ deliver(it, epoch) }) {
            if (session == pendingSession && sessionGeneration == pendingGeneration)
                acknowledged = request("ack", session, "")
        }
        pendingLiteral.flush({ deliver(it, epoch) })
        return acknowledged
    }
    private fun onEditor(epoch: Long, action: () -> Boolean): Boolean {
        val ready = CountDownLatch(1)
        val delivery = AtomicInteger(0) // waiting, executing, complete, cancelled
        var accepted = false
        if (!main.post {
            if (!delivery.compareAndSet(0, 1)) { ready.countDown(); return@post }
            try { if (epoch == generation) accepted = imeStage("OL.ime.editor") { runCatching(action).getOrDefault(false) } }
            finally { delivery.set(2); ready.countDown() }
        }) return false
        if (!ready.await(5, TimeUnit.SECONDS)) {
            if (delivery.compareAndSet(0, 3)) return false
            // A write already executing must finish before allowing a retry.
            ready.await()
        }
        return accepted && epoch == generation
    }
    fun filterBoundary(source: String, prefix: String?, update: (List<String>) -> Unit) {
        if (source != encoding || requestId != publishedRequestId || recovery != null) return
        if (prefix != null && ImePinyinRecall.remainder(source, prefix) == null) return
        submit("boundary", prefix.orEmpty(), update, selectionSession = candidateSession, selectionGeneration = candidateEngineGeneration)
    }

    // Intersect complete menus on the worker: a boundary may match only late
    // candidates. Selection still uses the composing session's absolute index.
    // Hard caps: the old loop relied solely on a strictly increasing offset,
    // so a backend that always reports candidateHasNext (or repeats a page
    // size that still advances the offset check) could page forever on the
    // worker. 256 rows / 32 pages mirrors the local-menu ceilings used
    // elsewhere (aliasRows caps at 16); a capped menu is still intersected
    // above the cap by the caller, never spun on.
    private fun boundaryRows(id: String, first: org.json.JSONObject, current: () -> Boolean): List<String> = buildList {
        var page = first
        val revision = first.optLong("revision")
        var pages = 0
        while (current() && size < MAX_BOUNDARY_ROWS && pages < MAX_BOUNDARY_PAGES) {
            val rows = page.optJSONArray("candidates") ?: break
            if (rows.length() == 0) break
            repeat(minOf(rows.length(), MAX_BOUNDARY_ROWS - size)) { add(rows.getString(it)) }
            pages++
            if (!page.optBoolean("candidateHasNext")) break
            page = request("candidates", id, "$size@$revision")
            check(page.getInt("candidateOffset") == size && page.getLong("revision") == revision)
        }
    }

    private fun spelling(input: String, preedit: String) =
        if (preedit.firstOrNull()?.let(::isPinyinHan) == true) "" else input

    private fun rankedMenu(raw: String, rows: List<String>) =
        ImePinyinSpace.rankSpelling(raw, rows).ifEmpty { rows }

    // Keep skipped labels in the native index. Only look ahead when a short spelling
    // would otherwise have no single character, never on a normal populated page.
    private fun nativePage(first: org.json.JSONObject, raw: String, offset: Int = 0,
                           current: () -> Boolean): Pair<List<String>, Boolean> {
        val labels = mutableListOf<String>()
        val revision = first.optLong("revision")
        var page = first
        var more: Boolean
        var pages = 0
        val short = raw.length == 1 || ImePinyinPrior.readingBudget(raw) == 1
        while (true) {
            val rows = page.optJSONArray("candidates")
            val count = rows?.length() ?: 0
            repeat(count) { labels.add(rows!!.getString(it)) }
            more = count > 0 && page.optBoolean("candidateHasNext")
            if (!more || !short || ++pages >= 4 || labels.size >= MAX_BOUNDARY_ROWS ||
                labels.any { it.length == 1 && isPinyinHan(it[0]) } || !current()) break
            val next = offset + labels.size
            page = request("candidates", session, "$next@$revision")
            check(page.getInt("candidateOffset") == next && page.getLong("revision") == revision)
        }
        return labels to more
    }

    /** Worker-only scratch session. Never replace the composing session or use scratch indices for selection. */
    private fun probeMenu(raw: String, rows: List<String>, prefix: String?, current: () -> Boolean): List<String> {
        var scratch: String? = null
        fun scratchId(): String = scratch ?: request("create_exact", "", "android_full").getString("session").also { scratch = it }
        fun probe(spelling: String): List<String> {
            val id = scratchId()
            val revision = request("set_spelling", id, spelling).getLong("revision")
            val page = request("candidates", id, "")
            if (prefix != null) return boundaryRows(id, page, current)
            val values = page.getJSONArray("candidates")
            if (values.length() == 0) return emptyList()
            // A segment label alone cannot authorize consumption of the whole spelling.
            val selected = request("select_absolute", id, "0@$revision")
            return if (selected.optString("input").isEmpty()) listOf(selected.optString("commit")) else emptyList()
        }
        fun aliasRows(): List<String> {
            if (rows.isNotEmpty() || prefix != null) return emptyList()
            for (alias in ImePinyinFallback.aliasSpellings(raw)) {
                if (!current()) return emptyList()
                val id = scratchId()
                val revision = request("set_spelling", id, alias).getLong("revision")
                val texts = mutableListOf<String>()
                var offset = 0
                var page = request("candidates", id, "")
                while (current() && texts.size < 16) {
                    val values = page.optJSONArray("candidates") ?: break
                    if (values.length() == 0) break
                    for (i in 0 until values.length()) {
                        val value = values.getString(i)
                        if (value.isNotEmpty()) texts.add(value)
                    }
                    offset += values.length()
                    if (!page.optBoolean("candidateHasNext") || texts.size >= 16) break
                    page = request("candidates", id, "$offset@$revision")
                }
                val result = texts.distinct().take(16)
                if (result.isNotEmpty()) return result
            }
            return emptyList()
        }
        return try {
            val base = if (prefix != null) {
                val matching = probe(prefix).toSet()
                rows.filter { (it.length == 1 || '\'' in prefix) && it.all(::isPinyinHan) && it in matching }
            } else ImePinyinRecall.improve(raw, rows, current,
                decode = { java.util.concurrent.CompletableFuture.completedFuture(probe(it)) }).join()
            if (base.isEmpty() && rows.isEmpty() && prefix == null) aliasRows() else base
        } catch (_: Exception) {
            rows // Older bridges may not support private spelling probes.
        } finally {
            scratch?.let { runCatching { request("destroy", it, "") } }
        }
    }

    private companion object {
        const val MAX_BOUNDARY_ROWS = 256
        const val MAX_BOUNDARY_PAGES = 32
    }

    // Consecutive single-letter keys are coalesced into one ordered batch: the
    // native composition still receives every letter in order, while stale
    // intermediate queries never consume queue capacity or publish old rows.
    private class KeyBatch(val keys: StringBuilder, var revision: Long, var update: (List<String>) -> Unit,
        val epoch: Long, val base: Long)
    private val keyAdmission = Any()
    private var pendingKeys: KeyBatch? = null
    private fun sealKeyBatch() { synchronized(keyAdmission) { pendingKeys = null } }

    private fun submit(operation: String, argument: String, update: (List<String>) -> Unit, emptyAction: (() -> Unit)? = null, selectionSession: String? = null, selectionGeneration: Long? = null, valid: () -> Boolean = { true }, completed: () -> Unit = {}, batch: KeyBatch? = null) {
        if (batch == null) sealKeyBatch()
        if (outcomeUnknown()) {
            batch?.let { rejected -> synchronized(keyAdmission) { if (pendingKeys === rejected) pendingKeys = null } }
            completed(); update(emptyList()); return
        }
        val epoch = batch?.epoch ?: generation
        val queuedConfirmation = (operation == "space" || operation == "confirmFirst") && requestId != publishedRequestId
        val submitRevision = batch?.revision ?: ++requestId
        var effectiveRevision = submitRevision
        var effectiveUpdate: (List<String>) -> Unit = update
        var effectiveOperation = operation
        var effectiveArgument = argument
        if (!ready() && operation != "state") {
            statusHint = "词库初始化中…"
            main.post {
                if (epoch == generation && submitRevision == requestId && !ready()) update(candidates)
            }
        }
        val traceQueue = Build.VERSION.SDK_INT >= 29 && Trace.isEnabled()
        if (traceQueue) Trace.beginAsyncSection("OL.ime.queue", submitRevision.toInt())
        val traceEnded = java.util.concurrent.atomic.AtomicBoolean(false)
        fun endQueueTrace() {
            if (traceQueue && traceEnded.compareAndSet(false, true)) Trace.endAsyncSection("OL.ime.queue", submitRevision.toInt())
        }
        pendingRequests.incrementAndGet()
        val accepted = RimeTaskQueue.offerInput(this, completed = {
            endQueueTrace(); pendingRequests.decrementAndGet(); completed()
        }) task@{
            endQueueTrace()
            try {
                val activeBatch = batch
                if (activeBatch != null) synchronized(keyAdmission) {
                    effectiveRevision = activeBatch.revision
                    effectiveUpdate = activeBatch.update
                    val keys = activeBatch.keys.toString()
                    if (pendingKeys === activeBatch) pendingKeys = null
                    if (keys.isNotEmpty()) { effectiveOperation = "keys"; effectiveArgument = keys }
                }
                if (epoch != generation || !valid()) return@task
                initialize()
                if (epoch != generation || !valid()) return@task
                // A dictionary import/export or a fuzzy-pinyin redeploy closed every native session.
                if (session.isNotEmpty() && sessionGeneration != engineGeneration()) {
                    // A failed editor write still belongs to this editor even if
                    // maintenance closed the native session before its retry.
                    session = ""
                }
                if (session.isEmpty()) {
                    sessionGeneration = engineGeneration()
                    session = request("create", "", if (learning) "learning" else "private").getString("session")
                    for (letter in workerInput) request("key", session, letter.code.toString())
                }
                check(selectionSession == null || selectionSession == session && selectionGeneration == sessionGeneration) { "Candidate session expired" }
                flushWrites(epoch)
                // Inspect the native composition on the worker, after all earlier keys.
                // UI snapshots may lag behind fast typing or an in-flight commit.
                var state = imeStage("OL.ime.state") { request("state", session, "") }
                val previousLength = state.optString("input").length
                val composing = previousLength > 0
                // A fast space may overtake UI publication. Resolve against the current
                // worker spelling, not the previous frame's selection handle.
                if (queuedConfirmation && composing && spelling(state.optString("input"), state.optString("preedit")).isNotEmpty()) {
                    val page = request("candidates", session, "")
                    val raw = spelling(page.optString("input"), page.optString("preedit"))
                    val (labels, _) = nativePage(page, raw) { epoch == generation && valid() }
                    val index = rankedMenu(raw, labels).firstOrNull()?.let(labels::indexOf) ?: -1
                    if (index > 0) {
                        effectiveOperation = "select_absolute"
                        effectiveArgument = "$index@${page.getLong("revision")}"
                    }
                }
                if (!composing) workerCursor = -1
                // Schemas may bind Home/Right to candidate navigation or ignore
                // them. Keep an explicit raw-input cursor and replay a revised
                // spelling atomically on this queue, never into the editor.
                // Execution permission is independent of candidate publication. Recheck after
                // initialization/state IO, immediately before any composing mutation.
                if (epoch != generation || !valid()) return@task
                val editsAtCursor = composing && workerCursor >= 0 &&
                    (effectiveOperation == "keys" || effectiveOperation == "key" || effectiveOperation == "backspace" || effectiveOperation == "literal" && effectiveArgument == "'")
                if (editsAtCursor) {
                    val raw = state.optString("input")
                    val position = workerCursor.coerceIn(0, raw.length)
                    val revised = when (effectiveOperation) {
                        "backspace" -> if (position > 0) raw.removeRange(position - 1, position) else raw
                        "literal" -> raw.substring(0, position) + effectiveArgument + raw.substring(position)
                        "keys" -> raw.substring(0, position) + effectiveArgument + raw.substring(position)
                        else -> raw.substring(0, position) + effectiveArgument.toInt().toChar() + raw.substring(position)
                    }
                    state = request("clear", session, "")
                    for (letter in revised) state = request("key", session, letter.code.toString())
                }
                val nativeOperation = if (editsAtCursor) "state" else when (effectiveOperation) {
                    "backspace", "space", "confirmFirst" -> if (composing) "key" else "state"
                    "literal" -> if (effectiveArgument == "'" && composing) "key" else "confirm"
                    "direct" -> "confirm"
                    "commitRaw" -> if (composing) "clear" else "state"
                    "keys" -> "keys"
                    "cursor", "cursorRelative", "boundary" -> "state"
                    else -> effectiveOperation
                }
                val rawBeforeClear = if (effectiveOperation == "commitRaw" && composing) state.optString("input") else ""
                val nativeArgument = when (effectiveOperation) {
                    "backspace" -> "65288"
                    "space", "confirmFirst" -> "32"
                    "literal" -> if (effectiveArgument == "'" && composing) "39" else effectiveArgument
                    "commitRaw" -> ""
                    else -> effectiveArgument
                }
                if (!composing && effectiveOperation in listOf("backspace", "space", "confirmFirst", "commitRaw")) {
                    if (effectiveOperation == "space") pendingLiteral.stage(" ")
                    else check(onEditor(epoch) { if (valid()) emptyAction?.invoke(); true }) { "Editor unavailable" }
                } else if (effectiveOperation == "keys" && !editsAtCursor) {
                    state = imeStage("OL.ime.operation") {
                        var next = state
                        for (letter in effectiveArgument) next = request("key", session, letter.code.toString())
                        next
                    }
                } else {
                    state = imeStage("OL.ime.operation") { request(nativeOperation, session, nativeArgument) }
                }
                if ((effectiveOperation == "literal" || effectiveOperation == "direct") && nativeOperation == "confirm") pendingLiteral.stage(effectiveArgument)
                if (rawBeforeClear.isNotEmpty()) pendingLiteral.stage(rawBeforeClear)
                // Snapshot before editor delivery: a rejected write may be retried
                // after maintenance, but its consumed spelling must not be replayed.
                workerInput = state.optString("input")
                pending.stage(state.optString("commit"))
                pendingSession = session; pendingGeneration = sessionGeneration
                state = flushWrites(epoch) ?: state
                // Queue state must advance even when a newer request coalesces
                // this operation's UI publication (e.g. tap, letter, refresh).
                workerInput = state.optString("input")
                val finalLength = workerInput.length
                workerCursor = when {
                    finalLength == 0 -> -1
                    effectiveOperation == "cursor" -> effectiveArgument.toInt().coerceIn(0, finalLength)
                    effectiveOperation == "cursorRelative" -> ((if (workerCursor < 0) finalLength else workerCursor) + effectiveArgument.toInt()).coerceIn(0, finalLength)
                    workerCursor >= 0 && effectiveOperation in listOf("keys", "key", "literal", "backspace") ->
                        (workerCursor + finalLength - previousLength).coerceIn(0, finalLength)
                    else -> workerCursor
                }
                if (epoch != generation || effectiveRevision != requestId) return@task
                state = imeStage("OL.ime.candidates") { request("candidates", session, "") }
                val input = state.optString("input")
                val deliveredCursor = workerCursor
                val deliveredSession = session
                val deliveredGeneration = sessionGeneration
                val preedit = state.optString("preedit").ifEmpty { input }
                val prefix = effectiveArgument.takeIf { effectiveOperation == "boundary" && it.isNotEmpty() }
                val raw = if (prefix == null) spelling(input, preedit) else ""
                val (result, hasNext) = if (prefix != null) boundaryRows(session, state) { epoch == generation && effectiveRevision == requestId } to false
                    else nativePage(state, raw) { epoch == generation && effectiveRevision == requestId }
                val contextForPrediction = if (allowsPredictionContext) predictionContext else ""
                val ranked = if (input.isNotEmpty() && learning && allowsPredictionContext && ImeModelLayers.read(context.imeOptions()).l2 &&
                    OpenLessAndroidPreferences.strokeAssociationEnabled(context)) {
                    RimePrediction.rank(result, contextForPrediction)
                } else if (input.isEmpty() && effectiveOperation != "backspace" && allowsNextWordPrediction &&
                    (previousLength > 0 || effectiveOperation == "literal") && predictionContext.isNotEmpty()) {
                    val native = runCatching {
                        ImeModelLayers.read(context.imeOptions()).predict(contextForPrediction) { before ->
                            val values = request("predict", "", before).optJSONArray("candidates")
                            if (values == null) emptyList() else List(minOf(16, values.length())) { values.getString(it) }
                        }
                    }.getOrDefault(emptyList())
                    val personal = if (learning && OpenLessAndroidPreferences.strokeAssociationEnabled(context))
                        RimePrediction.history(contextForPrediction) { associations.picksFor(it) } else emptyList()
                    RimePrediction.next(contextForPrediction, emptyList(), native, personal)
                } else result
                var menu = if (input.isNotEmpty() && preedit.firstOrNull()?.let(::isPinyinHan) != true)
                    (if (allowsCorrection) probeMenu(input, ranked, prefix) { epoch == generation && effectiveRevision == requestId } else ranked).let {
                        val ordered = if (learning && allowsPredictionContext && prefix == null) savedPhrases.rank(input, it) else it
                        if (learning && allowsPredictionContext && prefix == null) ImeLocalTerms.merge(context.imeOptions(), input, ordered) else ordered
                    }
                else ranked
                if (allowsCorrection && menu.isEmpty() && prefix == null && input.isNotEmpty() && ImePinyinFallback.aliasSpellings(input).isNotEmpty())
                    menu = ImePinyinFallback.fallbackCandidates(input)
                val orderedMenu = rankedMenu(raw, menu)
                main.post {
                    if (epoch != generation || effectiveRevision != requestId) return@post
                    val displayed = if (predictionContext == contextForPrediction) orderedMenu else rankedMenu(raw, result)
                    publishedRequestId = effectiveRevision
                    recovery = null; statusHint = null
                    // Keep native selection indices separate from contextual and saved-phrase ranking.
                    encoding = input; preeditText = preedit; cursor = deliveredCursor; candidates = result; cloudChoices = emptySet()
                    candidateSession = deliveredSession; candidateEngineGeneration = deliveredGeneration
                    candidateRevision = state.optLong("revision")
                    resetPages(state, displayed, hasNext)
                    boundary = prefix
                    corrections = if (input.isEmpty()) emptySet() else displayed.toSet() - nativeIndices.keys
                    if (prefix != null) more = false
                    predictionRows = if (input.isEmpty()) displayed else emptyList()
                    imeStage("OL.ime.renderCandidates") { effectiveUpdate(displayed) }
                    if (prefix == null && preedit.firstOrNull()?.let(::isPinyinHan) != true) scheduleCloud(input, displayed, epoch, effectiveRevision, effectiveUpdate)
                }
            } catch (error: Throwable) {
                Log.e("OpenLessRime", "engine request failed: ${error.javaClass.simpleName}: ${error.message}", error)
                // Retain the native composition on a rejected stale selection or
                // failed editor write, rather than presenting an empty candidate bar.
                val failed = failureState()
                val recovered = runCatching {
                    val state = request("candidates", session, "")
                    val rows = state.getJSONArray("candidates")
                    val result = (0 until rows.length()).map { rows.getString(it) }
                    val input = state.optString("input")
                    workerInput = input
                    val preedit = state.optString("preedit").ifEmpty { input }
                    val recoveredSession = session
                    val recoveredGeneration = sessionGeneration
                    main.post {
                        if (epoch == generation && effectiveRevision == requestId) {
                            publishedRequestId = effectiveRevision
                            recovery = failed; statusHint = null
                            encoding = input; preeditText = preedit; candidates = result; cloudChoices = emptySet()
                            candidateSession = recoveredSession; candidateEngineGeneration = recoveredGeneration
                            val displayed = rankedMenu(spelling(input, preedit), result)
                            candidateRevision = state.optLong("revision"); resetPages(state, displayed); effectiveUpdate(displayed)
                        }
                    }
                }
                if (recovered.isFailure) {
                    val reason = error.message ?: error.javaClass.simpleName
                    main.post {
                        if (epoch == generation && effectiveRevision == requestId) {
                            publishedRequestId = effectiveRevision
                            recovery = failed; statusHint = "拼音引擎异常：$reason"
                            effectiveUpdate(emptyList())
                        }
                    }
                }
            } finally { /* InputTask releases admission and completion exactly once. */ }
        }
        if (!accepted) {
            pendingRequests.decrementAndGet(); completed()
            endQueueTrace()
            val rejected = batch
            if (rejected != null) synchronized(keyAdmission) { if (pendingKeys === rejected) pendingKeys = null }
            // A rejected key must not supersede accepted publication.
            requestId = if (rejected != null) rejected.base else requestId - 1
            statusHint = "输入队列已满，本次按键未接收，请稍后重试"
            (rejected?.update ?: update)(candidates)
            OpenLessNativeNotice.makeText(context, statusHint.orEmpty(), android.widget.Toast.LENGTH_SHORT).show()
        }
    }
    fun moveCursor(delta: Int, update: (List<String>) -> Unit) {
        submit("cursorRelative", delta.coerceIn(-1, 1).toString(), update)
    }
    fun setCursor(position: Int, update: (List<String>) -> Unit) {
        submit("cursor", position.toString(), update)
    }
    fun appendLetter(letter: Char, update: (List<String>) -> Unit) {
        if (outcomeUnknown()) { update(emptyList()); return }
        // While the engine is still initializing, keep the bounded per-key admission
        // contract (overflow reports the unaccepted key). Once ready, consecutive
        // letters coalesce so an arbitrarily fast burst cannot fill the queue.
        if (!ready()) { submit("key", letter.code.toString(), update); return }
        synchronized(keyAdmission) {
            val existing = pendingKeys
            if (existing != null) {
                existing.keys.append(letter)
                existing.revision = ++requestId
                existing.update = update
                return
            }
            val base = requestId
            val batch = KeyBatch(StringBuilder().append(letter), ++requestId, update, generation, base)
            pendingKeys = batch
            submit("keys", letter.toString(), update, batch = batch)
        }
    }
    fun backspace(update: (List<String>) -> Unit, deleteFromEditor: () -> Unit,
        valid: () -> Boolean = { true }, completed: () -> Unit = {}) {
        if (encoding.isEmpty() && predictionRows.isNotEmpty() && requestId == publishedRequestId) {
            publishedRequestId = ++requestId
            predictionRows = emptyList(); displayedRows = emptyList()
            resetAssociationContext()
            try {
                update(emptyList())
                if (valid()) deleteFromEditor()
            } finally { completed() }
            return
        }
        submit("backspace", "", update, deleteFromEditor, valid = valid, completed = completed)
    }
    private data class CommitHandle(val epoch: Long,val session: String,val generation: Long,val revision: Long,val index: Int,val external: Boolean)
    private var displayedRows: List<String> = emptyList()
    private var predictionRows: List<String> = emptyList()
    private val nativeIndices = HashMap<String, MutableList<Int>>()
    private var more = false
    private var inFlight: ImeRangeTicket? = null
    private fun indexRows(rows: List<String>, offset: Int) {
        rows.forEachIndexed { i, text -> nativeIndices.getOrPut(text) { ArrayList() }.add(offset + i) }
    }
    private fun resetPages(state: org.json.JSONObject, displayed: List<String>, hasNext: Boolean = state.optBoolean("candidateHasNext")) {
        corrections = emptySet(); boundary = null
        displayedRows = displayed; inFlight = null
        nativeIndices.clear(); indexRows(candidates, 0)
        more = hasNext && candidates.isNotEmpty()
    }
    private fun ticket() = ImeRangeTicket(generation, candidateSession, candidateEngineGeneration, candidateRevision, candidates.size, publishedRequestId)
    fun nextPageLoader(update: (List<String>) -> Unit): (() -> Unit)? {
        if (!more || statusHint() != null) return null
        val expected = ticket()
        val raw = spelling(encoding, preeditText)
        return load@{
            if (inFlight != null || ticket() != expected || requestId != expected.publication) return@load
            inFlight = expected
            worker.execute {
                val page = runCatching {
                    check(generation == expected.epoch && requestId == expected.publication && session == expected.session && engineGeneration() == expected.engine)
                    val response = request("candidates", session, "${expected.offset}@${expected.revision}")
                    check(expected.accepts(response))
                    nativePage(response, raw, expected.offset) { generation == expected.epoch && requestId == expected.publication }
                }.getOrNull()
                main.post {
                    if (inFlight != expected) return@post
                    inFlight = null
                    if (ticket() != expected || requestId != expected.publication || engineGeneration() != expected.engine) return@post
                    if (page == null) { more = false; update(displayedRows); return@post }
                    val (rows, hasNext) = page
                    more = hasNext && rows.isNotEmpty()
                    indexRows(rows, expected.offset)
                    candidates = candidates + rows
                    // Append without moving visible rows or changing duplicate occurrences.
                    displayedRows = displayedRows + ImePinyinSpace.rankSpelling(raw, rows)
                    update(displayedRows)
                }
            }
        }
    }
    fun candidateIdentity(text: String, occurrence: Int = 0): ImeCandidateIdentity {
        if (encoding.isEmpty() && text in predictionRows) return ImeCandidateIdentity(text, "rime-prediction", text, generation to publishedRequestId)
        val external = text in cloudChoices || text in corrections
        // Display occurrence 0 of an externally injected text is the injected
        // row itself (external, index -1) even when the same text also exists
        // natively; occurrences >=1 map to native occurrence-1. The old
        // `text !in nativeIndices` guard made occ0 compute getOrNull(-1) ->
        // index -1 with external=false (a dead tap) and shifted occ1 onto
        // native #0. Pure-local duplicates map occ k -> native index k.
        val injected = occurrence == 0 && external
        val index = if (injected) -1 else nativeIndices[text]?.getOrNull(if (external) occurrence - 1 else occurrence) ?: -1
        val handle = CommitHandle(generation,candidateSession,candidateEngineGeneration,candidateRevision,index,injected)
        val source = when { !injected -> "rime-local"; text in corrections -> "rime-correction"; else -> "rime-cloud" }
        return ImeCandidateIdentity(text,source,"$index:$text",handle)
    }
    // Selecting a segment advances the menu revision without changing get_input.
    // Only pages and reranks of the same native menu may retain exposed slots.
    private data class Menu(val epoch: Long, val session: String, val engine: Long, val revision: Long, val raw: String)
    fun compositionIdentity(): Any? = encoding.takeIf { it.isNotEmpty() }?.let {
        Menu(generation, candidateSession, candidateEngineGeneration, candidateRevision, it) to boundary
    }
    fun candidateSelection(text: String, update: (List<String>) -> Unit): () -> Unit = candidateSelection(text,update,candidateIdentity(text))
    fun candidateSelectionAt(text: String, update: (List<String>) -> Unit, occurrence: Int): () -> Unit = candidateSelection(text,update,candidateIdentity(text, occurrence))
    fun candidateSelection(text: String, update: (List<String>) -> Unit, identity: ImeCandidateIdentity): () -> Unit {
        if (identity.source == "rime-prediction") {
            val expected = generation to publishedRequestId
            return {
                if (identity.commitHandle == expected && expected == (generation to requestId) && encoding.isEmpty() && text in predictionRows) {
                    predictionRows = emptyList()
                    submit("literal", text, update)
                }
            }
        }
        val handle = identity.commitHandle as CommitHandle
        val epoch = handle.epoch
        val revision = handle.revision
        val targetSession = handle.session
        val targetGeneration = handle.generation
        val external = handle.external
        val index = handle.index
        return {
            if (epoch == generation && (external || index >= 0)) {
                submit(if (external) "external" else "select_absolute",
                    if (external) "$revision@$text" else "$index@$revision", update, selectionSession = targetSession, selectionGeneration = targetGeneration)
            }
        }
    }
    fun selectCandidate(text: String, update: (List<String>) -> Unit) = candidateSelectionAt(text, update, 0).invoke()
    fun selectCandidateAt(text: String, update: (List<String>) -> Unit, occurrence: Int) = candidateSelectionAt(text, update, occurrence).invoke()
    fun deleteCandidate(text: String, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit = {}) =
        candidateDeletionAt(text, update, onResult, 0).invoke()
    fun deleteCandidateAt(text: String, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit, occurrence: Int) =
        candidateDeletionAt(text, update, onResult, occurrence).invoke()

    fun candidateDeletion(text: String, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit = {}): () -> Unit {
        return candidateDeletion(candidateIdentity(text), update, onResult)
    }
    fun candidateDeletionAt(text: String, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit = {}, occurrence: Int = 0): () -> Unit {
        return candidateDeletion(candidateIdentity(text, occurrence), update, onResult)
    }
    fun candidateDeletion(identity: ImeCandidateIdentity, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit): () -> Unit {
        val handle = identity.commitHandle as CommitHandle
        val index = if (handle.external) -1 else handle.index
        val epoch = handle.epoch
        val targetRev = handle.revision
        val targetSession = handle.session
        val targetGeneration = handle.generation
        return deletion@{
            if (index < 0 || epoch != generation || recovery != null) { onResult(false); return@deletion }
            sealKeyBatch()
            val revision = ++requestId
            pendingRequests.incrementAndGet()
            val accepted = RimeTaskQueue.offerInput(this, { pendingRequests.decrementAndGet() }) deletionTask@{
                if (epoch != generation) return@deletionTask
                if (sessionGeneration != engineGeneration()) {
                    // Never query a destroyed handle: Rime may reuse it for a
                    // different controller. Recreate/replay on the normal path.
                    main.post {
                        if (epoch == generation && revision == requestId) { refresh(update); onResult(false) }
                    }
                    return@deletionTask
                }
                val deleted = runCatching {
                    if (epoch != generation || session != targetSession || sessionGeneration != targetGeneration ||
                        engineGeneration() != targetGeneration) return@runCatching false
                    request("delete_candidate", session, "$index@$targetRev")
                    true
                }.getOrDefault(false)
                if (epoch != generation || revision != requestId) return@deletionTask
                val refreshed = runCatching { request("candidates", session, "") }.getOrNull()
                main.post {
                    if (epoch != generation || revision != requestId) return@post
                    publishedRequestId = revision
                    if (refreshed != null) {
                        val input = refreshed.optString("input")
                        val preedit = refreshed.optString("preedit").ifEmpty { input }
                        val rows = refreshed.optJSONArray("candidates")
                        val result = if (rows == null) emptyList() else (0 until rows.length()).map { rows.getString(it) }
                        encoding = input; preeditText = preedit; candidates = result; cloudChoices = emptySet()
                        val displayed = rankedMenu(spelling(input, preedit), result)
                        candidateRevision = refreshed.optLong("revision"); resetPages(refreshed, displayed); update(displayed)
                    }
                    onResult(deleted)
                }
            }
            if (!accepted) {
                pendingRequests.decrementAndGet(); requestId--
                statusHint = "输入队列已满，本次操作未接收，请稍后重试"
                update(candidates); onResult(false)
                OpenLessNativeNotice.makeText(context, statusHint.orEmpty(), android.widget.Toast.LENGTH_SHORT).show()
            }
        }
    }
    private fun selectReorderedFirst(update: (List<String>) -> Unit): Boolean {
        if (requestId != publishedRequestId || recovery != null || encoding.isEmpty() || boundary != null ||
            candidateEngineGeneration != engineGeneration() || spelling(encoding, preeditText).isEmpty()) return false
        val first = displayedRows.firstOrNull() ?: return false
        if (first == candidates.firstOrNull() || !first.all(::isPinyinHan)) return false
        selectCandidate(first, update)
        return true
    }
    fun space(update: (List<String>) -> Unit) {
        if (!selectReorderedFirst(update)) submit("space", "", update)
    }
    fun confirmFirst(update: (List<String>) -> Unit, emptyAction: () -> Unit) {
        if (!selectReorderedFirst(update)) submit("confirmFirst", "", update, emptyAction)
    }
    fun finishPinyinForSwitch(update: (List<String>) -> Unit, done: (Boolean) -> Unit) {
        submit("commitRaw", "", update, completed = {
            main.post { done(!hasCompositionWork() && !outcomeUnknown()) }
        })
    }
    fun commitRawInput(update: (List<String>) -> Unit, emptyAction: () -> Unit) {
        submit("commitRaw", "", update, emptyAction)
    }
    fun insertLiteral(text: String, update: (List<String>) -> Unit) { submit("literal", text, update) }
    // A popup apostrophe is text, not the pinyin syllable-separator key.
    fun insertDirect(text: String, update: (List<String>) -> Unit) { submit("direct", text, update) }
    fun clear() {
        predictionRows = emptyList()
        resetAssociationContext()
        sealKeyBatch()
        generation++; requestId++; publishedRequestId = requestId; encoding = ""; preeditText = ""; cursor = -1; candidates = emptyList(); cloudChoices = emptySet()
        corrections = emptySet(); boundary = null
        recovery = null; statusHint = null; inFlight = null; more = false; displayedRows = emptyList(); nativeIndices.clear()
        RimeTaskQueue.cancelInput(this)
        worker.execute {
            try { if (session.isNotEmpty()) request("destroy", session, "") }
            catch (_: Throwable) {} finally { session = ""; workerInput = ""; workerCursor = -1; pending.reset(); pendingLiteral.reset() }
        }
    }
    // The input queue also belongs to other controllers and dictionary maintenance.
    fun shutdown() { clear(); cloudWorker.shutdownNow() }
    private fun cloudEnabled(): Boolean = learning && context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        .getBoolean("cloud_pinyin_enabled", false)

    private fun scheduleCloud(input: String, local: List<String>, epoch: Long, revision: Long, update: (List<String>) -> Unit) {
        if (!cloudEnabled() || !input.matches(Regex("[a-z']{2,64}"))) return
        main.postDelayed({
            if (!cloudEnabled() || epoch != generation || revision != requestId) return@postDelayed
            cloudWorker.execute {
                if (!cloudEnabled() || epoch != generation || revision != requestId) return@execute
                val rows = runCatching {
                    val json = org.json.JSONArray(OpenLessNative.nativeCloudPinyin(input))
                    (0 until json.length()).map { json.getString(it) }.filterNot(local::contains)
                }.getOrDefault(emptyList())
                main.post {
                    if (!cloudEnabled() || epoch != generation || revision != requestId || encoding != input) return@post
                    cloudChoices = rows.toSet() - nativeIndices.keys
                    displayedRows = displayedRows + cloudChoices
                    update(displayedRows)
                }
            }
        }, 180)
    }
    fun recordCommittedText(text: String) {
        val prior = previousWord
        previousWord = text.takeIf { learning && RimePrediction.word(it) }.orEmpty()
        if (prior.isNotEmpty() && previousWord.isNotEmpty()) {
            val epoch = generation
            worker.execute {
                if (epoch == generation && learning && OpenLessAndroidPreferences.strokeAssociationEnabled(context))
                    associations.record(prior, text)
            }
        }
        // Prediction context is personal learning state: a field that forbids
        // learning (learning=false, or a search/email/URI scene) must neither
        // update nor later reuse it. Normal chat keeps the verified update.
        if (!allowsPredictionContext) { previousWord = ""; return }
        predictionContext = RimePrediction.append(predictionContext, text)
    }
    fun associationContext(): String = if (allowsPredictionContext) predictionContext else ""
    fun resetAssociationContext() { predictionContext = ""; previousWord = "" }
}
