package com.openless.app

import android.content.Context
import java.util.concurrent.CompletableFuture
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Private, non-learning Rime session, separate from legacy controller. Coalesces to one
 * pending decode; models run on existing Rime domain, never the UI or Core actor thread. */
class ImeLiveRimeDecoder(context: Context, private val pinyin: Boolean = true, private val scheme: String = "full") : ImeLiveDecoder {
    private val app = context.applicationContext
    private class Job(val raw: String, val future: CompletableFuture<List<String>>)
    private val pending = AtomicReference<Job?>(null)
    private val running = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)
    private var session = ""
    private val isWubi = scheme == "wubi86" || scheme == "wubi98"
    @Volatile private var hints: Map<String, String> = emptyMap()
    fun label(raw: String, text: String): String = if (isWubi) hints["$raw\u0000$text"]?.let { "$text $it" } ?: text else text
    override fun decode(raw: String): CompletableFuture<List<String>> {
        val result = CompletableFuture<List<String>>()
        if (isWubi && !Regex("[a-z]{1,4}").matches(raw)) { result.complete(emptyList()); return result }
        if (!pinyin || closed.get() || !Regex("[a-z'][a-z']{0,127}[，。！？；：、,.!?;:]?").matches(raw)) { result.complete(emptyList()); return result }
        pending.getAndSet(Job(raw, result))?.future?.complete(emptyList())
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
                        fun replay(): org.json.JSONObject? {
                            OpenLessRime.request("clear", session)
                            for (c in input) { if (closed.get() || pending.get() != null) return null
                                if (OpenLessRime.request("key", session, c.code.toString()).optString("commit").isNotEmpty()) return null }
                            return OpenLessRime.request("candidates", session)
                        }
                        val state = replay(); val rows = state?.optJSONArray("candidates")
                        val valid = mutableListOf<String>()
                        val codes = mutableMapOf<String, String>()
                        if (rows != null) for (index in 0 until minOf(rows.length(), 16)) {
                            val fresh = replay() ?: break
                            val label = rows.getString(index)
                            if (fresh.optJSONArray("candidates")?.optString(index) != label) continue
                            val chosen = OpenLessRime.request("select_absolute", session, "$index@${fresh.getLong("revision")}")
                            // Preview in PRIVATE Rime session only, never editor writes/learning.
                            // Partial candidates lack a scalar consume contract, so omit them.
                            if (chosen.optString("commit") == label && chosen.optString("input").isEmpty()) {
                                valid.add(label + suffix)
                                if (isWubi) codes["${job.raw}\u0000$label"] = state?.optJSONArray("comments")?.optString(index).orEmpty().ifEmpty { "〔${job.raw}〕" }
                            }
                        }
                        hints = codes
                        job.future.complete(ImeContactNames.complete(job.raw,valid,ImeContactNames.names(app)))
                    } catch (_: Exception) { if (session.isNotEmpty()) runCatching { OpenLessRime.request("destroy",session) }; session = ""; job.future.complete(emptyList()) }
                }
            } finally {
                running.set(false)
                if (pending.get() != null && !closed.get()) schedule()
                if (closed.get() && session.isNotEmpty()) { runCatching { OpenLessRime.request("destroy", session) }; session = "" }
            }
        }
    }
    fun close() {
        closed.set(true); pending.getAndSet(null)?.future?.complete(emptyList())
        if (!running.get()) RimeTaskQueue.executor.execute { if (session.isNotEmpty()) { runCatching { OpenLessRime.request("destroy", session) }; session = "" } }
    }
}
