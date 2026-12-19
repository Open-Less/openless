package com.openless.app

import android.content.Context
import android.graphics.Rect
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.method.TransformationMethod
import android.view.View
import android.widget.TextView
import java.util.Locale

/**
 * TextView for preview surfaces that must shorten by width without ever
 * splitting a grapheme cluster.
 *
 * `TextView` keeps `getText()` as the logical preview (the caller's capped
 * string) while the on-screen layout uses the transformation below. The
 * platform's own `ellipsize = END` cuts at the measured last-line boundary,
 * which can land inside a surrogate pair or ZWJ/skin-tone sequence and paint
 * broken emoji. Here the fitted prefix is chosen from ICU extended grapheme
 * boundaries and the ellipsis is included in the fit, so the platform
 * ellipsizer has nothing left to cut.
 */
internal class ImeGraphemePreviewView(context: Context) : TextView(context) {
    private var fitWidth = -1
    private var refreshing = false
    private val ellipsisTransformation = object : TransformationMethod {
        override fun getTransformation(source: CharSequence, view: View): CharSequence {
            val textView = view as? TextView ?: return source
            val width = fitWidth.takeIf { it > 0 }
                ?: (textView.width - textView.compoundPaddingLeft - textView.compoundPaddingRight)
            if (width <= 0 || textView.maxLines <= 0 || source.isEmpty()) return source
            return ImeGraphemeFit.fit(
                source,
                textView.paint,
                width,
                textView.maxLines,
                textView.breakStrategy,
                textView.hyphenationFrequency,
            )
        }

        override fun onFocusChanged(
            view: View?,
            source: CharSequence?,
            focused: Boolean,
            selectionStart: Int,
            rect: Rect?,
        ) = Unit
    }

    init {
        transformationMethod = ellipsisTransformation
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val mode = MeasureSpec.getMode(widthMeasureSpec)
        val contentWidth = if (mode == MeasureSpec.UNSPECIFIED) -1 else
            MeasureSpec.getSize(widthMeasureSpec) - compoundPaddingLeft - compoundPaddingRight
        if (contentWidth > 0 && contentWidth != fitWidth && !refreshing) {
            fitWidth = contentWidth
            refreshing = true
            try {
                // Re-apply the transformation for the width being measured so
                // the very first layout pass already fits whole clusters.
                setText(text)
            } finally {
                refreshing = false
            }
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}

/** Display-only prefix fitting; never mutates the stored clipboard value. */
internal object ImeGraphemeFit {
    fun fit(
        source: CharSequence,
        paint: TextPaint,
        width: Int,
        maxLines: Int,
        breakStrategy: Int = Layout.BREAK_STRATEGY_SIMPLE,
        hyphenationFrequency: Int = Layout.HYPHENATION_FREQUENCY_NONE,
        ellipsis: String = "…",
    ): CharSequence {
        if (width <= 0 || maxLines <= 0 || source.isEmpty()) return source
        val text = source.toString()
        if (fits(text, paint, width, maxLines, breakStrategy, hyphenationFrequency)) return source
        val ends = graphemeEnds(text)
        if (ends.isEmpty()) return source
        var low = 0
        var high = ends.size - 1
        var best = -1
        while (low <= high) {
            val mid = (low + high) ushr 1
            val prefix = text.substring(0, ends[mid]).trimEnd()
            val candidate = if (prefix.endsWith(ellipsis)) prefix else prefix + ellipsis
            if (fits(candidate, paint, width, maxLines, breakStrategy, hyphenationFrequency)) {
                best = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        val end = if (best >= 0) ends[best] else 0
        val prefix = text.substring(0, end).trimEnd()
        return when {
            end == 0 -> ellipsis
            prefix.endsWith(ellipsis) -> prefix
            else -> prefix + ellipsis
        }
    }

    private fun fits(
        text: String,
        paint: TextPaint,
        width: Int,
        maxLines: Int,
        breakStrategy: Int,
        hyphenationFrequency: Int,
    ): Boolean {
        val layout = StaticLayout.Builder.obtain(text, 0, text.length, paint, width)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL)
            .setIncludePad(false)
            .setBreakStrategy(breakStrategy)
            .setHyphenationFrequency(hyphenationFrequency)
            .build()
        return layout.lineCount <= maxLines
    }

    /** End offsets of every ICU extended grapheme cluster in [text]. */
    private fun graphemeEnds(text: String): IntArray {
        val iterator = android.icu.text.BreakIterator.getCharacterInstance(Locale.ROOT)
        iterator.setText(text)
        val ends = ArrayList<Int>()
        var at = iterator.first()
        while (true) {
            val next = iterator.next()
            if (next == android.icu.text.BreakIterator.DONE) break
            if (next > at) {
                ends.add(next)
                at = next
            }
        }
        if (ends.isEmpty() || ends.last() != text.length) ends.add(text.length)
        return ends.toIntArray()
    }
}
