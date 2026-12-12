package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Build
import android.os.Trace
import android.os.Looper
import android.util.Log
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

// Perfetto sections carry no arguments, text, or key values. No per-key file log.
private inline fun <T> imeStage(name: String, action: () -> T): T {
    Trace.beginSection(name)
    try { return action() } finally { Trace.endSection() }
}

/** The common Rime engine owns composition; the host owns target-editor writes. */
internal class RimePinyinController(context: Context) {
    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val worker = RimeTaskQueue.executor
    private val cloudWorker = Executors.newSingleThreadExecutor()
    @Volatile private var generation = 0L
    @Volatile private var requestId = 0L
    @Volatile private var learning = false
    @Volatile private var encoding = ""
    @Volatile private var preeditText = ""
    @Volatile private var statusHint: String? = null
    @Volatile private var candidates: List<String> = emptyList()
    private var exposedOwner = ""
    private var candidateRevision = -1L
    private var session = ""
    private var sessionGeneration = 0L
    private val pending = RimeDelivery()
    private val pendingLiteral = RimeDelivery()
    private val owner get() = "$sessionGeneration:$session"
    private var visible = emptyList<RimeCandidateToken>()
    fun token(index: Int) = visible.getOrNull(index)
    private fun tokens(state: org.json.JSONObject, epoch: Long, id: String): List<RimeCandidateToken> {
        val rows = state.optJSONArray("structuredCandidates") ?: return emptyList()
        val revision = state.getLong("revision")
        return (0 until rows.length()).map { i ->
            val row = rows.getJSONObject(i)
            check(row.getLong("revision") == revision && row.getInt("index") == state.getInt("candidateOffset") + i)
            check(row.getString("identity") == "${state.getString("session")}:$revision:${row.getInt("index")}")
            RimeCandidateToken(id, epoch, row.getLong("revision"), row.getInt("index"), row.getString("text"),
                row.optString("source"), row.optInt("consumeStart", -1).takeIf { it >= 0 }, row.optInt("consumeEnd", -1).takeIf { it >= 0 })
        }
    }
    private fun expose(id: String, revision: Long, rows: List<RimeCandidateToken>): List<String> {
        if (exposedOwner != id || candidateRevision != revision) {
            exposedOwner = id; candidateRevision = revision; visible = rows
        }
        candidates = visible.map { it.text }
        return candidates
    }
    private var commit: (String) -> Boolean = { false }
    @Volatile private var predictionContext = ""
    fun bindCommit(handler: (String) -> Boolean) { commit = handler }
    fun currentEncoding(): String = encoding
    fun currentPreedit(): String = preeditText.ifEmpty { encoding }
    fun statusHint(): String? = statusHint
    fun isEmpty(): Boolean = encoding.isEmpty()
    fun preload() { OpenLessRime.preloadAsync(context) }
    fun setLearningAllowed(allowed: Boolean) { learning = allowed; clear(); resetAssociationContext() }
    fun refresh(update: (List<String>) -> Unit) { submit("state", "", update) }
    private fun deliver(text: String, epoch: Long): Boolean = onEditor(epoch) { commit(text) }
    private fun onEditor(epoch: Long, action: () -> Boolean): Boolean {
        val ready = CountDownLatch(1)
        val delivery = AtomicInteger(0) // waiting, executing, complete, cancelled
        var accepted = false
        var unknown = false
        if (!main.post {
            if (!delivery.compareAndSet(0, 1)) { ready.countDown(); return@post }
            try { if (epoch == generation) accepted = imeStage("OL.ime.editor") { action() } }
            catch (_: Throwable) { unknown = true }
            finally { delivery.set(2); ready.countDown() }
        }) return false
        if (!ready.await(5, TimeUnit.SECONDS)) {
            if (delivery.compareAndSet(0, 3)) return false
            // A write already executing must finish before allowing a retry.
            ready.await()
        }
        check(!unknown && epoch == generation) { "Editor outcome unknown" }
        return accepted
    }
    private fun submit(operation: String, argument: String, update: (List<String>) -> Unit, emptyAction: (() -> Unit)? = null, token: RimeCandidateToken? = null) {
        val epoch = generation
        val revision = ++requestId
        if (!OpenLessRime.isReady && operation != "state") {
            statusHint = "词库初始化中…"
            main.post {
                if (epoch == generation && revision == requestId && !OpenLessRime.isReady) update(candidates)
            }
        }
        val traceQueue = Build.VERSION.SDK_INT >= 29 && Trace.isEnabled()
        if (traceQueue) Trace.beginAsyncSection("OL.ime.queue", revision.toInt())
        worker.execute {
            if (Build.VERSION.SDK_INT >= 29 && traceQueue) Trace.endAsyncSection("OL.ime.queue", revision.toInt())
            try {
                if (epoch != generation) return@execute
                OpenLessRime.initialize(context)
                // A dictionary import/export or a fuzzy-pinyin redeploy closed every native session.
                if (session.isNotEmpty() && sessionGeneration != OpenLessRime.sessionGeneration) {
                    // A failed editor write still belongs to this editor even if
                    // maintenance closed the native session before its retry.
                    session = ""
                }
                if (session.isEmpty()) {
                    sessionGeneration = OpenLessRime.sessionGeneration
                    session = OpenLessRime.request("create", "", if (learning) "learning" else "private").getString("session")
                }
                val id = owner
                if (token != null && (token.session != id || token.epoch != epoch)) return@execute
                pending.drain(id, { deliver(it, epoch) }) { OpenLessRime.request("ack", session) }
                pendingLiteral.drain(id, { deliver(it, epoch) }) {}
                // Inspect the native composition on the worker, after all earlier keys.
                // UI snapshots may lag behind fast typing or an in-flight commit.
                var state = if (operation in listOf("backspace", "space", "confirmFirst", "literal", "commitRaw"))
                    imeStage("OL.ime.state") { OpenLessRime.request("state_light", session) } else org.json.JSONObject()
                val composing = state.optString("input").isNotEmpty()
                val nativeOperation = when (operation) {
                    "backspace", "space", "confirmFirst" -> if (composing) "key" else "state"
                    "literal" -> if (argument == "'" && composing) "key" else "confirm"
                    "commitRaw" -> if (composing) "clear" else "state"
                    else -> operation
                }
                val rawBeforeClear = if (operation == "commitRaw" && composing) state.optString("input") else ""
                val nativeArgument = when (operation) {
                    "backspace" -> "65288"
                    "space", "confirmFirst" -> "32"
                    "literal" -> if (argument == "'" && composing) "39" else argument
                    "commitRaw" -> ""
                    else -> argument
                }
                if (!composing && operation in listOf("backspace", "space", "confirmFirst", "commitRaw")) {
                    if (operation == "space") pendingLiteral.stage(" ")
                    else check(onEditor(epoch) { emptyAction?.invoke(); true }) { "Editor unavailable" }
                } else {
                    state = imeStage("OL.ime.operation") { OpenLessRime.request(nativeOperation, session, nativeArgument) }
                }
                if (operation == "literal" && nativeOperation == "confirm") pendingLiteral.stage(argument)
                if (rawBeforeClear.isNotEmpty()) pendingLiteral.stage(rawBeforeClear)
                pending.stage(state.optString("commit"), id)
                pending.drain(id, { deliver(it, epoch) }) { state = OpenLessRime.request("ack", session) }
                pendingLiteral.drain(id, { deliver(it, epoch) }) {}
                if (epoch != generation || revision != requestId) return@execute
                val input = state.optString("input")
                val preedit = state.optString("preedit").ifEmpty { input }
                val result = tokens(state, epoch, id)
                val contextForPrediction = predictionContext
                val ranked = if (input.isNotEmpty() && learning &&
                    OpenLessAndroidPreferences.strokeAssociationEnabled(context)) {
                    RimePrediction.rank(result, contextForPrediction) { it.text }
                } else result
                main.post {
                    if (epoch != generation || revision != requestId) return@post
                    val displayed = expose(id, state.getLong("revision"), if (predictionContext == contextForPrediction) ranked else result)
                    statusHint = null
                    encoding = input; preeditText = preedit
                    imeStage("OL.ime.renderCandidates") { update(displayed) }
                    scheduleCloud(input, displayed, epoch, revision, update)
                }
            } catch (error: Throwable) {
                Log.e("OpenLessRime", "engine request failed: ${error.javaClass.simpleName}: ${error.message}", error)
                // Retain the native composition on a rejected stale selection or
                // failed editor write, rather than presenting an empty candidate bar.
                val recovered = runCatching {
                    val id = owner
                    val unknown = pending.phase == RimeDelivery.Phase.Unknown || pendingLiteral.phase == RimeDelivery.Phase.Unknown
                    val state = OpenLessRime.request("candidates", session)
                    val result = tokens(state, epoch, id)
                    val input = state.optString("input")
                    val preedit = state.optString("preedit").ifEmpty { input }
                    main.post {
                        if (epoch == generation && revision == requestId) {
                            statusHint = if (unknown) "上屏状态未知，请检查并重新聚焦" else null
                            encoding = input; preeditText = preedit
                            update(expose(id, state.getLong("revision"), result))
                        }
                    }
                }
                if (recovered.isFailure) {
                    val reason = error.message ?: error.javaClass.simpleName
                    main.post {
                        if (epoch == generation && revision == requestId) {
                            statusHint = "拼音引擎异常：$reason"
                            update(emptyList())
                        }
                    }
                }
            }
        }
    }
    fun expand(update: (List<String>) -> Unit) {
        val first = visible.firstOrNull { it.index >= 0 } ?: return
        val offset = visible.maxOf { it.index } + 1
        val request = requestId
        worker.execute {
            if (first.session != owner || request != requestId) return@execute
            val page = runCatching { OpenLessRime.request("candidates", session, "$offset@${first.revision}") }.getOrNull() ?: return@execute
            val rows = runCatching { tokens(page, first.epoch, first.session) }.getOrNull() ?: return@execute
            main.post {
                if (request != requestId || first.epoch != generation || visible.maxOfOrNull { it.index } != offset - 1) return@post
                visible = visible + rows
                update(visible.map { it.text })
            }
        }
    }
    fun appendLetter(letter: Char, update: (List<String>) -> Unit) {
        submit("key", letter.code.toString(), update)
    }
    fun backspace(update: (List<String>) -> Unit, deleteFromEditor: () -> Unit) {
        submit("backspace", "", update, deleteFromEditor)
    }
    fun selectCandidate(token: RimeCandidateToken, update: (List<String>) -> Unit) {
        if (token !in visible) return
        if (token.index < 0) submit("external", "${token.revision}@${token.text}", update, token = token)
        else submit("select_absolute", "${token.index}@${token.revision}", update, token = token)
    }
    fun deleteCandidate(token: RimeCandidateToken, update: (List<String>) -> Unit, onResult: (Boolean) -> Unit = {}) {
        val index = token.index
        if (index < 0 || token !in visible) { onResult(false); return }
        val epoch = generation
        val revision = ++requestId
        val targetRev = token.revision
        worker.execute {
            val deleted = runCatching {
                if (epoch != generation || session.isEmpty() || token.session != owner || token.epoch != epoch) return@runCatching false
                OpenLessRime.request("delete_candidate", session, "$index@$targetRev")
                true
            }.getOrDefault(false)
            if (epoch != generation || revision != requestId) return@execute
            val refreshed = runCatching { OpenLessRime.request("candidates", session) }.getOrNull()
            main.post {
                if (epoch != generation || revision != requestId) return@post
                if (refreshed != null) {
                    val input = refreshed.optString("input")
                    val preedit = refreshed.optString("preedit").ifEmpty { input }
                    encoding = input; preeditText = preedit
                    update(expose(token.session, refreshed.getLong("revision"), tokens(refreshed, epoch, token.session)))
                }
                onResult(deleted)
            }
        }
    }
    fun space(update: (List<String>) -> Unit) { submit("space", "", update) }
    fun confirmFirst(update: (List<String>) -> Unit, emptyAction: () -> Unit) {
        submit("confirmFirst", "", update, emptyAction)
    }
    fun commitRawInput(update: (List<String>) -> Unit, emptyAction: () -> Unit) {
        submit("commitRaw", "", update, emptyAction)
    }
    fun insertLiteral(text: String, update: (List<String>) -> Unit) { submit("literal", text, update) }
    fun clear() {
        visible = emptyList()
        generation++; requestId++; encoding = ""; preeditText = ""; candidates = emptyList(); exposedOwner = ""; candidateRevision = -1L
        worker.execute {
            try { if (session.isNotEmpty()) OpenLessRime.request("destroy", session) }
            catch (_: Throwable) {} finally { session = ""; pending.reset(); pendingLiteral.reset() }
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
                    visible = visible + rows.distinct().filterNot { text -> visible.any { it.text == text } }
                        .map { RimeCandidateToken(exposedOwner, epoch, candidateRevision, -1, it, "cloud", null, null) }
                    update(visible.map { it.text })
                }
            }
        }, 180)
    }
    fun recordCommittedText(text: String) {
        if (learning) predictionContext = RimePrediction.append(predictionContext, text)
    }
    fun associationContext(): String = predictionContext
    fun resetAssociationContext() { predictionContext = "" }
}
