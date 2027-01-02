package com.openless.app

import java.io.InputStream

/** Same table drives both Flypy keycaps and dictionary compilation. */
internal object ImeChineseCodes {
    val modes = setOf("pinyin9", "double", "wubi", "handwriting")
    val groups = listOf("ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ")
    private val finals = "a in ao ai e en eng ang i an ing·uai iang·uang ian iao o·uo ie iu uan ong·iong ue·ve u ui·v ei ua·ia un ou".split(' ')
    private val roots = "工戈 子耳 又巴 大石 月用 土寸 王五 目止 水小 日虫 口川 田车 山贝 已心 火米 之宀 金儿 白手 木丁 禾竹 立辛 女刀 人八 纟弓 言文 万能".split(' ')
    fun hint(mode: String, key: Char): String? {
        if (key !in 'a'..'z') return null
        return when (mode) {
            "double" -> when (key) {
                'u' -> "sh·u"
                'i' -> "ch·i"
                'v' -> "zh·ui"
                else -> finals[key - 'a']
            }
            "wubi" -> roots[key - 'a']
            else -> null
        }
    }
    private val suffix = buildMap {
        finals.forEachIndexed { index, labels -> labels.split('·').forEach { put(it, 'a' + index) } }
    }
    private val digits = CharArray(26).apply {
        groups.forEachIndexed { index, group -> group.forEach { this[it - 'A'] = '2' + index } }
    }
    fun t9(py: String) = buildString { for (c in py) if (c in 'a'..'z') append(digits[c - 'a']) }
    fun flypy(py: String): String? {
        if (py.isEmpty()) return null
        if (py.first() in "aeo" && py.length <= 2) return py.padEnd(2, py.first())
        val initial = when {
            py.startsWith("zh") -> "v"
            py.startsWith("ch") -> "i"
            py.startsWith("sh") -> "u"
            else -> py.take(1)
        }
        val tail = when {
            py.first() in "aeo" -> py
            py.take(2) in listOf("zh", "ch", "sh") -> py.drop(2)
            else -> py.drop(1)
        }
        return initial + (suffix[tail] ?: return null)
    }
}

/** Worker-confined, ordered prefix index. No editor text or learning data is retained. */
internal class ImeChineseIndex(private val mode: String, open: (String) -> InputStream) {
    private data class Word(val text: String, val weight: Long, val spelling: String? = null)
    data class Result(val words: List<String>, val spelling: String?)
    private val entries = java.util.TreeMap<String, MutableList<Word>>()
    private fun add(code: String, text: String, weight: Long, spelling: String? = null) {
        if (code.isNotEmpty()) entries.getOrPut(code) { ArrayList(1) }.add(Word(text, weight, spelling))
    }
    init {
        fun read(name: String, accept: (String, String, Long) -> Unit) {
            open("rime/$name").bufferedReader().useLines { lines -> lines.forEach { line ->
                val fields = line.split('\t', limit = 4)
                if (fields.size >= 2 && !line.startsWith('#')) accept(fields[0], fields[1], fields.getOrNull(2)?.toLongOrNull() ?: 0L)
            } }
        }
        if (isWubi()) {
            read(if (mode == "wubi98") "wubi98.dict.yaml" else "wubi86.dict.yaml") { text, code, weight ->
                if (code.length in 1..4) add(code, text, weight)
            }
        } else {
            val sounds = mutableMapOf<Char, MutableList<String>>()
            read("ice_8105.dict.yaml") { text, py, weight ->
                if (text.length == 1) sounds.getOrPut(text[0]) { mutableListOf() }.add(py)
                val code = if (mode == "double") ImeChineseCodes.flypy(py) else ImeChineseCodes.t9(py)
                if (code != null) add(code, text, weight, py.takeIf { mode == "pinyin9" })
                if (mode == "double" && py in listOf("ju", "qu", "xu", "yu")) add("${py.first()}v", text, weight)
            }
            // zh.tsv stores joined spellings. Resolve syllable boundaries using the
            // actual character readings, not a greedy split (e.g. xi'an vs xian).
            read("zh.tsv") { py, text, weight ->
                fun encode(i: Int, pos: Int): String? {
                    if (i == text.length) return "".takeIf { pos == py.length }
                    for (sound in sounds[text[i]].orEmpty()) {
                        if (!py.startsWith(sound, pos)) continue
                        if (sound.isEmpty()) continue
                        val rest = encode(i + 1, pos + sound.length) ?: continue
                        if (mode == "pinyin9") return if (rest.isEmpty()) sound else "$sound'$rest"
                        return (ImeChineseCodes.flypy(sound) ?: continue) + rest
                    }
                    return null
                }
                val encoding = encode(0, 0)
                if (mode == "double") encoding?.let { add(it, text, weight) }
                else add(ImeChineseCodes.t9(py), text, weight, encoding ?: py)
            }
        }
    }
    fun lookup(raw: String): List<String> = decode(raw).words
    fun decode(raw: String): Result {
        // Effective recall budget. The old 48 cap truncated exact matches
        // before prefix expansion could even be considered, so a long
        // nine-key code whose exact bucket held 48+ short weights never
        // surfaced longer prefix phrases. Both stages now feed one
        // de-duplicated pool capped at [LIMIT]; display length ordering
        // is applied by the caller (see ImeLocalChineseSession).
        val ranked = rankedWords(raw).distinctBy { it.text }.take(LIMIT)
        // Spelling follows the first row that actually carries one, so a
        // prefix-fallback row (spelling = null) cannot blank the pinyin
        // label when earlier exact rows were de-duplicated away.
        return Result(ranked.map { it.text }, ranked.firstOrNull { !it.spelling.isNullOrBlank() }?.spelling)
    }

