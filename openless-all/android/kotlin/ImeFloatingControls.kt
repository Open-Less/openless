package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ScrollView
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
    private var release = ImeFloatingRelease(null, false, null)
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
            if (id == "brush") {
                val scale = minOf(width, height) / 48f
                canvas.save(); canvas.scale(scale, scale)
                paint.style = Paint.Style.STROKE; paint.strokeWidth = 1.8f
                canvas.drawRoundRect(17f, 13f, 31f, 21f, 1f, 1f, paint)
                canvas.drawRoundRect(16f, 21f, 32f, 26f, 1f, 1f, paint)
                canvas.drawRoundRect(22f, 26f, 26f, 35f, 2f, 2f, paint)
                canvas.restore()
            } else ImeIcons.tool(canvas, paint, tag as String, width / 2f, height / 2f, minOf(dp(23), width, height).toFloat())
        }
    }
    private val mode = icon("voice", "语音键盘", switch)
    private val dockButton = icon("dock", "恢复到底部停靠", dock)
    val rail = row().apply {
        tag = "ime-floating-rail"; setBackgroundColor(colors.surface)
        isClickable = true; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(mode, dp(48), -1); cell(View(context)); addView(dockButton, dp(48), -1)
    }
    fun canDragVoice(localX: Float) = picker.visibility != View.VISIBLE || localX < actions.left + picker.left
    val voiceHeight get() = dp(156)
    private val controlSurface = if (colors.dark) 0xF22A3342.toInt() else 0xF2F2F7FF.toInt()
    private val edge = if (colors.dark) 0x508597B6 else 0xB0FFFFFF.toInt()
    private fun glass() = GradientDrawable(GradientDrawable.Orientation.TL_BR,
        if (colors.dark) intArrayOf(0xF0435064.toInt(), 0xE72A3342.toInt(), 0xF01F2632.toInt())
        else intArrayOf(0xEFFFFFFF.toInt(), 0xC5F4FAFF.toInt(), 0xDDE4EEFA.toInt())
    ).apply {
        shape = GradientDrawable.OVAL
        setStroke(dp(1), edge)
    }
    private val micGlass = glass()
    private val spectrum = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        gradientType = GradientDrawable.SWEEP_GRADIENT
        setColors(intArrayOf(0xFF59DFFF.toInt(), 0xFF657EFF.toInt(), 0xFFAC69FF.toInt(),
            0xFFFF82C4.toInt(), 0xFFFFCE97.toInt(), 0xFF59DFFF.toInt()))
    }
    private val mic = ImeVoiceButton(context, colors.copy(key = controlSurface, separator = edge)) {
        if (it == ImeVoiceGesture.TAP) dictate(release)
    }.apply {
        elevation = dp(4).toFloat()
        background = micGlass
    }
    private val brush = icon("brush", "风格包") { tools() }
    private val typing = icon("modes", "打字键盘", switch)
    private val erase = icon("erase", "退格") { delete() }
    private val newline = icon("enter", "回车") { enter() }
    private fun pill(title: String, action: () -> Unit) = TextView(context).apply {
        text = title; contentDescription = title; gravity = Gravity.CENTER; textSize = 14f
        setTextColor(colors.text); background = surface(controlSurface); isFocusable = true
        setPadding(dp(8), 0, dp(8), 0); maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END
        setOnClickListener { if (isEnabled) action() }
    }
    private val polish = pill("润色") { open(Target.POLISH) }
    private val translate = pill("翻译") { open(Target.TRANSLATE) }
    private val choices = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val picker = ScrollView(context).apply {
        isVerticalScrollBarEnabled = false; visibility = View.GONE; addView(choices)
        setOnScrollChangeListener { _, _, y, _, _ ->
            val first = y / unit(51).coerceAtLeast(1)
            for (i in 0 until choices.childCount) choices.getChildAt(i).translationX = if (i == first) 0f else unit(26).toFloat()
        }
    }
    private val back = pill("←", ::closeMenu).apply {
        contentDescription = "返回"; textSize = 24f; background = glass(); visibility = View.GONE
    }
    private fun closeMenu() {
        generation++; picker.visibility = View.GONE; back.visibility = View.GONE
        choices.removeAllViews()
        for (button in listOf(brush, typing, erase, newline)) button.visibility = if (recording) View.GONE else View.VISIBLE
        for (button in listOf(polish, translate)) button.visibility = if (recording) View.VISIBLE else View.GONE
        preview.visibility = if (recording && preview.text.isNotBlank()) View.VISIBLE else View.GONE
    }
    private fun showChoices() {
        closeMenu()
        for (button in listOf(brush, typing, erase, newline, polish, translate, preview)) button.visibility = View.GONE
        back.visibility = View.VISIBLE; picker.visibility = View.VISIBLE; picker.scrollTo(0, 0)
    }
    private fun choice(label: String, selected: Boolean = false, run: () -> Unit) {
        val button = pill(label, run).apply {
            textSize = 13f; maxLines = 1; isSelected = selected
            setAutoSizeTextTypeUniformWithConfiguration(10, 13, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
            if (selected) setTextColor(colors.accent)
            translationX = if (choices.childCount == 0) 0f else unit(26).toFloat()
        }
        choices.addView(button, LinearLayout.LayoutParams(unit(68), unit(46)).apply {
            if (choices.childCount > 0) topMargin = unit(5)
        })
    }
    private fun tools() {
        showChoices()
        choice("悬浮键盘") { typing.performClick() }
        choice(release.style?.name ?: "润色方式", release.style != null) { open(Target.POLISH) }
        choice(release.language?.name ?: "翻译语言", release.translate) { open(Target.TRANSLATE) }
    }
    private fun open(target: Target) {
        showChoices()
        val token = generation
        val style = target == Target.POLISH
        val selected = if (style) release.style else release.language
        choice("加载中…", run = ::closeMenu)
        options(target).whenComplete { rows, error -> picker.post {
            if (generation != token) return@post
            choices.removeAllViews()
            if (error != null || rows.isNullOrEmpty()) choice("暂无选项", run = ::closeMenu)
            else rows.forEach { option ->
                val same = option.id == selected?.id
                choice(option.name, same) {
                    if (generation == token) {
                        val next = if (same) null else option
                        release = if (style) release.copy(style = next)
                            else release.copy(translate = next != null, language = next)
                        closeMenu()
                    }
                }
            }
        } }
    }
    private var orbitScale = 1f
    private fun unit(value: Int) = (dp(value) * orbitScale).toInt()
    private fun orbit(x: Int, y: Int, w: Int = 48, h: Int = 48) =
        FrameLayout.LayoutParams(unit(w), unit(h), Gravity.LEFT or Gravity.TOP).apply {
            leftMargin = unit(x)
            topMargin = unit(y)
        }

    private fun group(first: View, second: View, selector: TextView) = FrameLayout(context).apply {
        clipChildren = false
        for (button in listOf(first, second, selector)) {
            button.elevation = dp(2).toFloat()
            button.background = glass()
            addView(button)
        }
        selector.setPadding(dp(4), 0, dp(4), 0)
        selector.setAutoSizeTextTypeUniformWithConfiguration(10, 14, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
        selector.visibility = View.GONE
    }

    // Fan out around the mic at rest. Keep its hit box fixed across capture transitions.
    private fun positionTools() {
        // 148 dp square, scaled from the reference centres on a 340 × 342 canvas.
        mic.layoutParams = orbit(0, 70, 78, 78)
        newline.layoutParams = orbit(0, 0)
        erase.layoutParams = orbit(54, 6)
        brush.layoutParams = orbit(95, 47)
        typing.layoutParams = orbit(100, 100)
        back.layoutParams = orbit(0, 0)
        picker.layoutParams = orbit(54, 0, 94, 148)
        polish.layoutParams = orbit(50, 13)
        translate.layoutParams = orbit(100, 43)
        preview.layoutParams = orbit(80, 102, 68, 38)
    }
    private val preview = TextView(context).apply {
        visibility = View.GONE
        gravity = Gravity.CENTER
        textSize = 13f
        setTextColor(colors.text)
        setSingleLine()
        ellipsize = android.text.TextUtils.TruncateAt.START
        setPadding(dp(6), 0, dp(6), 0)
        background = surface(controlSurface, 12)
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private val actions = object : FrameLayout(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val side = minOf(MeasureSpec.getSize(widthMeasureSpec), MeasureSpec.getSize(heightMeasureSpec), dp(148))
            val scale = side.toFloat() / dp(148)
            if (scale != orbitScale) {
                orbitScale = scale
                positionTools()
            }
            val exact = MeasureSpec.makeMeasureSpec(side, MeasureSpec.EXACTLY)
            super.onMeasure(exact, exact)
        }
    }.apply {
        clipChildren = false
        addView(group(typing, brush, polish))
        addView(mic)
        addView(group(erase, newline, translate))
        addView(preview)
        addView(back); addView(picker)
        positionTools()
    }
    val voice = row().apply {
        tag = "ime-floating-voice"; orientation = LinearLayout.VERTICAL
        isClickable = true
        setPadding(dp(4), dp(4), dp(4), dp(4))
        setBackgroundColor(android.graphics.Color.TRANSPARENT)
        clipToPadding = false
        addView(actions, LinearLayout.LayoutParams(-1, 0, 1f))
    }
    fun showVoice(active: Boolean) {
        mode.tag = if (active) "modes" else "voice"
        mode.contentDescription = if (active) "打字键盘" else "语音键盘"
        rail.visibility = if (active) View.GONE else View.VISIBLE
        mode.invalidate()
        if (!active) { closeMenu(); release = ImeFloatingRelease(null, false, null) }
    }
    private val idleButtons = listOf(mode, dockButton, brush, typing, erase, newline)
    fun render(message: String, capture: Boolean, busy: Boolean, canStart: Boolean, owned: Boolean, level: Float?) {
        val idle = ImeFloatingPolicy.switchAllowed(capture, busy)
        for (button in idleButtons) { button.isEnabled = idle; button.alpha = if (idle) 1f else .4f }
        val selecting = (capture || busy) && owned
        polish.isEnabled = selecting && !busy
        translate.isEnabled = selecting && !busy
        if (busy && picker.visibility == View.VISIBLE) closeMenu()
        if (recording != selecting) {
            recording = selecting
            closeMenu()
            if (!selecting) release = ImeFloatingRelease(null, false, null)
            for (button in listOf(typing, brush, erase, newline)) button.visibility = if (selecting) View.GONE else View.VISIBLE
            for ((button, title) in listOf(polish to "润色", translate to "翻译")) {
                button.visibility = if (selecting) View.VISIBLE else View.GONE
                button.text = title
                button.contentDescription = button.text
                button.setTextColor(if (button === polish) colors.accent else colors.text)
            }
        }
        val selection = listOfNotNull(release.style?.name, release.language?.name).joinToString(" → ")
        val lastLine = if (selecting) selection.ifBlank { message.substringAfterLast('\n') } else ""
        if (preview.text != lastLine) preview.text = lastLine
        preview.visibility = if (picker.visibility == View.VISIBLE || lastLine.isBlank()) View.GONE else View.VISIBLE
        val ring = if (capture && owned && !busy) spectrum else micGlass
        if (mic.background !== ring) mic.background = ring
        mic.isRecording = capture; mic.isProcessing = busy; mic.isEnabled = if (capture) owned else idle && canStart
        mic.contentDescription = if (capture) "结束听写" else "开始听写"
        if (level != null) mic.audioLevel = level
        voice.contentDescription = message.ifBlank { mic.contentDescription.toString() }
    }
}
