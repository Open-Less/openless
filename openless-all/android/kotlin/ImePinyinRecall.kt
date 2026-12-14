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

    /** One edit only. Prefer fewer complete syllables; never search arbitrary Rime initials. */
    fun corrections(input: String): List<Pair<String, Int>> {
        if (input.length !in 3..24 || input.any { it !in 'a'..'z' }) return emptyList()
        val variants = linkedSetOf<String>()
        for (i in 1 until input.length) if (input[i] == input[i-1]) variants += input.removeRange(i-1, i)
        for (i in 1 until input.length) if (input[i] != input[i-1])
            variants += input.replaceRange(i-1, i+1, "${input[i]}${input[i-1]}")
        // Same-row vowel slips (u/i, i/o, ...) are common and often still legal syllables.
        for (i in input.indices.sortedByDescending { input[it] in "aeiouv" }) for (key in neighbors.getValue(input[i]))
            variants += input.replaceRange(i, i+1, key.toString())
        return variants.map { it to units(it) }.filter { (word, size) ->
            size >= 2 || (word.length < input.length && size == 1)
        }.sortedBy { it.second }.take(8)
    }

    fun improve(input: String, rows: List<String>, current: () -> Boolean, whole: Set<String> = rows.toSet(),
                decode: (String) -> CompletableFuture<List<String>>): CompletableFuture<List<String>> {
        fun phrase(text: String, count: Int) = count > 0 && text.length == count && text.all(::isPinyinHan)
        if (input.length !in 3..24 || input.any { it !in 'a'..'z' } || !current()) return CompletableFuture.completedFuture(rows)
        val count = units(input)
        val repeated = (1 until input.length).any { input[it] == input[it-1] }
        if (!repeated && (input.length < 4 || count == 1 || whole.count { phrase(it, count) } >= 3))
            return CompletableFuture.completedFuture(rows)
        val variants = corrections(input)
        fun probe(index: Int, found: List<String>): CompletableFuture<List<String>> {
            if (!current() || index == variants.size || found.size >= 3) {
                if (!current() || found.isEmpty()) return CompletableFuture.completedFuture(rows)
                val keep = if (rows.firstOrNull()?.let { phrase(it, count) } == true) 1 else 0
                return CompletableFuture.completedFuture((rows.take(keep) + found + rows.drop(keep)).distinct())
            }
            val (variant, size) = variants[index]
            return decode(variant).handle { values, error ->
                if (error == null) values.firstOrNull { phrase(it, size) } else null
            }.thenCompose { hit -> probe(index + 1, if (hit == null || hit in rows || hit in found) found else found + hit) }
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
