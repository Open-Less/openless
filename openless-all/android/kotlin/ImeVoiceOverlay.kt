package com.openless.app

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

internal class ImeVoiceErrors(private val context: Context) {
    private var shown: String? = null
    fun update(error: String?) {
        if (error == shown) return
        shown = error
        if (!error.isNullOrBlank()) Toast.makeText(context, error, Toast.LENGTH_SHORT).show()
    }
}

/** Mounted above the body, never in the keyboard's vertical measurement flow. */
internal class ImeVoiceOverlay(context: Context, private val palette: ImePalette) : LinearLayout(context) {
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private fun label(id: String, size: Float) = TextView(context).apply {
        tag = id; gravity = Gravity.CENTER; textSize = size; setTextColor(palette.text)
    }
    val waveform = ImeTypingPanel.LevelView(context, palette).apply { tag = "ime-voice-waveform" }
    private val hint = label("ime-voice-release-hint", 22f).apply {
        isSingleLine = true
        setAutoSizeTextTypeUniformWithConfiguration(10, 22, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
        typeface = Typeface.DEFAULT_BOLD
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val message = label("ime-voice-message", 15f).apply {
        setSingleLine()
        ellipsize = android.text.TextUtils.TruncateAt.START
    }
    init {
        tag = "ime-voice-sheet"
        orientation = VERTICAL; gravity = Gravity.CENTER
        setPadding(dp(16), dp(8), dp(16), dp(8))
        isClickable = true; visibility = GONE
        background = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(palette.surface, palette.auxiliary))
        addView(waveform, LayoutParams(-1, 0, 1f))
        addView(hint, LayoutParams(-1, dp(44)))
        addView(message, LayoutParams(-1, dp(36)))
    }
    fun render(caption: String, recording: Boolean, busy: Boolean, level: Float?, english: Boolean, held: ImeVoiceSlide.Target?) {
        visibility = if (held != null || recording || busy) VISIBLE else GONE
        if (message.text != caption) message.text = caption
        message.visibility = if (caption.isBlank()) GONE else VISIBLE
        val prompt = when (held) {
            ImeVoiceSlide.Target.CANCEL -> if (english) "Release to cancel" else "松手取消"
            ImeVoiceSlide.Target.TRANSLATE -> if (english) "Release to translate" else "松手翻译"
            ImeVoiceSlide.Target.POLISH -> if (english) "Release to polish" else "松手润色"
            ImeVoiceSlide.Target.HOLD -> if (english) "Release to keep recording" else "松手保持录音"
            ImeVoiceSlide.Target.NORMAL -> if (english) "Release to send" else "松手发送"
            null -> if (!recording) "" else if (english) "Tap to finish" else "点击结束录音"
        }
        if (hint.text != prompt) hint.text = prompt
        hint.visibility = if (prompt.isEmpty()) GONE else VISIBLE
        val color = when (held) {
            ImeVoiceSlide.Target.CANCEL -> palette.error
            ImeVoiceSlide.Target.NORMAL, null -> palette.secondaryText
            else -> palette.accent
        }
        if (hint.currentTextColor != color) hint.setTextColor(color)
        if (!recording) waveform.clear() else if (level != null) waveform.push(if (level.isFinite()) level.coerceIn(0f, 1f) else 0f)
    }
}
