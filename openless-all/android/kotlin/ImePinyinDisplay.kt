package com.openless.app

/** Display-only parsing keeps complete syllables ahead of abbreviated initials. */
internal fun pinyinDisplaySegments(raw: String): String {
    if (raw.length !in 2..129 || raw.any { it !in 'a'..'z' }) return raw
    val complete = ImePinyinPrior.segmented(raw, 129)
    if (complete != raw || ImePinyinPrior.complete(raw)) return complete
    val edge = ImePinyinPrior.forDisplay(raw)
    if (edge != raw) return edge
    val cost = IntArray(raw.length + 1) { Int.MAX_VALUE }
    val ends = IntArray(raw.length)
    cost[raw.length] = 0
    for (i in raw.indices.reversed()) {
        for (j in minOf(i + 6, raw.length) downTo i + 1) {
            val part = raw.substring(i, j)
            val whole = ImePinyinPrior.complete(part)
            val initial = part.length == 1 && part[0] in "bpmfdtnlgkhjqxrzcswy" || part in listOf("zh", "ch", "sh")
            if ((!whole && !initial) || cost[j] == Int.MAX_VALUE) continue
            val next = cost[j] + if (whole) 1 else raw.length + 1
            if (next < cost[i]) {
                cost[i] = next
                ends[i] = j
            }
        }
    }
    if (ends[0] == 0) return raw
    return buildString {
        var i = 0
        while (i < raw.length) {
            if (isNotEmpty()) append(' ')
            append(raw, i, ends[i])
            i = ends[i]
        }
    }
}

/** Rime renders selected segments as Han, but get_input and our editor use the
 * original spelling. Only accept a preedit whose remaining letters match it. */
internal class ImePinyinDisplay private constructor(spelling: String, private val offsets: IntArray) {
    // One UTF-16 unit per boundary preserves both synthetic and typed caret offsets.
    val text = spelling
    fun caret(rawCursor: Int): Int = offsets.indexOfFirst { it >= rawCursor }.let { index ->
        when {
            index < 0 -> text.length
            index > 0 && offsets[index] > rawCursor -> text.offsetByCodePoints(index, -1)
            else -> index
        }
    }

    fun hit(index: Int): Int = offsets[index.coerceIn(offsets.indices)]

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
            val selected = preedit.take(ImeChineseCandidateOrder.prefixEnd(preedit))
            val remaining = preedit.drop(selected.length).trim().replace(separators, " ").trim()
            val tail = remaining.split(' ').joinToString(" ", transform = ::pinyinDisplaySegments)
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
                return ImePinyinDisplay(tail.replace(' ', '\''), offsets)
            }
            var start = raw.length
            for (letter in letters.reversed()) {
                while (start > 0 && raw[start-1] == '\'') start--
                if (start == 0 || !raw[--start].equals(letter, ignoreCase = true)) return literal()
            }
            if ((start == 0) != selected.isEmpty() || start < selected.codePointCount(0, selected.length) || raw.endsWith('\'')) return literal()
            val text = StringBuilder(selected)
            if (raw.any { it.isSurrogate() } || tail.any { it.isSurrogate() }) return literal()
            val offsets = mutableListOf<Int>().apply { repeat(selected.length + 1) { add(0) } }
            // Converted segments remain atomic unless the draft already contains literal Han.
            if (raw.take(start) == selected) {
                for (i in 1..selected.length) offsets[i] = i
            } else offsets[selected.length] = start
            var pos = start
            fun append(c: Char, offset: Int) { text.append(c); offsets.add(offset) }
            for (c in tail) {
                if (c == ' ') {
                    if (raw.getOrNull(pos) == '\'') {
                        while (raw.getOrNull(pos) == '\'') append('\'', ++pos)
                    } else append('\'', pos)
                } else {
                    // The decoder may omit a manually typed boundary, even inside zh/ch/sh.
                    while (raw.getOrNull(pos) == '\'') append('\'', ++pos)
                    append(c, ++pos)
                }
            }
            return ImePinyinDisplay(text.toString(), offsets.toIntArray())
        }
    }
}
