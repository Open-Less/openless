package com.openless.app

/** Editor selection range in absolute UTF-16 offsets (anchor may exceed active). */
internal data class ImeSelectionRange(val anchor: Int, val active: Int)

/** Pure single-step codepoint selection extender in absolute UTF-16 offsets. */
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

        val nextLocal = when (direction) {
            1 -> if (baseActiveLocal >= spanLength) baseActiveLocal
            else Character.offsetByCodePoints(text, baseActiveLocal, 1)
            else -> if (baseActiveLocal <= 0) baseActiveLocal
            else Character.offsetByCodePoints(text, baseActiveLocal, -1)
        }
        val nextAbsolute = startOffset.toLong() + nextLocal.toLong()
        if (nextAbsolute < 0L || nextAbsolute > maxAbsolute) return null
        return ImeSelectionRange(anchor, nextAbsolute.toInt())
    }

    private fun isInsideSurrogatePair(text: CharSequence, index: Int): Boolean {
        if (index <= 0 || index >= text.length) return false
        return Character.isHighSurrogate(text[index - 1]) && Character.isLowSurrogate(text[index])
    }
}
