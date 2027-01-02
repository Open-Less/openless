package com.openless.app

/** Matches Core TranscriptAccumulator: offset counts Unicode scalars, not UTF-16 units.
 * The caption is truncated; composing replacements always use the full text. */
internal class ImeTranscript {
    var text = ""
        private set
    var caption: String = ""
        private set
    fun clear() { text = ""; caption = "" }
    fun update(offset: Long, replacement: String): Boolean {
        if (offset !in 0L..text.codePointCount(0, text.length).toLong()) return false
        val end = text.offsetByCodePoints(0, offset.toInt())
        if (replacement.length > 32768 - end) return false
        text = text.substring(0, end) + replacement
        val start = text.offsetByCodePoints(text.length, -minOf(32, text.codePointCount(0, text.length)))
        caption = text.substring(start).replace('\n', ' ')
        return true
    }
}

internal object ImeSpeechOutput {
    private val clause = Regex("(?<=[\\u4e00-\\u9fff])(?=但是|不过|然后|所以|接下来|另外)")
    private val question = Regex("(吗|什么|呢|好不好|行不行|对不对|是不是|可不可以|能不能)$|^(请问|为什么|怎么|什么时候|哪里|谁|你能不能|你有没有)")
    private val protected = Regex("https?://|www\\.|@|`|[{}]|\\n", RegexOption.IGNORE_CASE)

    /** Conservative local fallback for unpunctuated Chinese ASR, never a second LLM request. */
    fun punctuate(text: String): String {
        val body = text.trimEnd()
        if (body.none { it in '\u4e00'..'\u9fff' } || protected.containsMatchIn(body)) return text
        val end = body.last()
        val mark = when {
            end in "。？！…；：，、.,!?;:~～”’」』）)]】》\"" -> ""
            question.containsMatchIn(body) -> "？"
            body.endsWith("太好了") || body.endsWith("太棒了") -> "！"
            end.isLetterOrDigit() -> "。"
            else -> ""
        }
        val formatted = if (body.any { it in "，。！？：；,!?" }) body else clause.replace(body, "，")
        return formatted + mark + text.substring(body.length)
    }
}