    internal companion object { const val LIMIT = 96 }
    private fun isWubi() = mode == "wubi" || mode == "wubi86" || mode == "wubi98"
    private fun rankedWords(raw: String): List<Word> {
        val parts = raw.split('\'', ' ').filter(String::isNotEmpty)
        val code = parts.joinToString("")
        if (code.isEmpty()) return emptyList()
        fun best(words: List<Word>) = words.sortedByDescending { it.weight }.distinctBy { it.text }.take(LIMIT)
        if (isWubi() && 'z' in code) {
            val prefix = code.substringBefore('z')
            val matches = entries.tailMap(prefix).asSequence().takeWhile { it.key.startsWith(prefix) }
                .filter { (key, _) -> key.length == code.length && code.indices.all { code[it] == 'z' || code[it] == key[it] } }
                .flatMap { it.value.asSequence() }
            return best(matches.toList())
        }
        val exact = best(entries[code].orEmpty()).toMutableList()
        if (parts.size > 1) {
            val segments = parts.map { best(entries[it].orEmpty()).take(6) }
            if (segments.all { it.isNotEmpty() }) {
                val prefix = segments.dropLast(1).map { it.first() }
                exact.addAll(segments.last().map { last ->
                    val phrase = prefix + last
                    Word(phrase.joinToString("") { it.text }, 0L,
                        if (mode == "pinyin9") phrase.joinToString("'") { it.spelling.orEmpty() } else null)
                })
            }
        }
        if (exact.isEmpty() && mode == "double" && code.length > 2 && code.length % 2 == 0) {
            val syllables = code.chunked(2).map { best(entries[it].orEmpty()).firstOrNull() }
            if (syllables.none { it == null }) exact.add(Word(syllables.filterNotNull().joinToString("") { it.text }, 0L))
        }
        // Never short-circuit on a full exact bucket: merge prefix words
        // (de-duplicated, exact rows keep their lead) so longer phrases
        // sharing the code still enter the pool. The prefix scan stays
        // bounded (2048 raw entries) as before.
        val next = entries.tailMap(code, false).asSequence().takeWhile { it.key.startsWith(code) }
            .flatMap { it.value.asSequence() }.take(2048).toList()
        return (exact + best(next)).distinctBy { it.text }.take(LIMIT)
    }
}
