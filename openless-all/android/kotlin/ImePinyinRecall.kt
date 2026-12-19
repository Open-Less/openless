package com.openless.app

import java.util.concurrent.CompletableFuture

internal fun isPinyinHan(c: Char): Boolean = c in '\u3400'..'\u9fff'

internal object ImePinyinRecall {
    private val spelling = Regex("[a-zA-Z]+(?:'[a-zA-Z]*)*[，。！？；：、,.!?;:]?")
    fun isSpelling(raw: String) = raw.length <= 129 && spelling.matches(raw)
    fun showCandidate(raw: String, text: String) = !text.equals(raw, ignoreCase = true)

    // Only leading boundaries are selectable: selecting one must never drop intervening input.
    fun boundaries(draft: String): List<String> {
        val run = draft.dropWhile(::isPinyinHan).substringBefore('\'')
        if (run.isEmpty() || run.any { it !in 'a'..'z' }) return emptyList()
        return (minOf(6, run.length) downTo 1).map(run::take)
            .filter { it.length == 1 || ImePinyinPrior.complete(it) || it in listOf("zh", "ch", "sh") }
    }

    /** Explicit rail choices retain ambiguous splits (xi'an versus xian). */
    fun remainder(draft: String, path: String): String? {
        var rest = draft.dropWhile(::isPinyinHan)
        for (part in path.split('\'')) {
            if (part !in boundaries(rest)) return null
            rest = rest.drop(part.length).removePrefix("'")
        }
        return rest
    }

    fun leading(raw: String): String? {
        val options = boundaries(raw)
        val first = ImePinyinPrior.segmented(raw.substringBefore('\'')).substringBefore(' ')
        return first.takeIf { it in options && ImePinyinPrior.complete(it) } ?: options.firstOrNull()
    }

