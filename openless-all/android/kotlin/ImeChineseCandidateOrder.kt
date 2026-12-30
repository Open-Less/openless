package com.openless.app

/**
 * Final display order for Chinese candidates: strictly more characters
 * first, fewer later. Equal lengths keep provider order (stable sort).
 * A list with no Han candidate is returned unchanged.
 *
 * Only the displayed copy is reordered; native selection indices are
 * untouched, so clicks always resolve to the tapped candidate.
 */
internal object ImeChineseCandidateOrder {
    fun isChineseCandidate(text: String): Boolean =
        text.isNotEmpty() && text.all { it in '\u3400'..'\u9fff' }

    fun byLengthDesc(rows: List<String>): List<String> {
        if (rows.size < 2 || rows.none(::isChineseCandidate)) return rows
        return rows.sortedByDescending { it.length }
    }

    fun lengthOf(text: String): Int = if (isChineseCandidate(text)) text.length else 0
}
