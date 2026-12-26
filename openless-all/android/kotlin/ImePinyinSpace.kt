package com.openless.app

/** Space is a conversion request, not Enter (explicit literal commit). */
internal object ImePinyinSpace {
    // Only for private full-pinyin menus, never reorder the actor's commit handles.
    fun rankSpelling(raw: String, rows: List<String>): List<String> {
        if (rows.isEmpty() || raw.isEmpty() || raw.any { it !in 'a'..'z' }) return rows
        fun single(text: String) = text.length == 1 && isPinyinHan(text[0])
        if (raw.length == 1) return rows.filter(::single)
        val limit = ImePinyinPrior.readingBudget(raw) ?: return rows
        val (characters, phrases) = rows.partition { it.length <= limit || !it.all(::isPinyinHan) }
        return characters + phrases
    }

    fun spelling(text: String) = text.isNotEmpty() && text.all { it in 'a'..'z' || it in 'A'..'Z' || it == '\'' } && text.any { it != '\'' }

    // Only whole-query probes. Never assemble a sentence from a prefix whose
    // consumed offset is unknown, or leave a raw suffix in the editor.
    fun convert(source: String, probe: (String) -> String?): String? {
        if (!spelling(source) || source.length > 512) return null
        val input = source.lowercase()
        fun whole(part: String) = probe(part)?.takeIf { it.isNotEmpty() && it.all(::isPinyinHan) }
        if (input.length <= 128) whole(input)?.let { return it }
        if (input.length in 8..128 && '\'' !in input) {
            // A Latin island can make the entire Rime query undecodable. Keep
            // its original bytes; only convert independently proven syllable runs.
            fun complete(text: String) = ImePinyinPrior.segmented(text).split(' ').all(ImePinyinPrior::complete)
            if (!complete(input)) {
                val start = (input.length - 2 downTo 4).firstOrNull { end ->
                    val prefix = source.take(end)
                    prefix.all { it in 'a'..'z' } && ImePinyinPrior.segmented(prefix).let {
                        ' ' in it && it.split(' ').all(ImePinyinPrior::complete)
                    }
                } ?: return null
                val end = (start + 2..input.length - 2).firstOrNull { at ->
                    val suffix = source.drop(at)
                    suffix.all { it in 'a'..'z' } && complete(suffix)
                } ?: input.length
                // Do not mistake a long, undecoded pinyin tail for a Latin token.
                if (end - start > 16) return null
                val left = whole(input.take(start)) ?: return null
                val right = if (end == input.length) "" else whole(input.drop(end)) ?: return null
                return left + source.substring(start, end) + right
            }
        }
        if (input.length < 16) return null
        val output = StringBuilder()
        for (run in input.split('\'')) {
            if (run.isEmpty()) continue
            // Same syllable DP as the preedit display, with a larger bound only
            // for this explicit operation (never on the per-keystroke path).
            val units = ImePinyinPrior.segmented(run, 512).split(' ')
            if (!units.all(ImePinyinPrior::complete)) return null
            for (group in units.chunked(6)) {
                val part = group.joinToString("")
                if (part == input) return null
                output.append(whole(part) ?: return null)
            }
        }
        return output.toString().ifEmpty { null }
    }
}
