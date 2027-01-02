package com.openless.app

internal enum class ImeFeedbackIntent { TAP, FUNCTION, SELECTION, LOCK, DANGER }

/** User strength remains the master gain; all recipes have a bounded duration. */
internal object ImeFeedbackRecipe {
    data class Pulse(val duration: Long, val amplitude: Int)
    fun pulse(intent: ImeFeedbackIntent, duration: Long, amplitude: Int): Pulse {
        val gain = when (intent) {
            ImeFeedbackIntent.TAP -> 0.65
            ImeFeedbackIntent.FUNCTION -> 0.9
            ImeFeedbackIntent.SELECTION -> 1.15
            ImeFeedbackIntent.LOCK -> 1.35
            ImeFeedbackIntent.DANGER -> 1.55
        }
        return Pulse((duration.coerceIn(1, 50) * gain).toLong().coerceIn(1, 65),
            (amplitude.coerceIn(1, 255) * gain).toInt().coerceIn(1, 255))
    }
}

/** Maps the explicit display-only caret to a raw Unicode code-point cursor. */
internal object ImePreeditMapping {
    fun display(raw: String, cursor: Int): String {
        val index = raw.offsetByCodePoints(0, cursor.coerceIn(0, raw.codePointCount(0, raw.length)))
        return raw.substring(0, index) + "│" + raw.substring(index)
    }
    fun rawCursor(raw: String, cursor: Int, displayOffset: Int): Int {
        val caret = raw.offsetByCodePoints(0, cursor.coerceIn(0, raw.codePointCount(0, raw.length)))
        var offset = displayOffset.coerceIn(0, raw.length + 1)
        if (offset > caret) offset--
        // A shaping hit must not split a surrogate pair.
        if (offset in 1 until raw.length && Character.isLowSurrogate(raw[offset]) && Character.isHighSurrogate(raw[offset - 1])) offset--
        return raw.codePointCount(0, offset)
    }
}
