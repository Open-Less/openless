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
    private data class Word(val text: String, val weight: Long)
    private val entries = java.util.TreeMap<String, MutableList<Word>>()
    private fun add(code: String, text: String, weight: Long) {
        if (code.isNotEmpty()) entries.getOrPut(code) { ArrayList(1) }.add(Word(text, weight))
    }
    init {
        fun read(name: String, accept: (String, String, Long) -> Unit) {
            open("rime/$name").bufferedReader().useLines { lines -> lines.forEach { line ->
                val fields = line.split('\t', limit = 4)
                if (fields.size >= 2 && !line.startsWith('#')) accept(fields[0], fields[1], fields.getOrNull(2)?.toLongOrNull() ?: 0L)
            } }
        }
        if (mode == "wubi") {
            read("wubi86.dict.yaml") { text, code, weight -> if (code.length in 1..4) add(code, text, weight) }
        } else {
            val sounds = mutableMapOf<Char, MutableList<String>>()
            read("ice_8105.dict.yaml") { text, py, weight ->
                if (text.length == 1) sounds.getOrPut(text[0]) { mutableListOf() }.add(py)
                val code = if (mode == "double") ImeChineseCodes.flypy(py) else ImeChineseCodes.t9(py)
                if (code != null) add(code, text, weight)
                if (mode == "double" && py in listOf("ju", "qu", "xu", "yu")) add("${py.first()}v", text, weight)
            }
            // zh.tsv stores joined spellings. Resolve syllable boundaries using the
            // actual character readings, not a greedy split (e.g. xi'an vs xian).
            read("zh.tsv") { py, text, weight ->
                fun encode(i: Int, pos: Int): String? {
                    if (i == text.length) return "".takeIf { pos == py.length }
                    for (sound in sounds[text[i]].orEmpty()) {
                        if (!py.startsWith(sound, pos)) continue
                        val pair = ImeChineseCodes.flypy(sound) ?: continue
                        val rest = encode(i + 1, pos + sound.length) ?: continue
                        return pair + rest
                    }
                    return null
                }
                val code = if (mode == "double") encode(0, 0) else ImeChineseCodes.t9(py)
                if (code != null) add(code, text, weight)
            }
        }
    }
    fun lookup(raw: String): List<String> {
        val parts = raw.split('\'', ' ').filter(String::isNotEmpty)
        val code = parts.joinToString("")
        if (code.isEmpty()) return emptyList()
        fun best(words: List<Word>) = words.sortedByDescending { it.weight }.map { it.text }.distinct().take(48)
        if (mode == "wubi" && 'z' in code) {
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
                val prefix = segments.dropLast(1).joinToString("") { it.first() }
                exact.addAll(segments.last().map { prefix + it })
            }
        }
        if (exact.isEmpty() && mode == "double" && code.length > 2 && code.length % 2 == 0) {
            val syllables = code.chunked(2).map { best(entries[it].orEmpty()).firstOrNull() }
            if (syllables.none { it == null }) exact.add(syllables.joinToString(""))
        }
        if (exact.size >= 48) return exact.distinct().take(48)
        val next = entries.tailMap(code, false).asSequence().takeWhile { it.key.startsWith(code) }
            .flatMap { it.value.asSequence() }.take(2048).toList()
        return (exact + best(next)).distinct().take(48)
    }
}
