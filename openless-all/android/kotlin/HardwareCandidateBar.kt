package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView

internal class HardwareCandidateBar(context: Context) : LinearLayout(context) {
    private val numbers = "¹²³⁴⁵"
    private fun dp(n: Int) = (resources.displayMetrics.density * n).toInt()
    private fun rounded(fill: Int, radius: Int, border: Boolean = false) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = dp(radius).toFloat()
        if (border) setStroke(1, 0xffdce0e5.toInt())
    }
    private fun TextView.style(value: String) {
        text = value
        textSize = 16f
        setSingleLine()
        // setSingleLine() alone leaves ellipsize at the platform default
        // for a single-line TextView, which truncates in the middle.
        // Pinning END keeps the head visible and never shows a middle
        // ellipsis; overlong words are paged onto their own line in
        // renderPage() instead of being squeezed or truncated.
        ellipsize = android.text.TextUtils.TruncateAt.END
        gravity = Gravity.CENTER
        setTextColor(0xff212327.toInt())
        setPadding(dp(6), 0, dp(6), 0)
    }
    private fun label(value: String) = TextView(context).apply { style(value) }
    private val tools = LinearLayout(context)
    private val language = HardwareToolIcon(context, HardwareToolIcon.Icon.LANGUAGE)
    private val header = LinearLayout(context)
    private val spelling = object : TextView(context) {
        private val caret = Paint().apply { color = 0xff287aff.toInt(); strokeWidth = dp(1).coerceAtLeast(1).toFloat() }
        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val x = compoundPaddingLeft + layout.getPrimaryHorizontal(text.length)
            canvas.drawLine(x, dp(5).toFloat(), x, height - dp(5).toFloat(), caret)
        }
    }.apply {
        style("")
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        textSize = 14f
        background = rounded(Color.WHITE, 13, true)
        setPadding(dp(10), 0, dp(10), 0)
    }
    private val smart = label("").apply { background = rounded(Color.WHITE, 13, true) }
    private val row = LinearLayout(context)
    private val words = LinearLayout(context).apply { orientation = VERTICAL }
    private val expand = label("∨").apply { setPadding(0, 0, 0, 0) }
    private var expanded = false
    private var available = dp(320)
    private var pages = listOf(0)
    private var accessory: View? = null
    private var accessoryHeight = 0
    val hasAccessory get() = accessory != null
    val voiceOpen get() = accessory?.tag == "ime-hardware-voice"
    private val caption = label("").apply { setSingleLine(false); maxLines = 2; textSize = 14f }
    private val finish = label("完成")
    private var voiceStarted = false
    fun showVoice(started: Boolean, done: () -> Unit, close: () -> Unit) {
        voiceStarted = started
        val panel = LinearLayout(context).apply {
            tag = "ime-hardware-voice"
            addView(caption, LayoutParams(0, -1, 1f))
            finish.setOnClickListener { done() }
            addView(finish, dp(60), -1)
            addView(label("×").apply { contentDescription = "关闭语音"; setOnClickListener { close() } }, dp(40), -1)
        }
        showAccessory(panel, 72)
    }
    fun updateVoice(message: String, capturing: Boolean, active: Boolean) {
        if (active) voiceStarted = true
        if (voiceStarted && !active) return dismissAccessory()
        if (caption.text != message) caption.text = message
        finish.isEnabled = capturing
        finish.alpha = if (capturing) 1f else .4f
    }
    fun showAccessory(panel: View, height: Int) {
        dismissAccessory()
        accessory = panel
        accessoryHeight = height + 6
        panel.background = rounded(Color.WHITE, 16, true)
        addView(panel, LayoutParams(-1, 0, 1f).apply { topMargin = dp(6) })
        renderPage()
    }
    fun dismissAccessory() {
        val panel = accessory ?: return
        if (voiceOpen) (panel as LinearLayout).removeAllViews()
        removeView(panel)
        accessory = null
        accessoryHeight = 0
        renderPage()
    }
    private var items = emptyList<ImeTypingPanel.Candidate>()
    private var special: ImeTypingPanel.Candidate? = null
    private var composition: Any? = null
    private var current = 0
    private var pending: Int? = null
    var onShowSoftKeyboard: (() -> Unit)? = null
    var onLanguage: (() -> Unit)? = null
    var onVoice: (() -> Unit)? = null
    var onEmoji: (() -> Unit)? = null
    var onDrag: ((Int, Int) -> Unit)? = null
    var loadMore: ((() -> Unit) -> Unit)? = null
    private val page get() = pages.indexOfLast { it <= current }.coerceAtLeast(0)
    private val start get() = pages[page]
    val composing get() = spelling.text.isNotEmpty() && !hasAccessory
    val widthDp get() = if (composing || hasAccessory) 320 else 168
    val heightDp get() = if (composing) (if (expanded) 220 else 112) else 40 + accessoryHeight
    fun setLanguage(pinyin: Boolean) {
        language.pinyin = pinyin
        language.contentDescription = if (pinyin) "拼音，切换英文" else "英文，切换拼音"
    }

    init {
        tag = "ime-hardware-candidates"
        orientation = VERTICAL
        tools.background = rounded(0xffeff0f2.toInt(), 20)
        fun tool(view: View, description: String, action: () -> Unit) {
            view.contentDescription = description
            view.setOnClickListener { action() }
            tools.addView(view, LayoutParams(0, -1, 1f))
        }
        tool(HardwareToolIcon(context, HardwareToolIcon.Icon.KEYBOARD).apply { tag = "ime-show-soft-keyboard" }, "切回软键盘") { onShowSoftKeyboard?.invoke() }
        tool(language, "拼英切换") { onLanguage?.invoke() }
        tool(HardwareToolIcon(context, HardwareToolIcon.Icon.MICROPHONE), "语音") { onVoice?.invoke() }
        tool(HardwareToolIcon(context, HardwareToolIcon.Icon.EMOJI), "表情") { onEmoji?.invoke() }
        addView(tools, LayoutParams(dp(168), dp(40)).apply { gravity = Gravity.CENTER_HORIZONTAL })
        header.addView(spelling, -2, -1)
        header.addView(android.widget.Space(context), LayoutParams(0, -1, 1f))
        header.addView(smart, -2, -1)
        addView(header, -1, dp(28))
        row.background = rounded(Color.WHITE, 12, true)
        row.setPadding(dp(4), dp(4), dp(4), dp(4))
        row.addView(words, LayoutParams(0, -1, 1f))
        expand.setOnClickListener { expanded = !expanded; renderPage(); requestLayout() }
        row.addView(expand, dp(34), dp(32))
        addView(row, LayoutParams(-1, 0, 1f).apply { topMargin = dp(3) })
        visibility = GONE
    }

    private var downX = 0f
    private var downY = 0f
    private var dragTools = false
    private var dragging = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            dragging = false
            downX = event.rawX
            downY = event.rawY
            dragTools = event.y < tools.bottom
        }
        if (dragTools && event.actionMasked == MotionEvent.ACTION_MOVE) {
            val dx = event.rawX - downX
            val dy = event.rawY - downY
            if (!dragging && dx * dx + dy * dy > slop * slop) {
                dragging = true
                val cancel = MotionEvent.obtain(event)
                cancel.action = MotionEvent.ACTION_CANCEL
                super.dispatchTouchEvent(cancel)
                cancel.recycle()
            }
            if (dragging) {
                onDrag?.invoke(dx.toInt(), dy.toInt())
                downX = event.rawX
                downY = event.rawY
            }
        }
        return dragging || super.dispatchTouchEvent(event)
    }

    fun submit(text: String, next: List<ImeTypingPanel.Candidate>, source: Any?) {
        if (composition != source || spelling.text.toString() != text) {
            current = 0
            expanded = false
            pending = null
        }
        composition = source
        spelling.text = text
        special = next.firstOrNull { it.identity.source in setOf("smart", "l2", "actor:l2", "rime-cloud") }
        items = if (special == null) next else next.filterNot { it === special }
        current = (pending?.takeIf { it in items.indices } ?: current).takeIf { it in items.indices } ?: 0
        pending = null
        if (visibility == VISIBLE) renderPage()
    }

    fun show(active: Boolean) {
        if (active == (visibility == VISIBLE)) return
        visibility = if (active) VISIBLE else GONE
        if (active) renderPage() else words.removeAllViews()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val toolParams = tools.layoutParams
        toolParams.width = minOf(width, dp(168))
        if (available != width) {
            available = width
            if (composing) renderPage()
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }

    private fun renderPage() {
        header.visibility = if (composing) VISIBLE else GONE
        row.visibility = header.visibility
        words.removeAllViews()
        if (!composing) return
        val extra = special
        smart.visibility = if (extra == null) GONE else VISIBLE
        spelling.maxWidth = dp(if (extra == null) 320 else 190)
        if (extra != null) {
            smart.maxWidth = dp(124)
            smart.text = "0 ${extra.label}"
            smart.setOnClickListener { if (smart.isShown && special === extra) extra.select() }
        }
        expand.text = if (expanded) "∧" else "∨"
        expand.contentDescription = if (expanded) "收起候选" else "展开候选"
        val room = (available - dp(34) - 2 * dp(4)).coerceAtLeast(1)
        val paint = expand.paint
        val padding = 2 * dp(4)
        fun required(index: Int, slot: Int) = kotlin.math.ceil(paint.measureText(items[index].label + numbers[slot])).toInt() + padding + 2
        val starts = mutableListOf(0)
        val widths = IntArray(items.size)
        var used = 0
        for (i in items.indices) {
            val slot = i - starts.last()
            var width = if (slot < numbers.length) required(i, slot) else 0
            // A single candidate wider than the whole room owns its line
            // alone; it is never shared, squeezed, or middle-truncated.
            val soloLong = width > room
            if (slot == numbers.length || soloLong || slot >= 3 && used + width > room) {
                starts.add(i)
                used = 0
                width = required(i, 0)
            }
            widths[i] = width
            used += width
        }
        pages = starts
        for (p in page until minOf(pages.size, page + if (expanded) 4 else 1)) {
            val line = LinearLayout(context)
            words.addView(line, LayoutParams(-1, 0, 1f))
            val end = pages.getOrNull(p + 1) ?: items.size
            val indices = pages[p] until end
            // Share the available glyph space proportionally, keeping padding fixed.
            val inset = padding + 2
            val budget = (room - inset * indices.count()).coerceAtLeast(1)
            val total = indices.sumOf { widths[it] - inset }.coerceAtLeast(budget)
            for (index in indices) {
                val item = items[index]
                val slot = index - pages[p]
                val cell = inset + ((widths[index] - inset).toLong() * budget / total).toInt()
                val word = label(item.label + if (p == page) numbers[slot] else "").apply {
                    setPadding(dp(4), 0, dp(4), 0)
                    includeFontPadding = false
                    val fontHeight = this.paint.descent() - this.paint.ascent()
                    if (fontHeight > dp(24)) {
                        setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, textSize * dp(24) / fontHeight)
                    }
                    setHorizontallyScrolling(false)
                    // Never squeeze with textScaleX (it distorts glyphs and
                    // still clips). A cell that cannot hold the label at
                    // full size shrinks the font uniformly, floored so the
                    // label stays legible; the label owns its line (above)
                    // so this only fires for a solo overlong word.
                    val glyphs = this.paint.measureText(text.toString())
                    val availText = (cell - inset).coerceAtLeast(1).toFloat()
                    if (glyphs > availText && glyphs > 0f) {
                        val shrunk = textSize * (availText / glyphs)
                        setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, maxOf(shrunk, dp(9).toFloat()))
                    }
                    if (index == current) background = rounded(0xffeff0f2.toInt(), 8)
                    setOnClickListener { if (isShown && items.getOrNull(index) === item) item.select() }
                }
                line.addView(word, LayoutParams(cell, -1, 1f))
            }
        }
        if (expanded) {
            val navigation = LinearLayout(context)
            fun button(text: String, key: Int) {
                navigation.addView(label(text).apply { setOnClickListener { handleKey(key) } }, LayoutParams(0, -1, 1f))
            }
            button("上一页", KeyEvent.KEYCODE_MINUS)
            button("下一页", KeyEvent.KEYCODE_EQUALS)
            words.addView(navigation, -1, dp(32))
        }
    }

    fun handleKey(key: Int): Boolean {
        if (!isShown || !composing) return false
        if (key == KeyEvent.KEYCODE_0) return special?.let { it.select(); true } ?: false
        if (items.isEmpty()) return false
        val delta = PhysicalKeyboard.pageDelta(key).compareTo(0)
        when {
            key in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_5 -> (start + key - KeyEvent.KEYCODE_1)
                .takeIf { it < (pages.getOrNull(page + 1) ?: items.size) }?.let { items[it].select() }
            key == KeyEvent.KEYCODE_SPACE -> items[start].select()
            key == KeyEvent.KEYCODE_ENTER || key == KeyEvent.KEYCODE_NUMPAD_ENTER -> items[current].select()
            delta != 0 -> {
                val target = pages.getOrNull((page + delta).coerceAtLeast(0)) ?: items.size
                if (target >= items.size) {
                    val loader = loadMore ?: return true
                    if (pending == null) {
                        pending = target
                        val frame = items
                        loader { if (items === frame) pending = null }
                    }
                    return true
                }
                pending = null
                current = target
                renderPage()
            }
            key == KeyEvent.KEYCODE_DPAD_UP || key == KeyEvent.KEYCODE_DPAD_DOWN -> {
                current = (current + if (key == KeyEvent.KEYCODE_DPAD_UP) -1 else 1).coerceIn(items.indices)
                renderPage()
            }
            else -> return false
        }
        return true
    }
}
