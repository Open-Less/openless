package com.openless.app

import android.content.Context
import java.util.concurrent.CompletableFuture
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Private, non-learning Rime session, separate from legacy controller. Coalesces to one
 * pending decode; models run on existing Rime domain, never the UI or Core actor thread. */
class ImeLiveRimeDecoder(context: Context, private val pinyin: Boolean = true, private val scheme: String = "full") : ImeLiveDecoder {
    private val app = context.applicationContext
    private class Job(val raw: String, val future: CompletableFuture<List<String>>, val incremental: Boolean)
    private var previous = ""
    private val optional = lazy { ImeLiveRimeDecoder(app, pinyin, scheme) }
    private val pending = AtomicReference<Job?>(null)
    private val running = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)
    private var session = ""
    private val isWubi = scheme == "wubi86" || scheme == "wubi98"
    @Volatile private var hints: Map<String, String> = emptyMap()
    fun label(raw: String, text: String): String = if (isWubi) hints["$raw\u0000$text"]?.let { "$text $it" } ?: text else text
    override fun decode(raw: String): CompletableFuture<List<String>> = decodeIncremental(raw, false)
    override fun decodeIncremental(raw: String, enabled: Boolean): CompletableFuture<List<String>> {
        if (!enabled && !closed.get()) return optional.value.submit(raw, false)
        return submit(raw, enabled)
    }
    private fun submit(raw: String, enabled: Boolean): CompletableFuture<List<String>> {
        val result = CompletableFuture<List<String>>()
        if (isWubi && !Regex("[a-z]{1,4}").matches(raw)) { result.complete(emptyList()); return result }
        if (!pinyin || closed.get() || !Regex("[a-z'][a-z']{0,127}[，。！？；：、,.!?;:]?").matches(raw)) { result.complete(emptyList()); return result }
        pending.getAndSet(Job(raw, result, enabled))?.future?.complete(emptyList())
        schedule(); return result
    }
    override fun predict(before: String): CompletableFuture<List<String>> {
        val result=CompletableFuture<List<String>>()
        if(closed.get()||before.isEmpty()){result.complete(emptyList());return result}
        RimeTaskQueue.executor.execute {
            if(closed.get()){result.complete(emptyList());return@execute}
            try {
                OpenLessRime.initialize(app)
                val values=OpenLessRime.request("predict","",before.takeLast(8)).optJSONArray("candidates")
                result.complete(if(values==null)emptyList() else (0 until minOf(values.length(),16)).map{values.getString(it)}.filter{it.isNotEmpty()}.distinct())
            } catch(_:Exception){result.complete(emptyList())}
        }
        return result
    }
    private fun schedule() {
        if (!running.compareAndSet(false, true)) return
        RimeTaskQueue.executor.execute {
            try {
                while (!closed.get()) {
                    val job = pending.getAndSet(null) ?: break
                    try {
                        OpenLessRime.initialize(app)
                        if (session.isEmpty()) session = OpenLessRime.request(if (isWubi) "create_wubi" else "create_exact", "", if (isWubi) scheme else "").getString("session")
                        val input = job.raw.takeWhile { it in 'a'..'z' || it=='\'' }; val suffix = job.raw.substring(input.length)
                        val append = job.incremental && previous.isNotEmpty() && input.length > previous.length && input.startsWith(previous)
                        val state = if (closed.get() || pending.get() != null) null else OpenLessRime.request(if(append) "decode_append" else "decode_batch", session, if(append) "$previous\n$input" else input)
                        previous = ""
                        val rows = state?.optJSONArray("structuredCandidates")
                        val valid = mutableListOf<String>()
                        val codes = mutableMapOf<String, String>()
                        val facts = mutableMapOf<String, org.json.JSONObject>()
                        if (state != null && rows != null && !closed.get() && pending.get() == null &&
                            state.optString("session") == session && state.optString("input") == input &&
                            state.optString("commit").isEmpty()) for (index in 0 until minOf(rows.length(), 16)) {
                            val row = rows.getJSONObject(index)
                            val label = row.optString("text")
                            // Bind rank/span to this exact native session/revision, not text equality.
                            if (row.optInt("index", -1) == index &&
                                row.optString("identity") == "$session:${state.optLong("revision")}:$index" &&
                                !row.isNull("source") && row.optString("source").isNotEmpty() &&
                                row.optLong("revision", -1) == state.optLong("revision") &&
                                row.optBoolean("fullConsumption") && !row.isNull("consumeStart") &&
                                !row.isNull("consumeEnd") && row.optInt("consumeStart", -1) == 0 &&
                                row.optInt("consumeEnd", -1) == input.length && label.isNotEmpty()) {
                                valid.add(label + suffix)
                                facts.putIfAbsent(label + suffix, org.json.JSONObject().put("rank",index).put("consume_start",0).put("consume_end",input.length))
                                if (isWubi) codes["${job.raw}\u0000$label"] = row.optString("comment").ifEmpty { "〔${job.raw}〕" }
                            }
                        }
                        hints = codes
                        if(job.incremental && state != null && state.optString("input") == input && state.optString("commit").isEmpty()) previous = input
                        val completed = ImeContactNames.complete(job.raw,valid,ImeContactNames.names(app))
                        job.future.complete(ImeDecodedRows(completed, completed.map { facts[it] }))
                    } catch (_: Exception) { previous = ""; if (session.isNotEmpty()) runCatching { OpenLessRime.request("destroy",session) }; session = ""; job.future.complete(emptyList()) }
                }
            } finally {
                running.set(false)
                if (pending.get() != null && !closed.get()) schedule()
                if (closed.get() && session.isNotEmpty()) { runCatching { OpenLessRime.request("destroy", session) }; session = "" }
            }
        }
    }
    fun close() {
        closed.set(true)
        if (optional.isInitialized()) optional.value.close()
        pending.getAndSet(null)?.future?.complete(emptyList())
        if (!running.get()) RimeTaskQueue.executor.execute { if (session.isNotEmpty()) { runCatching { OpenLessRime.request("destroy", session) }; session = "" } }
    }
}
