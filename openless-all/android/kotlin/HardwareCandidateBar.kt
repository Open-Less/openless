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
import android.widget.HorizontalScrollView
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
        gravity = Gravity.CENTER
        setTextColor(0xff212327.toInt())
        setPadding(dp(6), 0, dp(6), 0)
    }
    private fun label(value: String) = TextView(context).apply { style(value) }
    private val tools = LinearLayout(context)
    private val language = label("拼")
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
    private val words = LinearLayout(context)
    private val scroll = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        addView(words, LayoutParams(-2, -1))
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
    private val start get() = current / numbers.length * numbers.length
    val composing get() = spelling.text.isNotEmpty()
    val widthDp get() = if (composing) 320 else 168
    val heightDp get() = if (composing) 72 else 40
    fun setLanguage(pinyin: Boolean) { language.text = if (pinyin) "拼" else "英" }

    init {
        tag = "ime-hardware-candidates"
        orientation = VERTICAL
        tools.background = rounded(0xffeff0f2.toInt(), 20)
        fun tool(view: TextView, description: String, action: () -> Unit) {
            view.contentDescription = description
            view.setOnClickListener { action() }
            tools.addView(view, LayoutParams(0, -1, 1f))
        }
        tool(label("⌨️").apply { tag = "ime-show-soft-keyboard" }, "切回软键盘") { onShowSoftKeyboard?.invoke() }
        tool(language, "拼英切换") { onLanguage?.invoke() }
        tool(label("🎙️"), "语音") { onVoice?.invoke() }
        tool(label("😊"), "表情") { onEmoji?.invoke() }
        addView(tools, -1, -1)
        header.addView(spelling, -2, -1)
        header.addView(android.widget.Space(context), LayoutParams(0, -1, 1f))
        header.addView(smart, -2, -1)
        addView(header, -1, dp(28))
        row.background = rounded(Color.WHITE, 12, true)
        row.setPadding(dp(4), dp(4), dp(4), dp(4))
        row.addView(scroll, LayoutParams(0, -1, 1f))
        row.addView(label("∨").apply {
            contentDescription = "下一页"
            setOnClickListener { handleKey(KeyEvent.KEYCODE_EQUALS) }
        }, dp(34), -1)
        addView(row, LayoutParams(-1, 0, 1f).apply { topMargin = dp(3) })
        visibility = GONE
    }

    private var downX = 0f
    private var downY = 0f
    private var dragging = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            dragging = false
            downX = event.rawX
            downY = event.rawY
        }
        if (!composing && event.actionMasked == MotionEvent.ACTION_MOVE) {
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

    private fun renderPage() {
        tools.visibility = if (composing) GONE else VISIBLE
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
        scroll.scrollTo(0, 0)
        for (index in start until minOf(items.size, start + numbers.length)) {
            val item = items[index]
            val word = label("${item.label}${numbers[index - start]}").apply {
                if (index == current) background = rounded(0xffeff0f2.toInt(), 8)
                setOnClickListener { if (isShown && items.getOrNull(index) === item) item.select() }
            }
            words.addView(word, -2, -1)
            if (index == current && index != start) word.post {
                if (word.parent === words) scroll.scrollTo((word.right - scroll.width).coerceAtLeast(0), 0)
            }
        }
    }

    fun handleKey(key: Int): Boolean {
        if (!isShown || !composing) return false
        if (key == KeyEvent.KEYCODE_0) return special?.let { it.select(); true } ?: false
        if (items.isEmpty()) return false
        val delta = PhysicalKeyboard.pageDelta(key).compareTo(0) * numbers.length
        when {
            key in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_5 -> items.getOrNull(start + key - KeyEvent.KEYCODE_1)?.select()
            key == KeyEvent.KEYCODE_SPACE -> items[start].select()
            key == KeyEvent.KEYCODE_ENTER || key == KeyEvent.KEYCODE_NUMPAD_ENTER -> items[current].select()
            delta != 0 -> {
                val target = (start + delta).coerceAtLeast(0)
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
