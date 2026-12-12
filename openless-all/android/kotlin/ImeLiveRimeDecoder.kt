package com.openless.app

import android.content.Context
import java.util.concurrent.CompletableFuture
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Private, non-learning Rime session, separate from legacy controller. Coalesces to one
 * pending decode; models run on existing Rime domain, never the UI or Core actor thread. */
class ImeLiveRimeDecoder(context: Context, private val pinyin: Boolean = true, private val scheme: String = "full",
    private val initialize: (Context) -> Unit = { OpenLessRime.initialize(it) },
    private val generation: () -> Long = { OpenLessRime.sessionGeneration },
    private val request: (String, String, String) -> org.json.JSONObject = { op, session, arg -> OpenLessRime.request(op, session, arg) },
    override val fullPinyinRecall: Boolean = pinyin && scheme == "full",
) : ImeLiveDecoder {
    private val app = context.applicationContext
    private class Job(val raw: String, val prefixOnly: Boolean, val future: CompletableFuture<List<String>>)
    private val pending = AtomicReference<Job?>(null)
    private val running = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)
    private var session = ""
    private var sessionGeneration = -1L
    private val isWubi = scheme == "wubi86" || scheme == "wubi98"
    @Volatile private var hints: Map<String, String> = emptyMap()
    fun label(raw: String, text: String): String = if (isWubi) hints["$raw\u0000$text"]?.let { "$text $it" } ?: text else text
    override fun decode(raw: String): CompletableFuture<List<String>> = submit(raw, prefixOnly = false)
    override fun decodePrefix(raw: String): CompletableFuture<List<String>> = submit(raw, prefixOnly = true)

    private fun submit(raw: String, prefixOnly: Boolean): CompletableFuture<List<String>> {
        val result = CompletableFuture<List<String>>()
        if (isWubi && !Regex("[a-z]{1,4}").matches(raw)) { result.complete(emptyList()); return result }
        if (!pinyin || closed.get() || !Regex("[a-z'][a-z']{0,127}[，。！？；：、,.!?;:]?").matches(raw)) { result.complete(emptyList()); return result }
        pending.getAndSet(Job(raw, prefixOnly, result))?.future?.complete(emptyList())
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
                        initialize(app)
                        if (sessionGeneration != generation()) session = ""
                        if (session.isEmpty()) {
                            // The actor expands double-pinyin and T9 to canonical full pinyin.
                            // Never send those expanded queries to a double-pinyin schema again.
                            val schemaArg = when { isWubi -> scheme; fullPinyinRecall -> "android_full"; else -> "" }
                            session = request(if (isWubi) "create_wubi" else "create_exact", "", schemaArg).getString("session")
                            sessionGeneration = generation()
                        }
                        val input = job.raw.takeWhile { it in 'a'..'z' || it=='\'' }; val suffix = job.raw.substring(input.length)
                        fun replay(): org.json.JSONObject? {
                            request("clear", session, "")
                            for (c in input) { if (closed.get() || pending.get() != null) return null
                                if (request("key", session, c.code.toString()).optString("commit").isNotEmpty()) return null }
                            return request("candidates", session, "")
                        }
                        val state = replay(); val rows = state?.optJSONArray("candidates")
                        val valid = mutableListOf<String>()
                        val codes = mutableMapOf<String, String>()
                        if (rows != null) for (index in 0 until minOf(rows.length(), 128)) {
                            val label = rows.getString(index)
                            if (job.prefixOnly && (label.length != 1 || !isPinyinHan(label[0]))) continue
                            val fresh = replay() ?: break
                            if (fresh.optJSONArray("candidates")?.optString(index) != label) continue
                            var chosen = request("select_absolute", session, "$index@${fresh.getLong("revision")}")
                            // A segmented Rime choice may select only the first syllable.
                            // Finish it inside this private, non-learning session so the actor
                            // receives a whole-query sentence, never a partial consume claim.
                            val segmented = chosen.optString("commit").isEmpty() && chosen.optString("input").isNotEmpty()
                            if (segmented && !job.prefixOnly) {
                                chosen = request("confirm", session, "")
                            }
                            val committed = chosen.optString("commit")
                            // A confirm can echo an undecodable tail. Only all-Han
                            // confirmations are whole Chinese candidates for full pinyin.
                            if (committed.isNotEmpty() && chosen.optString("input").isEmpty() &&
                                (!fullPinyinRecall || !segmented || committed.all(::isPinyinHan))) {
                                valid.add(committed + suffix)
                                if (job.prefixOnly && valid.size == 16) break
                                if (isWubi) codes["${job.raw}\u0000$label"] = state?.optJSONArray("comments")?.optString(index).orEmpty().ifEmpty { "〔${job.raw}〕" }
                            }
                        }
                        hints = codes
                        job.future.complete(if (job.prefixOnly) valid else ImeContactNames.complete(job.raw,valid,
                            (ImeContactNames.names(app) + ImeContextSources.read(app,"contacts") + ImeContextSources.read(app,"calendar")).distinct()))
                    } catch (_: Exception) { if (session.isNotEmpty() && sessionGeneration == generation()) runCatching { request("destroy",session, "") }; session = ""; job.future.complete(emptyList()) }
                }
            } finally {
                running.set(false)
                if (pending.get() != null && !closed.get()) schedule()
                if (closed.get() && session.isNotEmpty() && sessionGeneration == generation()) { runCatching { request("destroy", session, "") }; session = "" }
            }
        }
    }
    fun close() {
        closed.set(true); pending.getAndSet(null)?.future?.complete(emptyList())
        if (!running.get()) RimeTaskQueue.executor.execute { if (session.isNotEmpty() && sessionGeneration == generation()) { runCatching { request("destroy", session, "") }; session = "" } }
    }
}
