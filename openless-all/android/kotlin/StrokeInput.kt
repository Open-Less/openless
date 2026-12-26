package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** Stateless prefix lookup: never replay strokes through an auto-committing Rime session. */
internal class StrokeInputRepository(context: Context) {
    private val appContext = context.applicationContext
    private val executor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "openless-stroke-query").apply { isDaemon = true }
    }
    private val main = Handler(Looper.getMainLooper())

    private val userFrequency = StrokeUserFrequency.strokeCodes(context)

    // Confined to the query executor. TSV is in Unicode order, not frequency order.
    private val strokeEntries by lazy {
        val counts = appContext.assets.open("stroke-frequency.tsv").bufferedReader().useLines { lines ->
            lines.associate { it.substringBefore('\t') to (it.substringAfter('\t').toLongOrNull() ?: 0L) }
        }
        appContext.assets.open("stroke.dict.tsv").bufferedReader().useLines { lines ->
            lines.map { it.substringBefore('\t') to it.substringAfter('\t') }
                .sortedByDescending { counts[it.first] ?: 0L }.toList()
        }
    }
    private val queryEpoch = AtomicInteger(0)

    fun preloadAsync() {
        executor.execute { runCatching { strokeEntries } }
    }

    fun searchAsync(pattern: String, predictionContext: String, callback: (List<String>) -> Unit) {
        val epoch = queryEpoch.incrementAndGet()
        executor.execute {
            if (epoch != queryEpoch.get()) return@execute
            val result = if (pattern.isEmpty()) emptyList() else runCatching {
                val candidates = fallbackCandidates(pattern)
                val ranked = if (ImeModelLayers.read(appContext.imeOptions()).l2)
                    RimePrediction.rank(candidates, predictionContext) else candidates
                rankWithUserPicks(pattern, ranked)
            }.getOrElse { failure ->
                android.util.Log.w("OpenLessStroke", "stroke query failed: ${failure.javaClass.simpleName}")
                emptyList()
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
        executor.shutdown()
    }

    private fun rankWithUserPicks(pattern: String, candidates: List<String>): List<String> {
        val entries = candidates.map { it to pattern }
        return rankStrokeCandidates(entries, pattern, userFrequency.picksFor(pattern).filter { it.first in candidates }, MAX_CANDIDATES) { 0L }
    }

    internal fun fallbackCandidates(pattern: String): List<String> =
        strokeMatches(pattern, strokeEntries, MAX_CANDIDATES)

    private companion object {
        const val MAX_CANDIDATES = 36
    }
}

/** Exact characters precede longer completions, preserving frequency within both groups. */
internal fun strokeMatches(pattern: String, entries: List<Pair<String, String>>, limit: Int): List<String> {
    if (pattern.isEmpty() || limit <= 0 || pattern.any { it !in "hspnz*" }) return emptyList()
    val exact = linkedSetOf<String>()
    val longer = linkedSetOf<String>()
    for ((word, code) in entries) {
        if (code.length != pattern.length && longer.size >= limit) continue
        if (!strokeCodeMatches(pattern, code)) continue
        if (code.length == pattern.length) exact += word else longer += word
        if (exact.size == limit) break
    }
    return (exact + longer).take(limit)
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
