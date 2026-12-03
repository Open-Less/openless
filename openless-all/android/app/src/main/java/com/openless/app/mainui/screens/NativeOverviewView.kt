package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import com.openless.app.mainui.components.*
import java.text.NumberFormat
import kotlin.math.roundToInt

/** P01: three horizontally scrollable feature cards, three metrics, then a 2x2 Android shortcut grid. */
class NativeOverviewView(context: Context, private val onHistory: () -> Unit,
    private val onHero: (Int) -> Unit, private val onShortcut: (Int) -> Unit,
    private val theme: MainUiTheme = MainUiTheme.from(context)
) : LinearLayout(context) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val numbers = NumberFormat.getIntegerInstance()
    private val values = List(3) { MainUiViews.text(context, "—", 24f, theme.text, true).apply {
        gravity = Gravity.CENTER; fontFeatureSettings = "tnum"
    } }
    val activityStatus = MainUiViews.column(context)
    private val cards = MainUiViews.column(context).apply { orientation = HORIZONTAL }
    private val dots = mutableListOf<android.widget.Button>()
    private var step = context.dp(300)
    private val pager = object : HorizontalScrollView(context) {
        init { isHorizontalScrollBarEnabled = false; clipToPadding = false }
        override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
            super.onSizeChanged(w, h, oldw, oldh)
            if (w > 0) {
                step = (w - context.dp(12)).coerceAtLeast(context.dp(160))
                for (index in 0 until cards.childCount) cards.getChildAt(index).layoutParams =
                    (cards.getChildAt(index).layoutParams as LinearLayout.LayoutParams).apply { width = step - context.dp(12) }
            }
        }
        override fun onTouchEvent(event: MotionEvent): Boolean {
            val result = super.onTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_UP) postDelayed({
                if (isAttachedToWindow) choose((scrollX.toFloat() / step).roundToInt().coerceIn(0, 2))
            }, 80)
            return result
        }
    }
    init {
        orientation = VERTICAL
        val titles = listOf(t("开口即写，轻松输入", "Speak naturally, write easily"),
            t("按场景切换表达风格", "A style for every occasion"), t("个人词典，识别更精准", "Your words, recognized better"))
        val subtitles = listOf(t("在其他应用使用 OpenLess 键盘与悬浮球", "Use the OpenLess keyboard and floating overlay in other apps"),
            t("口语精简、正式书信与技术文档", "Concise speech, formal letters and technical writing"),
            t("添加常用人名与术语，保留你的表达", "Add names and terminology that matter to you"))
        for (index in 0..2) cards.addView(MainUiViews.card(context, theme, 0).apply {
            clipToOutline = true
            addView(NativeHeroArtwork(context, index, theme), LayoutParams(-1, context.dp(224)))
            addView(MainUiViews.column(context, 16).apply {
                addView(MainUiViews.text(context, titles[index], 19f, theme.text, true))
                addView(MainUiViews.text(context, subtitles[index], 13f, theme.secondaryText), LayoutParams(-1, -2).apply { topMargin = context.dp(4) })
            })
            contentDescription = "${titles[index]}, ${subtitles[index]}"
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
            descendantFocusability = android.view.ViewGroup.FOCUS_BLOCK_DESCENDANTS
            isFocusable = true; isClickable = true
            setOnClickListener { onHero(index) }
        }, LayoutParams(context.dp(288), -1).apply { if (index < 2) marginEnd = context.dp(12) })
        pager.addView(cards, android.widget.FrameLayout.LayoutParams(-2, -2))
        addView(pager, LayoutParams(-1, -2))
        val indicators = LinearLayout(context).apply { gravity = Gravity.CENTER }
        for (index in 0..2) indicators.addView(MainUiViews.action(context, "•", theme, false) { choose(index) }.apply {
            contentDescription = titles[index]; setPadding(0, 0, 0, 0); background = null
            textSize = 20f; isSelected = index == 0; dots += this
        }, LayoutParams(context.dp(48), context.dp(48)))
        addView(indicators, LayoutParams(-1, -2))
        pager.setOnScrollChangeListener { _, x, _, _, _ ->
            val active = (x.toFloat() / step).roundToInt().coerceIn(0, 2)
            dots.forEachIndexed { i, dot -> dot.isSelected = i == active; dot.alpha = if (i == active) 1f else 0.35f }
        }
        val stats = MainUiViews.card(context, theme, 14).apply { orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        val labels = listOf(t("输入总字数", "Total characters"), t("累计记录", "Total sessions"), t("节省时间", "Time saved"))
        val units = listOf(t("字", "chars"), t("条", "sessions"), t("分钟 · 估算", "min · estimate"))
        for (index in 0..2) stats.addView(MainUiViews.column(context).apply {
            gravity = Gravity.CENTER; minimumHeight = context.dp(92)
            addView(MainUiViews.text(context, labels[index], 12.5f, theme.secondaryText).apply { gravity = Gravity.CENTER })
            addView(values[index], LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
            addView(MainUiViews.text(context, units[index], 12.5f, theme.secondaryText).apply { gravity = Gravity.CENTER })
            contentDescription = labels[index]
            setOnClickListener { onHistory() }; isFocusable = true
        }, LayoutParams(0, -2, 1f).apply { if (index > 0) marginStart = context.dp(8) })
        addView(stats, LayoutParams(-1, -2).apply { bottomMargin = context.dp(8) })
        addView(activityStatus, LayoutParams(-1, -2))
        addView(MainUiViews.text(context, t("设置", "Settings"), 14f, theme.secondaryText), LayoutParams(-1, -2).apply {
            topMargin = context.dp(16); bottomMargin = context.dp(12)
        })
        val shortcutTitles = listOf(t("语音设置", "Speech settings"), t("键盘设置", "Keyboard settings"),
            t("悬浮球与权限", "Floating overlay & permissions"), t("应用内录音", "In-app recording"))
        val glyphs = listOf(SettingsGlyph.WAVE, SettingsGlyph.KEYBOARD, SettingsGlyph.SLIDERS, SettingsGlyph.WAVE)
        repeat(2) { row ->
            addView(LinearLayout(context).apply {
                orientation = HORIZONTAL
                repeat(2) { column ->
                    val index = row * 2 + column
                    addView(MainUiViews.card(context, theme, 18).apply {
                        minimumHeight = context.dp(112)
                        addView(ImageView(context).apply {
                            setImageDrawable(SettingsGlyphDrawable(glyphs[index], theme.text))
                            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
                        }, LayoutParams(context.dp(30), context.dp(30)))
                        addView(MainUiViews.text(context, shortcutTitles[index], 16f, theme.text, true), LayoutParams(-1, -2).apply { topMargin = context.dp(18) })
                        contentDescription = shortcutTitles[index]
                        isFocusable = true; setOnClickListener { onShortcut(index) }
                    }, LayoutParams(0, -1, 1f).apply { if (column == 1) marginStart = context.dp(12) })
                }
            }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        }
    }
    private fun choose(index: Int) {
        if (android.animation.ValueAnimator.areAnimatorsEnabled()) pager.smoothScrollTo(index * step, 0)
        else pager.scrollTo(index * step, 0)
    }
    fun bindActivity(snapshot: NativeOverviewActivity) {
        values[0].text = numbers.format(snapshot.totalChars)
        values[1].text = numbers.format(snapshot.totalCount)
        values[2].text = "≈${numbers.format(snapshot.estimatedSavedMinutes)}"
        values[2].contentDescription = t("按每分钟打字 40 字估算，节省约 ${snapshot.estimatedSavedMinutes} 分钟", "Estimated ${snapshot.estimatedSavedMinutes} minutes saved versus typing 40 characters per minute")
        values.forEachIndexed { index, value ->
            val cell = value.parent as View
            val label = cell.contentDescription.toString().substringBefore(",")
            cell.contentDescription = "$label, ${value.contentDescription ?: value.text}"
        }
    }
}

/** Native illustrations of the three prototype scenes, not an interactive or fake keyboard. */
private class NativeHeroArtwork(context: Context, private val scene: Int, private val theme: MainUiTheme) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        background = if (theme.canvas == Color.BLACK) rounded(theme.surface, 0f) else android.graphics.drawable.GradientDrawable(
            android.graphics.drawable.GradientDrawable.Orientation.TOP_BOTTOM,
            when (scene) { 0 -> intArrayOf(0xff7ab8ff.toInt(), 0xffe3f0ff.toInt()); 1 -> intArrayOf(0xff86a8ff.toInt(), 0xffeaefff.toInt()); else -> intArrayOf(0xff6cc7e8.toInt(), 0xffe6f7fc.toInt()) })
    }
    override fun onDraw(canvas: Canvas) {
        val save = canvas.save()
        val scale = (width / 288f).coerceAtLeast(0.1f)
        canvas.translate(width / 2f, height / 2f); canvas.scale(scale, scale); canvas.translate(-122f, -70f)
        paint.color = theme.surface
        canvas.drawRoundRect(RectF(0f, 0f, 244f, 140f), 16f, 16f, paint)
        paint.color = theme.accent; paint.textSize = 13f; paint.typeface = mediumTypeface
        canvas.drawText(if (scene == 0) "OpenLess" else if (scene == 1) "Style · Translate" else "OpenLess · SenseVoice", 14f, 25f, paint)
        when (scene) {
            0 -> {
                paint.color = 0xff3d7eff.toInt(); canvas.drawRoundRect(RectF(188f, 10f, 231f, 36f), 13f, 13f, paint)
                val keys = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
                keys.forEachIndexed { row, text -> text.forEachIndexed { i, ch ->
                    val x = 8f + (10 - text.length) * 11f + i * 22f; val y = 45f + row * 23f
                    paint.color = theme.canvas; canvas.drawRoundRect(RectF(x, y, x + 19f, y + 20f), 5f, 5f, paint)
                    paint.color = theme.text; paint.textSize = 10f; canvas.drawText(ch.toString(), x + 6f, y + 14f, paint)
                } }
                paint.color = theme.canvas; canvas.drawRoundRect(RectF(40f, 117f, 204f, 133f), 5f, 5f, paint)
            }
            1 -> {
                paint.color = theme.secondaryText; paint.textSize = 11f; canvas.drawText("um, the draft, tomorrow at three", 14f, 56f, paint)
                paint.color = theme.text; paint.textSize = 12f; canvas.drawText("Review the draft tomorrow at 3.", 14f, 82f, paint)
                paint.color = theme.accent; canvas.drawText("EN       Style       Notes", 14f, 116f, paint)
            }
            else -> {
                listOf("OpenLess", "SenseVoice", "Android", "Sherpa").forEachIndexed { i, word ->
                    val x = 12f + i % 2 * 115f; val y = 43f + i / 2 * 42f
                    paint.color = theme.accentSoft; canvas.drawRoundRect(RectF(x, y, x + 105f, y + 32f), 12f, 12f, paint)
                    paint.color = theme.text; paint.textSize = 12f; canvas.drawText(word, x + 8f, y + 21f, paint)
                }
            }
        }
        canvas.restoreToCount(save)
    }
}
