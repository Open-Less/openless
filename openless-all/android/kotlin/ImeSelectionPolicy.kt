package com.openless.app

/** Editor selection range in absolute UTF-16 offsets (anchor may exceed active). */
internal data class ImeSelectionRange(val anchor: Int, val active: Int)

/** Shared extended-grapheme editing policy; all offsets are UTF-16. */
internal object ImeSelectionPolicy {

    fun extend(
        text: CharSequence?,
        startOffset: Int,
        selectionStart: Int,
        selectionEnd: Int,
        previous: ImeSelectionRange?,
        direction: Int,
    ): ImeSelectionRange? {
        if (text == null) return null
        if (direction != -1 && direction != 1) return null
        if (startOffset < 0) return null
        if (selectionStart < 0 || selectionEnd < 0) return null

        val spanLength = text.length
        val maxAbsolute = startOffset.toLong() + spanLength.toLong()
        if (maxAbsolute < 0L || maxAbsolute > Int.MAX_VALUE.toLong()) return null

        val liveStartAbsolute = startOffset.toLong() + selectionStart.toLong()
        val liveEndAbsolute = startOffset.toLong() + selectionEnd.toLong()
        if (liveStartAbsolute < 0L || liveStartAbsolute > maxAbsolute) return null
        if (liveEndAbsolute < 0L || liveEndAbsolute > maxAbsolute) return null

        val liveStartLocal = (liveStartAbsolute - startOffset).toInt()
        val liveEndLocal = (liveEndAbsolute - startOffset).toInt()
        if (isInsideSurrogatePair(text, liveStartLocal) || isInsideSurrogatePair(text, liveEndLocal)) {
            return null
        }

        val liveMin = minOf(liveStartAbsolute, liveEndAbsolute)
        val liveMax = maxOf(liveStartAbsolute, liveEndAbsolute)
        val reusable = previous != null &&
            minOf(previous.anchor, previous.active).toLong() == liveMin &&
            maxOf(previous.anchor, previous.active).toLong() == liveMax

        val anchor: Int
        val baseActiveLocal: Int
        if (reusable) {
            val kept = previous
            if (kept.anchor < startOffset || kept.anchor > maxAbsolute) return null
            if (kept.active < startOffset || kept.active > maxAbsolute) return null
            val keptAnchorLocal = kept.anchor - startOffset
            val keptActiveLocal = kept.active - startOffset
            if (isInsideSurrogatePair(text, keptAnchorLocal) ||
                isInsideSurrogatePair(text, keptActiveLocal)
            ) {
                return null
            }
            anchor = kept.anchor
            baseActiveLocal = keptActiveLocal
        } else {
            anchor = liveStartAbsolute.toInt()
            baseActiveLocal = liveEndLocal
        }

        if (!isBoundary(text, anchor - startOffset) || !isBoundary(text, baseActiveLocal)) return null
        val nextLocal = move(text, baseActiveLocal, direction)
        val nextAbsolute = startOffset.toLong() + nextLocal.toLong()
        if (nextAbsolute < 0L || nextAbsolute > maxAbsolute) return null
        return ImeSelectionRange(anchor, nextAbsolute.toInt())
    }

    // Android's ICU implements Unicode extended grapheme clusters (including
    // emoji ZWJ, modifiers, regional-indicator pairs and combining marks).
    private fun iterator(text: CharSequence): android.icu.text.BreakIterator =
        android.icu.text.BreakIterator.getCharacterInstance(java.util.Locale.ROOT).apply { setText(text.toString()) }

    fun isBoundary(text: CharSequence, offset: Int): Boolean =
        offset in 0..text.length && iterator(text).isBoundary(offset)

    fun floor(text: CharSequence, offset: Int): Int {
        val at = offset.coerceIn(0, text.length)
        val breaks = iterator(text)
        return if (breaks.isBoundary(at)) at else breaks.preceding(at).coerceAtLeast(0)
    }

    fun ceil(text: CharSequence, offset: Int): Int {
        val at = offset.coerceIn(0, text.length)
        val breaks = iterator(text)
        return if (breaks.isBoundary(at)) at else breaks.following(at).let { if (it < 0) text.length else it }
    }

    fun move(text: CharSequence, offset: Int, direction: Int): Int {
        val at = offset.coerceIn(0, text.length)
        val breaks = iterator(text)
        return (if (direction < 0) breaks.preceding(at) else breaks.following(at))
            .let { if (it < 0) { if (direction < 0) 0 else text.length } else it }
    }

    private fun isInsideSurrogatePair(text: CharSequence, index: Int): Boolean {
        if (index <= 0 || index >= text.length) return false
        return Character.isHighSurrogate(text[index - 1]) && Character.isLowSurrogate(text[index])
    }
}