    private val neighbors = buildMap<Char, List<Char>> {
        val keys = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm").flatMapIndexed { y, row ->
            row.mapIndexed { x, c -> Triple(c, x + listOf(0.0, .25, .75)[y], y) }
        }
        for ((c, x, y) in keys) put(c, keys.filter { (other, u, v) ->
            other != c && kotlin.math.abs(y - v) <= 1 && kotlin.math.abs(x - u) <= 1
        }.sortedBy { kotlin.math.abs(it.third - y) }.map { it.first })
    }

    private fun units(input: String) = ImePinyinPrior.segmented(input).split(' ')
        .takeIf { it.all(ImePinyinPrior::complete) }?.size ?: 0

    /** One edit only. Prefer fewer complete syllables; never search arbitrary Rime initials.
     *  The probe budget grows with the syllable count so a long sentence keeps the same
     *  share of correction probes as a short one, but the ordering is unchanged: fewest
     *  syllables first (the pre-existing preference that surfaces deletion repairs such
     *  as `nihaoo -> nihao` ahead of equal-length neighbour slips). Only the budget
     *  scales, so long inputs are not starved of probes while short-input behaviour
     *  (including the pinned C2 regression cases) is preserved exactly. */
    fun corrections(input: String): List<Pair<String, Int>> {
        if (input.length !in 3..24 || input.any { it !in 'a'..'z' }) return emptyList()
        val variants = linkedSetOf<String>()
        for (i in 1 until input.length) if (input[i] == input[i-1]) variants += input.removeRange(i-1, i)
        for (i in 1 until input.length) if (input[i] != input[i-1])
            variants += input.replaceRange(i-1, i+1, "${input[i]}${input[i-1]}")
        // Same-row vowel slips (u/i, i/o, ...) are common and often still legal syllables.
        for (i in input.indices.sortedByDescending { input[it] in "aeiouv" }) for (key in neighbors.getValue(input[i]))
            variants += input.replaceRange(i, i+1, key.toString())
        val scored = variants.map { it to units(it) }.filter { (word, size) ->
            size >= 2 || (word.length < input.length && size == 1)
        }.sortedBy { it.second }
        // Budget scales with the original syllable count (8 at <=3 syllables --
        // including a doubled-letter tail such as nihaoo = ni|hao|o, which must
        // stay within the pinned 8-probe short-input contract -- then +3 per
        // extra syllable, cap 20); ordering stays fewest-syllables-first as before.
        val budget = (8 + 3 * maxOf(0, units(input) - 3)).coerceAtMost(20)
        return scored.take(budget)
    }

    /**
     * Adaptive recall for long inputs. The number of exact whole-sentence rows worth
     * keeping, the correction quota and the "already strong" threshold all scale with
     * the syllable count instead of staying at the old fixed 1/3/3, so the share of
     * multi-character rows no longer swings with input length: a 2-syllable input
     * behaves exactly as before, while a 6-syllable sentence keeps up to 3 exact rows
     * and accepts up to 5 corrections before the exact recall counts as strong.
     * A leading run of exact short words (2-3 chars) at the top of [rows] is always
     * preserved verbatim above the inserted corrections, so high-quality short
     * candidates are never displaced by a corrected long phrase.
     */
    /**
     * Total probe budget for [improve]. Each variant costs a full native
     * round trip (set_spelling + candidates + select_absolute); without a
     * deadline a 20-variant long sentence serially blocks the worker and
     * every later key queues behind it. The deadline bounds *probing*
     * only: on expiry the corrections already found are merged and
     * returned, or the original [rows] when none were found yet.
     */
    const val PROBE_BUDGET_MS = 120L

    fun improve(input: String, rows: List<String>, current: () -> Boolean, whole: Set<String> = rows.toSet(),
                deadlineNanos: Long = System.nanoTime() + PROBE_BUDGET_MS * 1_000_000L,
                decode: (String) -> CompletableFuture<List<String>>): CompletableFuture<List<String>> {
        // Pure-Han phrase check by code point via the shared order key: a mixed
        // row ("你好abc") keys 0 and an Extension-B glyph keys 1, so neither
        // a mixed row nor a surrogate-pair miscount can be kept/probed as a
        // whole-sentence phrase (UTF-16 length + Char isPinyinHan did both).
        fun phrase(text: String, count: Int) = count > 0 && ImeChineseCandidateOrder.lengthOf(text) == count
        if (input.length !in 3..24 || input.any { it !in 'a'..'z' } || !current()) return CompletableFuture.completedFuture(rows)
        val count = units(input)
        val keepExact = when {
            count <= 2 -> 1
            count <= 4 -> 2
            else -> 3
        }
        val quota = when {
            count <= 2 -> 3
            count <= 4 -> 4
            else -> 5
        }
        val strongAt = keepExact + 2
        val repeated = (1 until input.length).any { input[it] == input[it-1] }
        if (!repeated && (input.length < 4 || count == 1 || whole.count { phrase(it, count) } >= strongAt))
            return CompletableFuture.completedFuture(rows)
        val variants = corrections(input)
        fun probe(index: Int, found: List<String>): CompletableFuture<List<String>> {
            // Deadline expiry behaves like exhausting the variant list:
            // stop probing and fall through to the merge below with
            // whatever was already found (or original rows if none).
            val expired = System.nanoTime() - deadlineNanos >= 0
            if (!current() || expired || index == variants.size || found.size >= quota) {
                if (!current() || found.isEmpty()) return CompletableFuture.completedFuture(rows)
                // Preserve the leading exact block: count-length whole rows first (up to
                // the adaptive keep), then a leading run of exact 2-3 char short words
                // -- but never more than keepExact rows total, so a corrected phrase
                // still lands inside the visible head instead of after a long block.
                // When the original input has no complete segmentation (count == 0)
                // there is no whole row to keep; the short-word run alone applies.
                var keep = 0
                while (keep < rows.size && keep < keepExact && phrase(rows[keep], count)) keep++
                while (keep < rows.size && keep < keepExact && ImeChineseCandidateOrder.lengthOf(rows[keep]) in 2..3) keep++
                // Corrections join the final long-to-short menu order:
                // sort the merged head (kept exact rows + corrections +
                // the following rows) instead of splicing short
                // corrections after exact phrases. The kept block above
                // still bounds how many exact rows survive at the head
                // when several corrections tie at the same length.
                val merged = (rows.take(keep) + found + rows.drop(keep)).distinct()
                return CompletableFuture.completedFuture(ImeChineseCandidateOrder.byLengthDesc(merged))
            }
            val (variant, size) = variants[index]
            return decode(variant).handle { values, error ->
                if (error == null) values.firstOrNull { phrase(it, size) } else null
            }.thenCompose { hit -> probe(index + 1, if (hit == null || hit in rows || hit in found) found else (found + hit).sortedByDescending { ImeChineseCandidateOrder.lengthOf(it) }) }
        }
        return probe(0, emptyList())
    }

    data class Prefix(val consumeEnd: Int, val characters: List<String>)

    /** Only ask Rime for a single syllable (or initial) prefix, never commit the tail. */
    fun fallback(raw: String, whole: List<List<String>>, current: () -> Boolean,
                 decode: (String) -> CompletableFuture<List<String>>): CompletableFuture<Prefix?> {
        val input = raw.lowercase().takeWhile { it in 'a'..'z' || it == '\'' }
        val suffix = raw.substring(input.length)
        if (!isSpelling(raw) || input.length < 2 || whole.any { rows -> rows.any { text ->
                val han = text.removeSuffix(suffix)
                han.isNotEmpty() && han.all(::isPinyinHan)
            } }) return CompletableFuture.completedFuture(null)
        val firstRun = input.substringBefore('\'')
        fun probe(end: Int): CompletableFuture<Prefix?> {
            if (end == 0 || !current()) return CompletableFuture.completedFuture(null)
            return decode(firstRun.take(end)).handle { rows, error ->
                if (error != null) emptyList() else rows.filter { it.length == 1 && isPinyinHan(it[0]) }.distinct().take(16)
            }.thenCompose { rows ->
                if (rows.isEmpty()) probe(end - 1)
                else {
                    val consume = end + if (input.getOrNull(end) == '\'') 1 else 0
                    CompletableFuture.completedFuture(if (current() && consume < raw.length) Prefix(consume, rows) else null)
                }
            }
        }
        return probe(minOf(6, firstRun.length, input.length - 1))
    }
}
