package com.openless.app

/**
 * Full-pinyin leading-letter repair for inputs that have no standard syllable:
 * `i`/`u` are written with `y`/`w` at a zero initial, and `v` stands for `ü`
 * (also written `yu` at a zero initial). Rime's exact full-pinyin schema contains
 * only standard spellings, so typing these bare leading keys would otherwise
 * produce an empty menu. Keep the mapping local and bounded; never invent
 * arbitrary Chinese words or send anything off-device.
 */
internal object ImePinyinFallback {
    private fun splitSuffix(raw: String): Pair<String, String> {
        val cut = raw.indexOfFirst { it !in 'a'..'z' && it != '\'' }
        return if (cut < 0) raw to "" else raw.substring(0, cut) to raw.substring(cut)
    }

    private fun rewriteSegment(segment: String): String {
        if (segment.isEmpty()) return segment
        return when (segment[0]) {
            'i' -> {
                val rest = segment.substring(1)
                when {
                    rest.isEmpty() -> "yi"
                    rest.startsWith("ong") || rest.startsWith("ang") || rest.startsWith("an") ||
                        rest.startsWith("ao") || rest.startsWith("a") || rest.startsWith("o") ||
                        rest.startsWith("e") -> "y" + rest
                    rest.startsWith("u") -> "you" + rest.drop(1)
                    else -> "yi" + rest
                }
            }
            'u' -> {
                val rest = segment.substring(1)
                when {
                    rest.isEmpty() -> "wu"
                    rest.startsWith("ang") || rest.startsWith("eng") || rest.startsWith("an") ||
                        rest.startsWith("ai") || rest.startsWith("a") || rest.startsWith("o") ||
                        rest.startsWith("e") -> "w" + rest
                    rest.startsWith("i") -> "wei" + rest.drop(1)
                    rest.startsWith("n") -> "wen" + rest.drop(1)
                    else -> "wu" + rest
                }
            }
            'v' -> "yu" + segment.substring(1)
            else -> segment
        }
    }

    /** Exact alternate spellings to try when a query starts with `i`, `u`, or `v`. */
    fun aliasSpellings(raw: String): List<String> {
        val lower = raw.lowercase()
        val (letters, suffix) = splitSuffix(lower)
        if (letters.isEmpty()) return emptyList()
        val parts = letters.split('\'')
        var changed = false
        val rewritten = parts.joinToString("'") { part ->
            rewriteSegment(part).also { if (it != part) changed = true }
        }
        if (!changed || rewritten == letters) return emptyList()
        return listOf(rewritten + suffix)
    }

    fun rewriteSpelling(raw: String): String = aliasSpellings(raw).firstOrNull() ?: raw

    /**
     * Last-resort visible candidates when the decoder returned nothing for a
     * leading `i`/`u`/`v` query. Prefers short English/number completions and
     * falls back to the mapped pinyin spelling; never echoes the raw spelling
     * unchanged because the strip intentionally hides an unconverted echo.
     */
    fun fallbackCandidates(raw: String): List<String> {
        val (letters, _) = splitSuffix(raw.lowercase())
        if (letters.isEmpty()) return emptyList()
        val out = linkedSetOf<String>()
        val english = when (letters.first()) {
            'i' -> listOf("in", "is", "it", "if", "im", "into", "1")
            'u' -> listOf("up", "us", "use", "user")
            'v' -> listOf("vs", "vip", "video", "view", "vlog")
            else -> emptyList()
        }
        english.filter { it.startsWith(letters) || letters.length == 1 }.forEach(out::add)
        aliasSpellings(letters).forEach(out::add)
        if (out.isEmpty()) out.add(if (letters.first() == 'i') "in" else "yu")
        return out.filter { it.isNotEmpty() && !it.equals(raw, ignoreCase = true) }.take(16)
    }
}
