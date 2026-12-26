package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import com.openless.app.ImeVoiceSlide.Target
import java.util.concurrent.CompletableFuture
import org.json.JSONObject

internal object ImeFloatingPolicy {
    const val OPACITY = "ime_floating_opacity"
    fun opacity(percent: Int) = percent.coerceIn(45, 100)
    fun alpha(floating: Boolean, percent: Int) = if (floating) opacity(percent) / 100f else 1f
    fun switchAllowed(capture: Boolean, busy: Boolean) = !capture && !busy
}

internal data class ImeFloatingChoice(val id: String, val name: String)
internal data class ImeFloatingRelease(val style: ImeFloatingChoice?, val translate: Boolean, val language: ImeFloatingChoice?) {
    val target get() = if (translate) Target.TRANSLATE else Target.POLISH
    // No language override means Core uses the recording's configured default.
    fun writeTo(request: JSONObject) {
        request.put("imeFloatingPolish", true)
        style?.let { request.put("styleId", it.id) }
        if (translate) language?.let { request.put("imeTranslationTarget", it.id) }
    }
}

internal class ImeFloatingControls(private val context: Context, private val colors: ImePalette,
    switch: () -> Unit, dock: () -> Unit) {
    var dictate: (ImeFloatingRelease) -> Unit = {}
    var delete: () -> Unit = {}
    var enter: () -> Unit = {}
    var phrases: () -> Unit = {}
    private var release = ImeFloatingRelease(null, false, null)
    private var menu: Target? = null
    private var generation = 0
    private var recording = false
    var options: (Target) -> CompletableFuture<List<ImeFloatingChoice>> = { target ->
        if (target == Target.POLISH) ImeStylePicker.enabledStyles().thenApply { rows ->
            rows.map { ImeFloatingChoice(it.getString("id"), it.getString("name")) }
        } else CompletableFuture.supplyAsync {
            val config = JSONObject(OpenLessNative.nativeInvoke("get_native_translation_config", "{}")).getJSONObject("value")
            val catalog = config.getJSONArray("catalog")
            val default = config.optString("targetLanguage")
            (0 until catalog.length()).map { catalog.getJSONObject(it).getString("nativeName") }
                .sortedByDescending { it == default }.map { ImeFloatingChoice(it, it) }
        }
    }
    private fun dp(value: Int) = (context.resources.displayMetrics.density * value).toInt()
    private fun surface(color: Int, radius: Int = 24) = GradientDrawable().apply { setColor(color); cornerRadius = dp(radius).toFloat() }
    private fun row() = LinearLayout(context).apply { gravity = Gravity.CENTER }
    private fun LinearLayout.cell(view: View) = addView(view, LinearLayout.LayoutParams(0, -1, 1f))
    private fun icon(id: String, title: String, action: () -> Unit) = object : View(context) {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        init {
            tag = id; contentDescription = title; isFocusable = true
            setOnClickListener { if (isEnabled) action() }
        }
        override fun getAccessibilityClassName() = android.widget.ImageButton::class.java.name
        override fun onDraw(canvas: Canvas) {
            paint.color = if (isPressed || isFocused) colors.accent else colors.text
            ImeIcons.tool(canvas, paint, tag as String, width / 2f, height / 2f, minOf(dp(23), width, height).toFloat())
        }
    }
    private val mode = icon("voice", "语音键盘", switch)
    private val dockButton = icon("dock", "恢复到底部停靠", dock)
    val rail = row().apply {
        tag = "ime-floating-rail"; setBackgroundColor(colors.surface)
        isClickable = true; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(mode, dp(48), -1); cell(View(context)); addView(dockButton, dp(48), -1)
    }
    private val dragSpace = View(context).apply { isClickable = true }
    fun canDragVoice(localY: Float) = picker.visibility != View.VISIBLE || localY !in picker.top.toFloat()..picker.bottom.toFloat()
    val voiceHeight get() = dp(if (picker.visibility == View.VISIBLE) 148 else 104)
    private val voiceSurface = if (colors.dark) 0xFF121416.toInt() else android.graphics.Color.WHITE
    private val controlSurface = if (colors.dark) 0xFF24282B.toInt() else 0xFFF3F6F7.toInt()
    private val mic = ImeVoiceButton(context, colors.copy(key = voiceSurface, separator = colors.accent)) {
        if (it == ImeVoiceGesture.TAP) dictate(release)
    }.apply {
        elevation = dp(3).toFloat()
        background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(controlSurface)
        }
    }
    private val common = icon("clipboard", "常用语") { switch(); phrases() }
    private val typing = icon("modes", "打字键盘", switch)
    private val erase = icon("erase", "退格") { delete() }
    private val newline = icon("enter", "回车") { enter() }
    private fun pill(title: String, action: () -> Unit) = TextView(context).apply {
        text = title; contentDescription = title; gravity = Gravity.CENTER; textSize = 14f
        setTextColor(colors.text); background = surface(controlSurface); isFocusable = true
        setPadding(dp(8), 0, dp(8), 0); maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END
        setOnClickListener { action() }
    }
    private val polish = pill("风格包") { open(Target.POLISH) }
    private val translate = pill("翻译") { open(Target.TRANSLATE) }
    private val choices = row()
    private val picker = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false; visibility = View.GONE; addView(choices)
    }
    private fun closeMenu() {
        generation++; menu = null; picker.visibility = View.GONE; choices.removeAllViews()
    }
    private fun open(target: Target) {
        val collapse = menu == target
        closeMenu()
        if (collapse) return
        menu = target
        if (target == Target.TRANSLATE) {
            release = release.copy(translate = true)
            translate.setTextColor(colors.accent)
        }
        val token = generation
        picker.visibility = View.VISIBLE; picker.scrollTo(0, 0)
        fun status(label: String) { choices.addView(pill(label, ::closeMenu), -2, dp(40)) }
        status("加载中…")
        options(target).whenComplete { rows, error -> picker.post {
            if (generation != token) return@post
            choices.removeAllViews()
            if (target == Target.TRANSLATE) {
                choices.addView(pill("不翻译") {
                    release = release.copy(translate = false, language = null)
                    translate.text = "翻译"; translate.contentDescription = "翻译"
                    translate.setTextColor(colors.text); closeMenu()
                }, LinearLayout.LayoutParams(-2, dp(40)).apply { marginEnd = dp(6) })
            }
            if (error != null || rows.isNullOrEmpty()) status(if (target == Target.POLISH) "保留当前风格" else "保留当前语言")
            else rows.forEach { option ->
                val button = pill(option.name) {
                    if (generation != token) return@pill
                    if (target == Target.POLISH) release = release.copy(style = option)
                    else release = release.copy(language = option)
                    val label = if (target == Target.POLISH) polish else translate
                    label.text = option.name; label.contentDescription = option.name
                    closeMenu()
                }
                choices.addView(button, LinearLayout.LayoutParams(-2, dp(40)).apply { marginEnd = dp(6) })
            }
        } }
    }
    private fun side(first: View, second: View, selector: View) = row().apply {
        orientation = LinearLayout.VERTICAL
        clipChildren = false
        for (button in listOf(first, second, selector)) {
            button.elevation = dp(2).toFloat()
            button.background = surface(controlSurface)
            addView(button, LinearLayout.LayoutParams(if (button === selector) -1 else dp(40), dp(40)).apply {
                setMargins(dp(2), dp(2), dp(2), dp(2))
            })
        }
        selector.visibility = View.GONE
    }
    private val actions = row().apply {
        clipChildren = false
        cell(side(common, typing, polish)); addView(mic, dp(70), dp(70)); cell(side(erase, newline, translate))
    }
    val voice = row().apply {
        tag = "ime-floating-voice"; orientation = LinearLayout.VERTICAL
        isClickable = true
        setPadding(dp(4), dp(8), dp(4), dp(8))
        setBackgroundColor(android.graphics.Color.TRANSPARENT)
        clipToPadding = false
        addView(dragSpace, LinearLayout.LayoutParams(-1, 0, 1f))
        addView(picker, -1, dp(44)); addView(actions, -1, dp(88))
    }
    fun showVoice(active: Boolean) {
        mode.tag = if (active) "modes" else "voice"
        mode.contentDescription = if (active) "打字键盘" else "语音键盘"
        rail.visibility = if (active) View.GONE else View.VISIBLE
        mode.invalidate()
        if (!active) closeMenu()
    }
    private val idleButtons = listOf(mode, dockButton, common, typing, erase, newline)
    fun render(message: String, capture: Boolean, busy: Boolean, canStart: Boolean, owned: Boolean, level: Float?) {
        val idle = ImeFloatingPolicy.switchAllowed(capture, busy)
        for (button in idleButtons) { button.isEnabled = idle; button.alpha = if (idle) 1f else .4f }
        val selecting = (capture || busy) && owned
        polish.isEnabled = selecting && !busy
        translate.isEnabled = selecting && !busy
        if (busy && menu != null) closeMenu()
        if (recording != selecting) {
            recording = selecting
            closeMenu(); release = ImeFloatingRelease(null, false, null)
            // 录音保持时保留左侧三个操作键（常用语/打字键盘/风格包）：左列两键仅禁用不隐藏，
            // 右列仍按原行为收起。禁用态由上方 idleButtons 设置，点击不会穿透录音锁。
            for (button in listOf(common, typing)) button.visibility = View.VISIBLE
            for (button in listOf(erase, newline)) button.visibility = if (selecting) View.GONE else View.VISIBLE
            for ((button, title) in listOf(polish to "风格包", translate to "翻译")) {
                button.visibility = if (selecting) View.VISIBLE else View.GONE
                button.text = title; button.contentDescription = title
                button.setTextColor(if (button === polish) colors.accent else colors.text)
            }
        }
        mic.isRecording = capture; mic.isProcessing = busy; mic.isEnabled = if (capture) owned else idle && canStart
        mic.contentDescription = if (capture) "结束听写" else "开始听写"
        if (level != null) mic.audioLevel = level
        voice.contentDescription = message.ifBlank { mic.contentDescription.toString() }
    }
}
