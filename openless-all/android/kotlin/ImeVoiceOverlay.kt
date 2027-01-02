package com.openless.app

import android.content.Context
import android.graphics.Typeface
import android.graphics.Canvas
import android.graphics.Paint
import android.widget.FrameLayout
import android.widget.ProgressBar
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
    private fun label(id: String, size: Int, color: Int) = TextView(context).apply {
        tag = id
        gravity = Gravity.CENTER
        isSingleLine = true
        includeFontPadding = false
        setTextColor(color)
        setAutoSizeTextTypeUniformWithConfiguration(10, size, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
    }
    private val title = label("ime-voice-release-hint", 19, palette.text).apply {
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val hint = label("ime-voice-slide-hint", 14, palette.secondaryText)
    private val message = label("ime-voice-message", 14, palette.text).apply {
        ellipsize = android.text.TextUtils.TruncateAt.START
    }
    val waveform = HoldWave(context, palette).apply { tag = "ime-voice-waveform" }
    private val loading = ProgressBar(context).apply {
        indeterminateTintList = android.content.res.ColorStateList.valueOf(palette.accent)
        visibility = GONE
    }

    init {
        tag = "ime-voice-sheet"
        orientation = VERTICAL
        gravity = Gravity.CENTER
        setPadding(dp(6), dp(5), dp(6), dp(5))
        isClickable = true
        visibility = GONE
        setBackgroundColor(palette.surface)
        // The host inserts gesture targets above and its cancel control below this flexible area.
        val content = object : LinearLayout(context) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val available = MeasureSpec.getSize(heightMeasureSpec)
                val compact = available < dp(126)
                title.layoutParams.height = minOf(dp(if (compact) 20 else 26), available / 3)
                hint.layoutParams.height = if (available < dp(70)) 0 else dp(if (compact) 18 else 24)
                message.layoutParams.height = minOf(dp(24), available / 4)
                super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            }
        }.apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            addView(View(context), LayoutParams(1, 0, .55f))
            addView(title, LayoutParams(-1, dp(26)))
            addView(hint, LayoutParams(-1, dp(24)))
            addView(FrameLayout(context).apply {
                addView(waveform, FrameLayout.LayoutParams(-1, -1))
                addView(loading, FrameLayout.LayoutParams(dp(24), dp(24), Gravity.CENTER))
            }, LayoutParams(-1, 0, 1.45f))
            addView(message, LayoutParams(-1, dp(24)).apply { setMargins(dp(12), 0, dp(12), 0) })
            addView(View(context), LayoutParams(1, 0, .5f))
        }
        addView(content, LayoutParams(-1, 0, 1f))
    }

    fun render(caption: String, recording: Boolean, busy: Boolean, level: Float?, english: Boolean, held: ImeVoiceSlide.Target?) {
        visibility = if (held != null || recording || busy) VISIBLE else GONE
        val latest = caption.substringAfterLast('\n')
        if (message.text != latest) message.text = latest
        message.visibility = if (latest.isBlank()) INVISIBLE else VISIBLE
        val cancelling = held == ImeVoiceSlide.Target.CANCEL
        val prompt = when {
            cancelling -> if (english) "Release to cancel" else "松手取消输入"
            busy -> if (english) "Processing…" else "正在识别…"
            held == ImeVoiceSlide.Target.TRANSLATE -> if (english) "Release to translate" else "松手翻译"
            held == ImeVoiceSlide.Target.POLISH -> if (english) "Release to polish" else "松手润色"
            held == ImeVoiceSlide.Target.HOLD -> if (english) "Release to keep recording" else "松手保持录音"
            recording -> if (english) "Listening…" else "正在聆听…"
            else -> if (english) "Preparing microphone…" else "正在准备麦克风…"
        }
        val guidance = when {
            cancelling -> if (english) "Slide away to continue" else "滑离取消键继续录音"
            busy -> ""
            held != null -> if (english) "Release to finish · Slide up for options" else "松手结束 · 滑到上方选择操作"
            else -> if (english) "Tap to finish" else "点击结束录音"
        }
        if (title.text != prompt) title.text = prompt
        if (hint.text != guidance) hint.text = guidance
        val color = if (cancelling) palette.error else palette.text
        if (title.currentTextColor != color) title.setTextColor(color)
        loading.visibility = if (!cancelling && (busy || !recording) && visibility == VISIBLE) VISIBLE else GONE
        waveform.visibility = if (loading.visibility == VISIBLE) INVISIBLE else VISIBLE
        waveform.cancelling = cancelling
        if (!recording) waveform.clear() else if (level != null) waveform.push(level)
    }
}

internal class HoldWave(context: Context, private val palette: ImePalette) : View(context) {
    private val density = resources.displayMetrics.density
    private val samples = FloatArray(11)
    private val displayed = FloatArray(samples.size)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeCap = Paint.Cap.ROUND }
    var cancelling = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }

    fun push(value: Float) {
        samples.copyInto(samples, 1, 0, samples.lastIndex)
        samples[0] = if (value.isFinite()) kotlin.math.sqrt(value.coerceIn(0f, 1f)) else 0f
        if (!cancelling) postInvalidateOnAnimation()
    }

    fun clear() {
        samples.fill(0f)
        displayed.fill(0f)
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val cx = width / 2f
        val cy = height / 2f
        if (cancelling) {
            val radius = minOf(cx, cy, density * 32f)
            paint.color = palette.error
            paint.alpha = 30
            canvas.drawCircle(cx, cy, radius, paint)
            paint.color = palette.error
            paint.strokeWidth = density * 2f
            val d = radius * .32f
            canvas.drawLine(cx - d, cy - d, cx + d, cy + d, paint)
            canvas.drawLine(cx - d, cy + d, cx + d, cy - d, paint)
            return
        }
        paint.color = palette.secondaryText
        val spacing = minOf(width / 21f, density * 6f)
        paint.strokeWidth = spacing / 2f
        val animate = android.animation.ValueAnimator.areAnimatorsEnabled()
        val compact = height < density * 34f
        var settling = false
        for (i in samples.indices) {
            val delta = samples[i] - displayed[i]
            if (animate && kotlin.math.abs(delta) > .01f) {
                displayed[i] += delta * .48f
                settling = true
            } else displayed[i] = samples[i]
            val bar = if (compact) 5f + 17f * displayed[i] else 12f + 22f * displayed[i]
            val half = (minOf(height.toFloat(), density * bar) - paint.strokeWidth).coerceAtLeast(0f) / 2f
            val offset = i * spacing
            canvas.drawLine(cx + offset, cy - half, cx + offset, cy + half, paint)
            if (i != 0) canvas.drawLine(cx - offset, cy - half, cx - offset, cy + half, paint)
        }
        if (settling) postInvalidateOnAnimation()
    }
}
