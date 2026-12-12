package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** Five-stroke lookup backed by Rime's stroke schema with host-side wildcard and pick ranking. */
internal class StrokeInputRepository(context: Context) {
    private val appContext = context.applicationContext
    private val executor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "openless-stroke-query").apply { isDaemon = true }
    }
    private val main = Handler(Looper.getMainLooper())

    private val builtInEntries = listOf(
        "你" to "psh", "好" to "ny", "我" to "psh", "是" to "hs", "的" to "p", "不" to "h",
        "了" to "z", "在" to "sh", "人" to "p", "有" to "h", "这" to "z", "个" to "p",
        "上" to "hs", "中" to "s", "国" to "s", "大" to "h", "为" to "n", "来" to "h",
    )

    private val userFrequency = StrokeUserFrequency.strokeCodes(context)

    private var session = ""
    private var sessionGeneration = -1L
    private val loading = Any()
    private val wildcardLoading = Any()
    private var strokeEntries: List<Pair<String, String>>? = null
    private val queryEpoch = AtomicInteger(0)

    fun preloadAsync() {
        executor.execute { runCatching { ensureSession() } }
    }

    fun searchAsync(pattern: String, predictionContext: String, callback: (List<String>) -> Unit) {
        val epoch = queryEpoch.incrementAndGet()
        executor.execute {
            val result = if (pattern.isEmpty()) emptyList() else runCatching {
                rankWithUserPicks(pattern, RimePrediction.rank(queryRime(pattern), predictionContext))
            }.getOrElse { failure ->
                android.util.Log.w("OpenLessStroke", "rime stroke query failed: ${failure.javaClass.simpleName}")
                rankWithUserPicks(pattern, fallbackCandidates(pattern))
            }
            main.post { if (epoch == queryEpoch.get()) callback(result) }
        }
    }

    fun recordPick(pattern: String, candidate: String, wasTop: Boolean) {
        executor.execute {
            if (shouldRecordStrokePick(wasTop, userFrequency.score(pattern, candidate) > 0.0)) {
                userFrequency.record(pattern, candidate)
            }
        }
    }

    fun shutdown() {
        queryEpoch.incrementAndGet()
        executor.execute {
            if (session.isNotEmpty()) {
                runCatching { RimeTaskQueue.run { OpenLessRime.request("destroy", session) } }
            }
            session = ""
        }
        executor.shutdown()
    }

    private fun ensureSession() {
        if (session.isNotEmpty() && sessionGeneration == OpenLessRime.sessionGeneration) return
        synchronized(loading) {
            if (session.isNotEmpty() && sessionGeneration == OpenLessRime.sessionGeneration) return
            OpenLessRime.initialize(appContext)
            val created = OpenLessRime.createSession("stroke")
            session = created.first
            sessionGeneration = created.second
        }
    }

    private fun queryRime(pattern: String): List<String> {
        if ('*' in pattern) return wildcardCandidates(pattern)
        return RimeTaskQueue.run {
            ensureSession()
            queryCode(pattern)
        }
    }

    private fun wildcardCandidates(pattern: String): List<String> = synchronized(wildcardLoading) {
        if (strokeEntries == null) {
            strokeEntries = runCatching {
                appContext.assets.open("rime/stroke.dict.yaml").bufferedReader().useLines { lines ->
                    lines.mapNotNull { line ->
                        val fields = line.split('	', limit = 2)
                        val code = fields.getOrNull(1)
                        if (fields.size == 2 && fields[0].isNotEmpty() &&
                            !fields[0].startsWith("#") && code != null &&
                            code.isNotEmpty() && code.all { it in STROKE_KEYS }) {
                            fields[0] to code
                        } else null
                    }.toList()
                }
            }.getOrDefault(emptyList())
        }
        val entries = strokeEntries.orEmpty()
        if (entries.isEmpty()) {
            return@synchronized RimeTaskQueue.run {
                ensureSession()
                val merged = LinkedHashSet<String>()
                for (code in expandStrokePattern(pattern)) merged += queryCode(code)
                merged.take(MAX_CANDIDATES)
            }
        }
        filterStrokeEntries(pattern, entries, MAX_CANDIDATES)
    }

    private fun queryCode(code: String): List<String> {
        OpenLessRime.request("clear", session)
        for (stroke in code) {
            if (stroke !in STROKE_KEYS) return emptyList()
            OpenLessRime.request("key_light", session, stroke.code.toString())
        }
        var state = OpenLessRime.request("candidates", session)
        val rows = mutableListOf<String>()
        rows += strings(state)
        val revision = state.optLong("revision")
        if (state.optBoolean("candidateHasNext")) {
            state = OpenLessRime.request("candidates", session, "8@$revision")
            rows += strings(state)
        }
        return rows
    }

    private fun strings(state: org.json.JSONObject): List<String> {
        val rows = state.optJSONArray("candidates") ?: return emptyList()
        return (0 until rows.length()).mapNotNull { rows.optString(it).takeIf(String::isNotEmpty) }
    }

    private fun rankWithUserPicks(pattern: String, candidates: List<String>): List<String> {
        val entries = candidates.map { it to pattern }
        return rankStrokeCandidates(entries, pattern, userFrequency.picksFor(pattern), MAX_CANDIDATES) { 0L }
    }

    private fun fallbackCandidates(pattern: String): List<String> =
        builtInEntries.filter { strokeCodeMatches(pattern, it.second) }.map { it.first }

    private companion object {
        const val MAX_CANDIDATES = 36
    }
}

