package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.SeekBar
import android.widget.TextView
import com.openless.app.ImeVoiceSlide.Target

internal object ImeFloatingPolicy {
    const val OPACITY = "ime_floating_opacity"
    fun opacity(percent: Int) = percent.coerceIn(45, 100)
    fun alpha(floating: Boolean, percent: Int) = if (floating) opacity(percent) / 100f else 1f
    fun toggle(current: Target, choice: Target) = if (current == choice) Target.NORMAL else choice
    fun switchAllowed(capture: Boolean, busy: Boolean) = !capture && !busy
}

/** Two siblings in the shell: the rail stays above either body, never above the editor. */
internal class ImeFloatingControls(private val context: Context, private val colors: ImePalette,
    initial: Int, switch: () -> Unit, dock: () -> Unit, opacity: (Int) -> Unit) {
    var dictate: (Target) -> Unit = {}
    var delete: () -> Unit = {}
    var enter: () -> Unit = {}
    private var target = Target.NORMAL
    private fun dp(value: Int) = (context.resources.displayMetrics.density * value).toInt()
    private fun surface(color: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(12).toFloat() }
    private fun label(title: String, click: (() -> Unit)? = null) = TextView(context).apply {
        text = title; textSize = 14f; gravity = Gravity.CENTER; setTextColor(colors.text)
        if (click != null) setOnClickListener { click() }
    }
    private fun row() = LinearLayout(context).apply { gravity = Gravity.CENTER; background = surface(colors.surface) }
    private fun LinearLayout.cell(view: View, weight: Float = 1f) = addView(view, LinearLayout.LayoutParams(0,-1,weight))
    private val mode = label("语音", switch)
    private val dockButton = label("停靠 ↓", dock).apply { contentDescription = "恢复到底部停靠" }
    private val percent = label("${ImeFloatingPolicy.opacity(initial)}%").apply { textSize = 12f; isClickable = true }
    val rail = row().apply {
        tag = "ime-floating-rail"
        cell(mode); cell(percent, .8f)
        cell(SeekBar(context).apply {
            contentDescription = "悬浮键盘不透明度"; max = 55; progress = ImeFloatingPolicy.opacity(initial) - 45
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: SeekBar, value: Int, user: Boolean) {
                    percent.text = "${value + 45}%"; opacity(value + 45)
                    if (user && !bar.isPressed) onStopTrackingTouch(bar)
                }
                override fun onStartTrackingTouch(bar: SeekBar) = Unit
                override fun onStopTrackingTouch(bar: SeekBar) {
                    context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).edit()
                        .putInt(ImeFloatingPolicy.OPACITY, bar.progress + 45).apply()
                }
            })
        }, 2.5f); cell(dockButton, 1.2f)
    }
    private val preview = label("").apply { maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.START; setPadding(dp(12),0,dp(12),0); isClickable = true }
    private val mic = ImeVoiceButton(context, colors) { if (it == ImeVoiceGesture.TAP) dictate(target) }
    private val erase = label("⌫") { delete() }.apply { contentDescription = "退格"; textSize = 24f }
    private val newline = label("↵") { enter() }.apply { contentDescription = "回车"; textSize = 26f }
    private val polish = label("润色") { select(Target.POLISH) }
    private val translate = label("翻译") { select(Target.TRANSLATE) }
    private fun select(choice: Target) {
        target = ImeFloatingPolicy.toggle(target, choice)
        for ((button, action) in listOf(polish to Target.POLISH, translate to Target.TRANSLATE)) {
            button.isSelected = target == action
            button.background = surface(if (button.isSelected) colors.pressed else colors.surface)
        }
    }
    val voice = row().apply {
        tag = "ime-floating-voice"; orientation = LinearLayout.VERTICAL
        addView(preview, LinearLayout.LayoutParams(-1,0,1f))
        addView(row().apply { cell(erase); cell(mic, 1.6f); cell(newline) }, LinearLayout.LayoutParams(-1,0,2f))
        addView(row().apply { cell(polish); cell(translate) }, LinearLayout.LayoutParams(-1,0,1f))
    }
    fun showVoice(active: Boolean) {
        mode.text = if (active) "打字" else "语音"
        if (!active) select(Target.NORMAL)
    }
    fun render(message: String, capture: Boolean, busy: Boolean, canStart: Boolean, owned: Boolean, level: Float?) {
        val idle = ImeFloatingPolicy.switchAllowed(capture, busy)
        mode.isEnabled = idle; dockButton.isEnabled = idle; erase.isEnabled = idle; newline.isEnabled = idle
        mic.isRecording = capture; mic.isProcessing = busy; mic.isEnabled = if (capture) owned else idle && canStart
        mic.contentDescription = if (capture) "结束听写" else "开始听写"
        if (level != null) mic.audioLevel = level
        val caption = message.ifBlank { mic.contentDescription.toString() }
        if (preview.text != caption) preview.text = caption
    }
}
