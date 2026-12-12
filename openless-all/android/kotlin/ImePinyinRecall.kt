package com.openless.app

import java.util.concurrent.CompletableFuture

internal fun isPinyinHan(c: Char): Boolean = c in '\u3400'..'\u9fff'

internal object ImePinyinRecall {
    private val spelling = Regex("[a-zA-Z]+(?:'[a-zA-Z]*)*[，。！？；：、,.!?;:]?")
    fun isSpelling(raw: String) = raw.length <= 129 && spelling.matches(raw)
    fun showCandidate(raw: String, text: String) = !text.equals(raw, ignoreCase = true)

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
