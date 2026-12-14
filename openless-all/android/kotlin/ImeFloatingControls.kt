package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import com.openless.app.ImeVoiceSlide.Target

internal object ImeFloatingPolicy {
    const val OPACITY = "ime_floating_opacity"
    fun opacity(percent: Int) = percent.coerceIn(45, 100)
    fun alpha(floating: Boolean, percent: Int) = if (floating) opacity(percent) / 100f else 1f
    fun toggle(current: Target, choice: Target) = if (current == choice) Target.NORMAL else choice
    fun switchAllowed(capture: Boolean, busy: Boolean) = !capture && !busy
}

internal class ImeFloatingControls(private val context: Context, private val colors: ImePalette,
    switch: () -> Unit, dock: () -> Unit) {
    var dictate: (Target) -> Unit = {}
    var delete: () -> Unit = {}
    var enter: () -> Unit = {}
    var hide: () -> Unit = {}
    private var target = Target.NORMAL
    private fun dp(value: Int) = (context.resources.displayMetrics.density * value).toInt()
    private fun surface(color: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(16).toFloat() }
    private fun row() = LinearLayout(context).apply { gravity = Gravity.CENTER; background = surface(colors.surface) }
    private fun LinearLayout.cell(view: View) = addView(view, LinearLayout.LayoutParams(0, -1, 1f))
    private fun icon(id: String, title: String, action: () -> Unit) = object : View(context) {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        init {
            tag = id; contentDescription = title; isFocusable = true
            setOnClickListener { if (isEnabled) action() }
        }
        override fun getAccessibilityClassName() = android.widget.ImageButton::class.java.name
        override fun onDraw(canvas: Canvas) {
            paint.color = if (isSelected || isPressed || isFocused) colors.accent else colors.text
            ImeIcons.tool(canvas, paint, tag as String, width / 2f, height / 2f, minOf(dp(24), width, height).toFloat())
        }
    }
    private val mode = icon("voice", "语音键盘", switch)
    private val dockButton = icon("dock", "恢复到底部停靠", dock)
    private val close = icon("hide", "收起键盘") { hide() }
    val rail = row().apply {
        tag = "ime-floating-rail"
        // Consume DOWN in the empty center so the shell can intercept a drag.
        isClickable = true; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(mode, dp(48), -1)
        cell(View(context))
        addView(dockButton, dp(48), -1)
        addView(close, dp(48), -1)
    }
    private val preview = TextView(context).apply {
        textSize = 15f; gravity = Gravity.CENTER; setTextColor(colors.text)
        setPadding(dp(12), 0, dp(12), 0); isClickable = true
        // Keep the newest lines visible as the transcript grows.
        addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> followTail() }
    }
    private fun followTail() {
        val layout = preview.layout ?: return
        preview.scrollTo(0, (layout.height - preview.height + preview.compoundPaddingTop + preview.compoundPaddingBottom).coerceAtLeast(0))
    }
    private val mic = ImeVoiceButton(context, colors) { if (it == ImeVoiceGesture.TAP) dictate(target) }
    private val typing = icon("modes", "打字键盘", switch)
    private val erase = icon("erase", "退格") { delete() }
    private val newline = icon("enter", "回车") { enter() }
    private val polish = icon("polish", "润色") { select(Target.POLISH) }
    private val translate = icon("translation", "翻译") { select(Target.TRANSLATE) }
    private fun select(choice: Target) {
        target = ImeFloatingPolicy.toggle(target, choice)
        for ((button, action) in listOf(polish to Target.POLISH, translate to Target.TRANSLATE)) {
            button.isSelected = target == action
            button.background = surface(if (button.isSelected) colors.pressed else colors.surface)
        }
    }
    val voice = row().apply {
        tag = "ime-floating-voice"; orientation = LinearLayout.VERTICAL
        addView(preview, LinearLayout.LayoutParams(-1, 0, 1f))
        addView(mic, LinearLayout.LayoutParams(dp(96), 0, 2f))
        addView(row().apply { cell(typing); cell(polish); cell(translate); cell(erase); cell(newline) }, LinearLayout.LayoutParams(-1, 0, 1f))
    }
    fun showVoice(active: Boolean) {
        mode.tag = if (active) "modes" else "voice"
        mode.contentDescription = if (active) "打字键盘" else "语音键盘"
        mode.invalidate()
        if (!active) select(Target.NORMAL)
    }
    private val idleButtons = listOf(mode, dockButton, close, typing, erase, newline)
    fun render(message: String, capture: Boolean, busy: Boolean, canStart: Boolean, owned: Boolean, level: Float?) {
        val idle = ImeFloatingPolicy.switchAllowed(capture, busy)
        for (button in idleButtons) { button.isEnabled = idle; button.alpha = if (idle) 1f else .4f }
        mic.isRecording = capture; mic.isProcessing = busy; mic.isEnabled = if (capture) owned else idle && canStart
        mic.contentDescription = if (capture) "结束听写" else "开始听写"
        if (level != null) mic.audioLevel = level
        val caption = message.ifBlank { mic.contentDescription.toString() }
        if (preview.text != caption) { preview.text = caption; preview.post { followTail() } }
    }
}
