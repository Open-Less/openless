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
        val budgets = runs.map { run ->
            val units = ImePinyinPrior.segmented(run).split(' ')
            if (units.any { !ImePinyinPrior.complete(it) }) return rows
            units.size
        }
        val budget = budgets.sum()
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
        // Keep the top five and non-Han slots. Restore one first-syllable
        // choice from the actor's original list, never a new grant.
        if (rows.size > 6 && rows.take(6).all { isChineseCandidate(it.optString("text")) }) {
            val first = ImePinyinPrior.segmented(runs.first()).substringBefore(' ')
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
