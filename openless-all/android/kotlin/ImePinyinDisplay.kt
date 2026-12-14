package com.openless.app

/** Rime renders selected segments as Han, but get_input and our editor use the
 * original spelling. Only accept a preedit whose remaining letters match it. */
internal class ImePinyinDisplay private constructor(spelling: String, private val offsets: IntArray) {
    // One UTF-16 unit per boundary preserves both synthetic and typed caret offsets.
    val text = spelling.replace(' ', '\'').replace('’', '\'')
    fun caret(rawCursor: Int): Int = offsets.indexOfFirst { it >= rawCursor }.let { index ->
        when {
            index < 0 -> text.length
            index > 0 && offsets[index] > rawCursor -> index - 1
            else -> index
        }
    }

    fun render(cursor: Int): String = caret(cursor).let { text.take(it) + "│" + text.drop(it) }
    fun hit(cursor: Int?, index: Int): Int = offsets[(if (cursor != null && index > caret(cursor)) index - 1 else index).coerceIn(offsets.indices)]

    companion object {
        private val separators = Regex("[ '’]+")

        fun from(raw: String, preedit: String?): ImePinyinDisplay {
            fun literal() = ImePinyinDisplay(raw, IntArray(raw.length + 1).also { map ->
                var n = 0
                for (i in raw.indices) {
                    if (!Character.isHighSurrogate(raw[i]) || i + 1 == raw.length || !Character.isLowSurrogate(raw[i+1])) n++
                    map[i+1] = n
                }
            })
            if (preedit.isNullOrBlank()) return literal()
            val selected = preedit.takeWhile(::isPinyinHan)
            val remaining = preedit.drop(selected.length).trim().replace(separators, " ").trim()
            val tail = if (' ' in remaining) remaining else ImePinyinPrior.segmented(remaining)
            val letters = tail.replace(" ", "")
            if (letters.isEmpty()) return literal()
            if (raw.any { it in '2'..'9' } && raw.all { it in '2'..'9' || it == '\'' } &&
                selected.isEmpty() && letters.all { it in 'a'..'z' } &&
                ImeChineseCodes.t9(letters).startsWith(raw.replace("'", ""))) {
                val offsets = IntArray(tail.length + 1)
                var pos = 0
                tail.forEachIndexed { i, c ->
                    if (raw.getOrNull(pos) == '\'') pos++
                    if (c != ' ' && pos < raw.length) pos++
                    offsets[i + 1] = if (pos == raw.length && i < tail.lastIndex) pos - 1 else pos
                }
                offsets[tail.length] = raw.length
                return ImePinyinDisplay(tail, offsets)
            }
            var start = raw.length
            for (letter in letters.reversed()) {
                while (start > 0 && raw[start-1] == '\'') start--
                if (start == 0 || !raw[--start].equals(letter, ignoreCase = true)) return literal()
            }
            if ((start == 0) != selected.isEmpty() || start < selected.length || raw.endsWith('\'')) return literal()
            val text = selected + tail
            if (raw.any { it.isSurrogate() } || text.any { it.isSurrogate() }) return literal()
            val offsets = IntArray(text.length + 1)
            // An already converted segment is atomic; do not invent syllable
            // lengths for its individual Han characters (abbreviations, fuzzy input).
            if (raw.take(start) == selected) {
                // The live actor already stores literal Han in its editable draft.
                for (i in 1..selected.length) offsets[i] = i
            } else offsets[selected.length] = start
            var pos = start
            for ((index, c) in tail.withIndex()) {
                if (c != ' ') {
                    while (pos < raw.length && raw[pos] == '\'') pos++
                    pos++
                } else if (raw.getOrNull(pos) == '\'') pos++
                offsets[selected.length + index + 1] = pos
            }
            return ImePinyinDisplay(text, offsets)
        }
    }
}
