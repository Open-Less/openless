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
    // A second sort at the strip must not bury characters behind all two-Han words.
    // Leave the default conversion, non-Han slots and original row objects intact.
    fun <T> diverseHead(rows: List<T>, label: (T) -> String): List<T> {
        if (rows.size < 3 || hanCount(label(rows.first())) < 3) return rows
        val single = rows.firstOrNull { hanCount(label(it)) == 1 } ?: return rows
        val word = rows.firstOrNull { hanCount(label(it)) == 2 }
        val head = listOfNotNull(word, single)
        val rest = rows.drop(1).filter { row -> isChineseCandidate(label(row)) && head.none { it === row } }
        val ordered = (head + rest).iterator()
        return rows.mapIndexed { i, row -> if (i > 0 && isChineseCandidate(label(row))) ordered.next() else row }
    }

    // A late page can reinterpret whole syllables as initials. Only constrain
    // inferred splits when the leading conversion confirms the complete reading.
    // Run after the length mix so later pages cannot bury a verified local choice.
    fun <T> liveMenu(raw: String, rows: List<T>, end: (T) -> Int, label: (T) -> String): List<T> {
        val mixed = mergedPinyin(raw, rows, label)
        if (mixed.size < 3 || raw.length !in 4..32 || raw.any { it !in 'a'..'z' }) return mixed
        val sentence = label(mixed.first())
        val count = hanCount(sentence)
        if (count < 4 || end(mixed.first()) in 1 until raw.length) return mixed
        val units = ImePinyinPrior.segmented(raw).split(' ')
        if (units.size != count || !units.all(ImePinyinPrior::complete)) return mixed
        val front = (minOf(4, count - 2) downTo 2).mapNotNull { size ->
            val cut = units.take(size).sumOf { it.length }
            mixed.firstOrNull { end(it) == cut && hanCount(label(it)) == size && sentence.startsWith(label(it)) }
        }.take(2)
        if (front.isEmpty()) return mixed
        val rest = mixed.drop(1).filter { r -> isChineseCandidate(label(r)) && front.none { it === r } }
        val promoted = (front + rest).iterator()
        return mixed.mapIndexed { i, r -> if (i > 0 && isChineseCandidate(label(r))) promoted.next() else r }
    }

    fun <T> mergedPinyin(raw: String, rows: List<T>, label: (T) -> String): List<T> {
        val first = rows.firstOrNull()?.let { hanCount(label(it)) } ?: return rows
        // A single complete syllable already led by one Han is not a sentence.
        // Keep its ranked rows and grants when later pages add long completions.
        if (first == 1 && ImePinyinPrior.complete(raw)) return rows
        if (first < 2 || raw.any { it !in 'a'..'z' } || rows.none { hanCount(label(it)) > first })
            return longSentence(rows, label)
        val syllables = ImePinyinPrior.segmented(raw).split(' ')
        // A two-syllable word is not a sentence. Preserve its native order and
        // alternative splits rather than promoting longer, ambiguous readings.
        if (first == 2 && syllables.size == 2 && syllables.all(ImePinyinPrior::complete)) return rows
        val valid = if (syllables.size == first && syllables.all(ImePinyinPrior::complete))
            rows.filter { hanCount(label(it)) <= first } else rows
        return longSentence(valid, label)
    }

    /**
     * Head quota for long-splice rows: the longest rows still lead (the
     * first row stays the space-confirm candidate), but a long row is only
     * emitted while it stays at most [MAX_LONG_LEAD] ahead of the short
     * rows already emitted. Pattern with both groups plentiful:
     * long, long, short, long, short, ... so short words surface in the
     * first screen instead of trailing behind every long splice. Within
     * each group, descending length with provider order kept for equals
     * (stable sort). Non-Han rows keep their slots, as before. Re-running
     * on its own output is a no-op (groups keep their relative order).
     */
    private const val MAX_LONG_LEAD = 2

    fun <T> longSentence(rows: List<T>, label: (T) -> String): List<T> {
        if (rows.none { hanCount(label(it)) >= 3 }) return rows
        val hanRows = rows.filter { isChineseCandidate(label(it)) }
        val longs = hanRows.filter { hanCount(label(it)) >= 3 }
            .sortedByDescending { hanCount(label(it)) }.iterator()
        val shorts = hanRows.filter { hanCount(label(it)) < 3 }
            .sortedByDescending { hanCount(label(it)) }.iterator()
        var longCount = 0
        var shortCount = 0
        val han = object : Iterator<T> {
            override fun hasNext() = longs.hasNext() || shorts.hasNext()
            override fun next(): T {
                if (longs.hasNext() && (shortCount == 0 && longCount < MAX_LONG_LEAD ||
                        longCount - shortCount < MAX_LONG_LEAD)) {
                    val row = longs.next()
                    longCount++
                    return row
                }
                if (shorts.hasNext()) { shortCount++; return shorts.next() }
                val row = longs.next()
                longCount++
                return row
            }
        }
        return rows.map { if (isChineseCandidate(label(it))) han.next() else it }
    }

    /**
     * Han = CJK block used by [isPinyinHan] plus Extension B and later
     * planes (U+20000+), which arrive as surrogate pairs: count them by
     * code point, not by UTF-16 length, so a 2-code-unit Extension-B
     * glyph counts as one character like any other Han glyph.
     */
    private fun han(cp: Int) = cp in 0x3400..0x9fff || cp in 0x20000..0x2fa1f || cp in 0x30000..0x323af

    fun prefixEnd(text: String): Int {
        var end = 0
        while (end < text.length) {
            val cp = text.codePointAt(end)
            if (!han(cp)) break
            end += Character.charCount(cp)
        }
        return end
    }

    fun isChineseCandidate(text: String): Boolean = text.isNotEmpty() && prefixEnd(text) == text.length

    /** Character (code-point) count for a Han row; 0 for non-Han rows. */
    fun hanCount(text: String): Int =
        if (isChineseCandidate(text)) text.codePointCount(0, text.length) else 0

    /** 是否严格多字到少字（相等长度允许任意相对序）。 */
    fun isStrictByLength(rows: List<String>): Boolean {
        for (i in 1 until rows.size) {
            if (hanCount(rows[i]) > hanCount(rows[i - 1]) && hanCount(rows[i - 1]) > 0) return false
        }
        return true
    }

    /**
     * Stable sort by descending Han character count. Lists with no Han
     * candidate are returned unchanged (Latin order is the provider's).
     * Mixed lists use [lengthOf] as the one key for every row: Han rows
     * sort by their character count, non-Han rows key 0 and sink to the
     * tail in their original relative order. Using raw `length` here
     * (the old mixed branch) let a long English word ("hello", 5)
     * outrank a 3-Han phrase and interleaved status rows among Han
     * words; the unified key removes that inconsistency.
     */
    fun byLengthDesc(rows: List<String>): List<String> {
        if (rows.size < 2) return rows
        if (rows.none(::isChineseCandidate)) return rows
        return rows.sortedByDescending(::lengthOf)
    }

    /**
     * Stable long-to-short order for next-word prediction rows. Equal-length
     * rows keep their original semantic/score order. Kept separate from
     * [byLengthDesc] so prediction-mode display sorting can never change the
     * normal pinyin preferred-first candidate contract.
     */
    fun predictionByLengthDesc(rows: List<String>): List<String> {
        if (rows.size < 2) return rows
        return rows.sortedByDescending(::lengthOf)
    }

    /** Keep native IDs intact. Never trim a candidate's text: its grant would still
     * write the original mixed string. Keep the only available conversion as fallback. */
    fun nativeMenu(raw: String, rows: List<org.json.JSONObject>): List<org.json.JSONObject> {
        val ordered = nativeSpelling(raw, rows)
        if (raw.endsWith('\'')) {
            val literal = raw.dropLast(1)
            var seen = false
            return ordered.filter { row ->
                if (row.optString("text") != literal) true else if (seen) false else { seen = true; true }
            }
        }
        if (!ordered.any { isChineseCandidate(it.optString("text")) }) return ordered
        val visible = ordered.filterNot { row ->
            val text = row.optString("text")
            val tail = text.takeLastWhile { it in 'a'..'z' }
            tail.length >= 2 && tail.length < text.length && raw.endsWith(tail) &&
                isChineseCandidate(text.dropLast(tail.length)) && row.optInt("consume_end", -1) == raw.length
        }
        // A trailing n can decode as a standalone interjection. Prefer the
        // matching phrase only if the actor explicitly leaves that n pending.
        val first = visible.firstOrNull() ?: return visible
        val text = first.optString("text")
        if (!raw.endsWith('n') || raw.endsWith("'n") || text.length < 3 ||
            text.last() !in "嗯唔" || first.optInt("consume_end", -1) != raw.length) return visible
        val prefix = text.dropLast(1)
        val exact = visible.firstOrNull { it.optInt("consume_end", -1) == raw.length - 1 &&
            it.optString("text") == prefix } ?: return visible
        return listOf(exact) + visible.filterNot { it === exact }
    }

    /** Stable display partition using an explicit native consumption boundary.
     * Non-Han rows retain their slots and IDs, including unclassified Latin fragments.
     */
    fun nativeSpelling(raw: String, rows: List<org.json.JSONObject>): List<org.json.JSONObject> {
        val runs = raw.split('\'')
        if (runs.any { it.isEmpty() || it.any { c -> c !in 'a'..'z' } }) return rows
        val readings = runs.map { run ->
            val units = ImePinyinPrior.segmented(run).split(' ')
            if (units.any { !ImePinyinPrior.complete(it) }) return rows
            units
        }
        val budget = readings.sumOf { it.size }
        if (budget < 2) return rows
        val han = rows.filter { isChineseCandidate(it.optString("text")) }
        fun complete(row: org.json.JSONObject) = row.optInt("consume_end", -1) == raw.length &&
            hanCount(row.getString("text")) == budget
        if (han.none(::complete)) return rows
        // An inferred split can overcount dictionary-only readings. Keep the
        // actor's full supplementary Han leader, but honor explicit separators.
        val leader = rows.firstOrNull()?.takeIf { row ->
            val text = row.optString("text")
            val count = hanCount(text)
            runs.size == 1 && row.optInt("consume_end", -1) == raw.length &&
                count in 1 until budget && text.length > count
        }
        val (full, other) = han.partition(::complete)
        val ranked = (listOfNotNull(leader) + full + other.filterNot { it === leader }).toMutableList()
        // Reorder existing grants only. Leave at least two syllables for the remainder.
        if (runs.size == 1 && raw.length <= 32 && budget >= 4 && leader == null && full.size >= 2 &&
            rows.first() === full.first()) {
            val units = readings.single()
            val sentence = full.first().getString("text")
            for (size in 2..minOf(4, budget - 2)) {
                val end = units.take(size).sumOf { it.length }
                val prefix = other.firstOrNull { row ->
                    val text = row.getString("text")
                    row.optInt("consume_end", -1) == end && hanCount(text) == size && sentence.startsWith(text)
                } ?: continue
                ranked.remove(prefix)
                ranked.add(1, prefix)
            }
        }
        // Keep the top five and non-Han slots. Restore one first-syllable
        // choice from the actor's original list, never a new grant.
        if (rows.size > 6 && rows.take(6).all { isChineseCandidate(it.optString("text")) }) {
            val first = readings.first().first()
            val end = first.length + if (raw.getOrNull(first.length) == '\'') 1 else 0
            val prefix = han.firstOrNull {
                it.optInt("consume_end", -1) == end && hanCount(it.getString("text")) == 1
            }
            if (prefix != null && ranked.indexOf(prefix) > 5) {
                ranked.remove(prefix)
                ranked.add(5, prefix)
            }
        }
        val ordered = ranked.iterator()
        return rows.map { if (isChineseCandidate(it.optString("text"))) ordered.next() else it }
    }

    /** Length key used by per-group sorting. */
    fun lengthOf(text: String): Int = hanCount(text)
}
