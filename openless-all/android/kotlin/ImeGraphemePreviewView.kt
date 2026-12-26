package com.openless.app

import android.content.Context
import android.graphics.Rect
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.method.TransformationMethod
import android.view.View
import android.widget.TextView

/**
 * TextView for preview surfaces that must shorten by width without ever
 * splitting a grapheme cluster.
 *
 * `TextView` keeps `getText()` as the logical preview (the caller's capped
 * string) while the on-screen layout uses the transformation below. The
 * platform's own `ellipsize = END` cuts at the measured last-line boundary,
 * which can land inside a surrogate pair or ZWJ/skin-tone sequence and paint
 * broken emoji. Here the fitted prefix is chosen from the same deterministic
 * extended-grapheme boundaries used by [ImeGraphemeText] — never from the
 * device ICU version — and the ellipsis is included in the fit, so no platform
 * ellipsizer has anything left to cut.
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
        if (fits(source, paint, width, maxLines, breakStrategy, hyphenationFrequency)) return source
        val ends = ImeGraphemeText.boundaries(text)
        if (ends.isEmpty()) return source
        var low = 0
        var high = ends.size - 1
        var best = -1
        while (low <= high) {
            val mid = (low + high) ushr 1
            val end = trimEndIndex(text, ends[mid])
            if (fits(withEllipsis(source, end, ellipsis), paint, width, maxLines, breakStrategy, hyphenationFrequency)) {
                best = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        if (best < 0) return ellipsis
        val end = trimEndIndex(text, ends[best])
        // If the kept prefix already ends with the logical truncation marker
        // (clipboardPreview appended it after the line cut), do not add a
        // second one when the width fit cuts further.
        if (source.toString().substring(0, end).trimEnd().endsWith(ellipsis)) {
            val base: CharSequence = if (source is Spanned) {
                SpannableStringBuilder(source, 0, end)
            } else {
                source.subSequence(0, end).toString()
            }
            return base
        }
        return withEllipsis(source, end, ellipsis)
    }

    private fun trimEndIndex(text: String, end: Int): Int {
        var index = end
        while (index > 0 && text[index - 1].isWhitespace()) index--
        return index
    }

    /** Keeps spans (for example EmojiCompat's EmojiSpan) when shortening. */
    private fun withEllipsis(source: CharSequence, end: Int, ellipsis: String): CharSequence {
        val base: CharSequence = if (source is Spanned) {
            SpannableStringBuilder(source, 0, end)
        } else {
            source.subSequence(0, end).toString()
        }
        if (base.toString().endsWith(ellipsis)) return base
        if (base is SpannableStringBuilder) {
            base.append(ellipsis)
            return base
        }
        return base.toString() + ellipsis
    }

    private fun fits(
        text: CharSequence,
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
}

/**
 * Optional EmojiCompat bridge. androidx.emoji2 is present at runtime through
 * Compose but not on the app's compile classpath, so it is resolved lazily and
 * every failure falls back to the untouched text. When configured, emoji that
 * the device font (e.g. a HarmonyOS Sans build without a colour-emoji
 * fallback) cannot draw become EmojiSpans instead of tofu boxes.
 */
internal object ImeEmojiText {
    private class Api(
        val isConfigured: java.lang.reflect.Method,
        val get: java.lang.reflect.Method,
        val process: java.lang.reflect.Method,
    )

    private val api: Api? by lazy {
        runCatching {
            val type = Class.forName("androidx.emoji2.text.EmojiCompat")
            Api(
                type.getMethod("isConfigured"),
                type.getMethod("get"),
                type.getMethod("process", CharSequence::class.java),
            )
        }.getOrNull()
    }

    fun safe(text: String): CharSequence {
        if (text.isEmpty()) return text
        val compat = api ?: return text
        return runCatching {
            if (compat.isConfigured.invoke(null) != true) return@runCatching text
            val instance = compat.get.invoke(null) ?: return@runCatching text
            val processed = compat.process.invoke(instance, text) as? CharSequence
            processed ?: text
        }.getOrNull() ?: text
    }
}
