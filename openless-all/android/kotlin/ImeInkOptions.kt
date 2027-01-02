package com.openless.app

import android.content.Context
import android.content.SharedPreferences

internal typealias InkStrokes = List<List<Pair<Float, Float>>>

// Keep pause boundaries out of the coordinates sent to the native ink protocol.
internal class TimedInk(val points: InkStrokes, val breaks: Set<Int>) : AbstractList<List<Pair<Float, Float>>>() {
    override val size get() = points.size
    override fun get(index: Int) = points[index]
}

internal data class ImeInkOptions(val stack: Boolean, val horizontal: Boolean, val pinyin: Boolean) {
    companion object {
        const val STACK = "ime_ink_stack"
        const val HORIZONTAL = "ime_ink_horizontal"
        const val PINYIN = "ime_ink_rare_pinyin"
        fun read(prefs: SharedPreferences) = ImeInkOptions(prefs.getBoolean(STACK, false),
            prefs.getBoolean(HORIZONTAL, false), prefs.getBoolean(PINYIN, false))
    }

    fun groups(ink: InkStrokes): List<InkStrokes> {
        val pauses = (ink as? TimedInk)?.breaks.orEmpty()
        val groups = mutableListOf<InkStrokes>()
        var start = 0
        var right = 0f
        for ((i, stroke) in ink.withIndex()) {
            if (stroke.isEmpty()) return listOf(ink)
            if (i > start && groups.size < 5 && ((stack && i in pauses) ||
                    (horizontal && stroke.minOf { it.first } > right + .10f))) {
                groups.add(ink.subList(start, i))
                start = i
                right = 0f
            }
            right = maxOf(right, stroke.maxOf { it.first })
        }
        groups.add(ink.subList(start, ink.size))
        return groups
    }
}

internal object ImeInkReader {
    // ICU Han-Latin readings for template glyphs with <500 hits in stroke-frequency.tsv.
    @Volatile private var readings: Map<String, String> = emptyMap()
    fun label(text: String, dictionary: Map<String, String> = readings): String = buildString {
        text.forEach { char ->
            append(char)
            dictionary[char.toString()]?.let { append("($it)") }
        }
    }

    fun recognize(context: Context, ink: InkStrokes): List<ImeHandwritingRecognizer.Candidate> {
        val options = ImeInkOptions.read(context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE))
        val reader = ImeHandwritingRecognizer.get(context)
        if (options.pinyin && readings.isEmpty()) {
            readings = context.assets.open("handwriting/rare-pinyin.tsv").bufferedReader().useLines { lines ->
                lines.associate { it.substringBefore('\t') to it.substringAfter('\t') }
            }
        }
        val groups = options.groups(ink)
        if (groups.size == 1) return reader.recognize(ink)
        var prefix = ""
        var confidence = 1f
        for (part in groups.dropLast(1)) {
            val best = reader.recognize(part).firstOrNull() ?: return reader.recognize(ink)
            prefix += best.text
            confidence = minOf(confidence, best.confidence)
        }
        return reader.recognize(groups.last()).map { it.copy(text = prefix + it.text, confidence = minOf(confidence, it.confidence)) }
    }
}
