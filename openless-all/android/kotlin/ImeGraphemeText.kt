package com.openless.app

/**
 * Grapheme-cluster safe text cutting for every preview surface that shortens
 * clipboard/suggestion text.
 *
 * Cutting UTF-16 by `take(n)`/`substring(0, n)` splits surrogate pairs
 * (non-BMP emoji such as 👨‍👩‍👧 become two lone halves = two tofu boxes) and
 * detaches ZWJ/variation/skin-tone/regional-indicator pieces from their base,
 * which renders as garbled emoji in the preview while the stored text — the
 * part that actually gets inserted — stays correct. Truncation therefore has
 * to happen on extended grapheme cluster boundaries, never on code units.
 *
 * The segmentation below is a deliberately small subset of UAX #29: base
 * character + combining marks, variation selectors, emoji modifiers, emoji
 * tag characters, regional-indicator pairs and ZWJ sequences. It never
 * fragments a displayed glyph, which is what the preview needs.
 */
internal object ImeGraphemeText {
    private const val ZWJ = 0x200D
    private const val KEYCAP = 0x20E3

    /**
     * [text] shortened to at most [maxGraphemes] complete grapheme clusters.
     * When anything was dropped the [ellipsis] is appended, so callers can
     * rely on the result being visible evidence of truncation without asking
     * each widget to split glyphs itself.
     */
    fun preview(text: String, maxGraphemes: Int, collapseWhitespace: Boolean = true, ellipsis: String = "…"): String {
        require(maxGraphemes > 0) { "maxGraphemes must be positive" }
        val source = if (collapseWhitespace) text.trim().replace(whitespace, " ") else text
        val cut = safePrefix(source, maxGraphemes)
        return if (cut.length == source.length) cut else cut + ellipsis
    }

    /**
     * Clipboard list preview: at most [maxLines] logical lines, original line
     * breaks preserved (CRLF/CR normalized to '\n'; never collapsed to spaces
     * or merged). Content past [maxLines] is dropped and the ellipsis is
     * appended to the last kept line. A trailing terminator ('a\n') does not
     * create an extra counted line, so exactly [maxLines] lines plus a
     * trailing newline stays untruncated. A secondary grapheme cap then
     * bounds very long lines (one over-long line included) on cluster
     * boundaries, again signalling the cut with [ellipsis]. Empty and
     * whitespace-only text passes through unchanged (no trimming).
     */
    fun clipboardPreview(
        text: String,
        maxLines: Int = 3,
        maxGraphemes: Int = 96,
        ellipsis: String = "…",
    ): String {
        require(maxLines > 0) { "maxLines must be positive" }
        require(maxGraphemes > 0) { "maxGraphemes must be positive" }
        if (text.isEmpty()) return ""
        val normalized = text.replace("\r\n", "\n").replace('\r', '\n')
        val segments = normalized.split('\n')
        val content = if (normalized.endsWith("\n")) segments.dropLast(1) else segments
        val truncatedByLines = content.size > maxLines
        val head = if (truncatedByLines) content.take(maxLines).joinToString("\n") else normalized
        if (graphemeCount(head) > maxGraphemes) {
            val cut = safePrefix(head, maxGraphemes).trimEnd(' ', '\t', '\n')
            return cut + ellipsis
        }
        return if (truncatedByLines) head + ellipsis else head
    }

    /** Longest prefix of [text] that holds at most [maxGraphemes] whole clusters. */
    fun safePrefix(text: String, maxGraphemes: Int): String {
        if (maxGraphemes <= 0) return ""
        var index = 0
        var seen = 0
        while (index < text.length && seen < maxGraphemes) {
            index = clusterEnd(text, index)
            seen++
        }
        // A malformed input can still end on a dangling high surrogate.
        return dropLoneSurrogates(text.substring(0, index))
    }

    /** Backspace in a local draft, without allocating a list of all boundaries. */
    fun dropLastCluster(text: String): String {
        var start = 0
        var end = 0
        while (end < text.length) {
            start = end
            end = clusterEnd(text, start)
        }
        return text.substring(0, start)
    }

    /** End offsets of every extended grapheme cluster in [text]. */
    fun boundaries(text: String): IntArray {
        if (text.isEmpty()) return IntArray(0)
        val ends = ArrayList<Int>()
        var index = 0
        while (index < text.length) {
            index = clusterEnd(text, index)
            ends.add(index)
        }
        return ends.toIntArray()
    }

    /** Number of user-perceived characters (never splits a pair or a ZWJ run). */
    fun graphemeCount(text: String): Int {
        var index = 0
        var count = 0
        while (index < text.length) {
            index = clusterEnd(text, index)
            count++
        }
        return count
    }

    /** Removes unpaired surrogates that would otherwise render as replacement boxes. */
    fun dropLoneSurrogates(text: String): String {
        if (text.none { it.isSurrogate() }) return text
        val out = StringBuilder(text.length)
        var index = 0
        while (index < text.length) {
            val value = text[index]
            when {
                value.isHighSurrogate() && index + 1 < text.length && text[index + 1].isLowSurrogate() -> {
                    out.append(value).append(text[index + 1])
                    index += 2
                }
                value.isSurrogate() -> index++
                else -> {
                    out.append(value)
                    index++
                }
            }
        }
        return out.toString()
    }

    private fun clusterEnd(text: String, start: Int): Int {
        val first = text.codePointAt(start)
        var index = start + Character.charCount(first)
        // Regional indicators join in pairs (flags); a third starts a new cluster.
        if (isRegionalIndicator(first)) {
            if (index < text.length && isRegionalIndicator(text.codePointAt(index))) {
                index += Character.charCount(text.codePointAt(index))
            }
            return index
        }
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            when {
                isExtender(codePoint) -> index += Character.charCount(codePoint)
                codePoint == ZWJ -> {
                    index += 1
                    // A ZWJ binds the following base character into this cluster.
                    if (index < text.length) {
                        val joined = text.codePointAt(index)
                        if (!isLowSurrogateOrUnpaired(text, index)) index += Character.charCount(joined)
                    }
                }
                else -> return index
            }
        }
        return index
    }

    /** A truncated ZWJ at the very end must not swallow a lone surrogate. */
    private fun isLowSurrogateOrUnpaired(text: String, index: Int): Boolean {
        val value = text[index]
        return value.isSurrogate() && !(value.isHighSurrogate() && index + 1 < text.length)
    }

    private fun isExtender(codePoint: Int): Boolean = when {
        codePoint == KEYCAP -> true
        codePoint == 0xFE0E || codePoint == 0xFE0F -> true
        codePoint in 0x1F3FB..0x1F3FF -> true // Emoji modifiers (skin tones).
        codePoint in 0xE0020..0xE007F -> true // Emoji tag characters.
        codePoint in 0x1160..0x11FF -> true // Hangul Vowel/Trailing jamo.
        codePoint in 0x200B..0x200F -> codePoint != ZWJ // ZWNJ/zero width markers.
        else -> when (Character.getType(codePoint)) {
            Character.NON_SPACING_MARK.toInt(),
            Character.ENCLOSING_MARK.toInt(),
            Character.COMBINING_SPACING_MARK.toInt(),
            -> true
            else -> false
        }
    }

    private fun isRegionalIndicator(codePoint: Int) = codePoint in 0x1F1E6..0x1F1FF

    private val whitespace = Regex("\\s+")
}
