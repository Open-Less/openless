package com.openless.app

/**
 * Final display order for Chinese candidates: strictly more characters
 * first, fewer characters later. Equal-length rows keep their provider
 * order (stable sort). Non-Chinese input (English words, punctuation,
 * symbols) is left untouched so Latin candidates are never reordered by
 * a grapheme count that does not apply to them.
 *
 * This only reorders the *displayed* list. Native selection still goes
 * through text + occurrence indices (see RimePinyinController), so
 * reordering here can never retarget a click to the wrong candidate.
 */
internal object ImeChineseCandidateOrder {
    fun isChineseCandidate(text: String): Boolean =
        text.isNotEmpty() && text.all(::isPinyinHan)

    /** 是否严格多字到少字（相等长度允许任意相对序）。 */
    fun isStrictByLength(rows: List<String>): Boolean {
        for (i in 1 until rows.size) {
            if (rows[i].length > rows[i - 1].length && isChineseCandidate(rows[i]) && isChineseCandidate(rows[i - 1])) return false
        }
        return true
    }

    /**
     * Stable sort by descending character count. Lists that are not
     * (mostly) Chinese candidates are returned unchanged.
     */
    fun byLengthDesc(rows: List<String>): List<String> {
        if (rows.size < 2) return rows
        val chinese = rows.count(::isChineseCandidate)
        if (chinese == 0) return rows
        if (chinese < rows.size) {
            // Mixed lists (e.g. a status row among Han candidates): stable
            // sort the whole list by length; short status rows sink to
            // the tail instead of being interleaved between longer words.
            return rows.sortedByDescending { it.length }
        }
        return rows.sortedByDescending { it.length }
    }

    /** Length key used by per-group sorting. */
    fun lengthOf(text: String): Int = if (isChineseCandidate(text)) text.length else 0
}