internal fun filterStrokeEntries(
    pattern: String,
    entries: List<Pair<String, String>>,
    limit: Int,
): List<String> {
    val merged = LinkedHashSet<String>()
    for ((character, code) in entries) {
        if (strokeCodeMatches(pattern, code)) {
            merged += character
            if (merged.size >= limit) break
        }
    }
    return merged.toList()
}

private val STROKE_KEYS = listOf('h', 's', 'p', 'n', 'z')

private const val MAX_EXHAUSTIVE_WILDCARDS = 4

/** Expands wildcard `*` patterns into concrete stroke codes (exhaustive up to 4 wildcards). */
internal fun expandStrokePattern(pattern: String): List<String> {
    val wildcards = pattern.count { it == '*' }
    if (wildcards == 0) return listOf(pattern)
    val expanded = minOf(wildcards, MAX_EXHAUSTIVE_WILDCARDS)
    var combinations = 1
    repeat(expanded) { combinations *= STROKE_KEYS.size }
    return List(combinations) { combination -> concreteStrokeCode(pattern, expanded, combination) }
}

/** Builds one concrete stroke code for [combination] across the expanded wildcards. */
private fun concreteStrokeCode(pattern: String, expanded: Int, combination: Int): String {
    val code = StringBuilder(pattern.length)
    var remaining = combination
    var seen = 0
    for (stroke in pattern) {
        if (stroke != '*') {
            code.append(stroke)
            continue
        }
        if (seen < expanded) {
            var divisor = 1
            repeat(expanded - seen - 1) { divisor *= STROKE_KEYS.size }
            code.append(STROKE_KEYS[(remaining / divisor) % STROKE_KEYS.size])
            remaining %= divisor
        } else {
            code.append(STROKE_KEYS[combination % STROKE_KEYS.size])
        }
        seen++
    }
    return code.toString()
}

internal fun strokeCodeMatches(pattern: String, code: String): Boolean {
    if (pattern.length > code.length) return false
    return pattern.indices.all { index -> pattern[index] == '*' || pattern[index] == code[index] }
}

/** Ranks matching candidates by personal picks first, then remaining Rime entries up to [limit]. */
internal fun rankStrokeCandidates(
    entries: List<Pair<String, String>>,
    pattern: String,
    picks: List<Pair<String, Double>>,
    limit: Int,
    frequencyOf: (String) -> Long,
): List<String> {
    val result = LinkedHashSet<String>()
    picks.filter { it.second > 0.0 }
        .sortedWith(compareByDescending<Pair<String, Double>> { it.second }.thenByDescending { frequencyOf(it.first) })
        .forEach { if (result.size < limit) result += it.first }
    for ((char, code) in entries) {
        if (result.size >= limit) break
        if (char !in result && strokeCodeMatches(pattern, code)) result += char
    }
    return result.toList()
}

internal fun shouldRecordStrokePick(wasTop: Boolean, alreadyLearned: Boolean): Boolean = !wasTop || alreadyLearned
