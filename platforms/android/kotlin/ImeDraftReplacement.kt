package com.openless.app

/** Pure planner determining how to replace draft text back into the host editor. */
internal object ImeDraftReplacement {
    sealed interface Plan

    /** The host's selection is the original; committing the new text replaces it. */
    object ReplaceSelection : Plan

    /** Select the absolute host range [start, end), then commit the new text. */
    data class SelectRange(val start: Int, val end: Int) : Plan

    /** Delete [before] chars before the host caret and [after] chars after it, then commit the new text. */
    data class DeleteAroundCaret(val before: Int, val after: Int) : Plan

    fun plan(
        original: String,
        before: String,
        selected: String,
        after: String,
        caretOffset: Int?,
        hintStart: Int?,
    ): Plan? {
        if (original.isEmpty()) return null
        val around = before + selected + after
        val caret = before.length
        val wanted = if (hintStart != null && caretOffset != null) hintStart - (caretOffset - caret) else null
        if (selected == original && (hintStart == null || caretOffset == hintStart)) return ReplaceSelection
        val start = locate(around, original, caret, wanted)
        if (start < 0) return null
        val end = start + original.length
        return when {
            caretOffset != null -> {
                val hostStart = caretOffset - caret + start
                SelectRange(hostStart, hostStart + original.length)
            }
            selected.isEmpty() && caret in start..end -> DeleteAroundCaret(caret - start, end - caret)
            else -> null
        }
    }

    /** Returns the index of [original] in [around] matching [wanted] or closest to [caret], or -1. */
    fun locate(around: String, original: String, caret: Int, wanted: Int?): Int {
        if (original.isEmpty()) return -1
        if (wanted != null) {
            if (wanted < 0 || wanted + original.length > around.length) return -1
            return if (around.regionMatches(wanted, original, 0, original.length)) wanted else -1
        }

        var best = -1
        var bestDistance = Int.MAX_VALUE
        var index = around.indexOf(original)
        while (index >= 0) {
            val end = index + original.length
            val distance = when {
                caret < index -> index - caret
                caret > end -> caret - end
                else -> 0
            }
            if (distance <= bestDistance) {
                bestDistance = distance
                best = index
            }
            index = around.indexOf(original, index + 1)
        }
        return best
    }
}
