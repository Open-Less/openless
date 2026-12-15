package com.openless.app

import android.content.Context
import android.view.Gravity
import android.view.KeyEvent
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView

/** Desktop candidate pages use the same frame-bound actions as the input engine. */
internal class HardwareCandidateBar(context: Context, private val palette: ImePalette) : LinearLayout(context) {
    private fun dp(n: Int) = (resources.displayMetrics.density * n).toInt()
    private fun label(value: String) = TextView(context).apply {
        text = value
        textSize = 16f
        setSingleLine()
        gravity = Gravity.CENTER
        setTextColor(palette.text)
        setPadding(dp(7), 0, dp(7), 0)
    }
    private val spelling = label("").apply { gravity = Gravity.START or Gravity.CENTER_VERTICAL; textSize = 14f }
    private val words = LinearLayout(context)
    private val scroll = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        addView(words, LayoutParams(-2, -1))
    }
    private var items = emptyList<ImeTypingPanel.Candidate>()
    private var composition: Any? = null
    private var current = 0
    private var pending: Int? = null
    var onShowSoftKeyboard: (() -> Unit)? = null
    var loadMore: ((() -> Unit) -> Unit)? = null
    private val start get() = PhysicalKeyboard.pageStart(current)

    init {
        tag = "ime-hardware-candidates"
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        addView(spelling, -1, dp(24))
        val row = LinearLayout(context)
        row.addView(scroll, LayoutParams(0, -1, 1f))
        for ((symbol, key) in listOf("<" to KeyEvent.KEYCODE_MINUS, ">" to KeyEvent.KEYCODE_EQUALS)) {
            row.addView(label(symbol).apply {
                contentDescription = if (symbol == "<") "上一页" else "下一页"
                setOnClickListener { handleKey(key) }
            }, dp(40), -1)
        }
        row.addView(label("软键盘").apply {
            tag = "ime-show-soft-keyboard"
            contentDescription = "切回软键盘"
            setOnClickListener { onShowSoftKeyboard?.invoke() }
        }, -2, -1)
        addView(row, LayoutParams(-1, 0, 1f))
        visibility = GONE
    }

    fun submit(text: String, next: List<ImeTypingPanel.Candidate>, source: Any?) {
        if (composition != source || spelling.text.toString() != text) {
            current = 0
            pending = null
        }
        composition = source
        spelling.text = text
        items = next
        current = (pending?.takeIf { it in next.indices } ?: current).takeIf { it in next.indices } ?: 0
        pending = null
        if (visibility == VISIBLE) renderPage()
    }

    fun show(active: Boolean) {
        if (active == (visibility == VISIBLE)) return
        visibility = if (active) VISIBLE else GONE
        if (active) renderPage() else words.removeAllViews()
    }

    private fun renderPage() {
        words.removeAllViews()
        scroll.scrollTo(0, 0)
        for (index in start until minOf(items.size, start + PhysicalKeyboard.PAGE_SIZE)) {
            val item = items[index]
            val word = label("${index - start + 1} ${item.label}").apply {
                if (index == current) setTextColor(palette.accent)
                setOnClickListener { if (isShown && items.getOrNull(index) === item) item.select() }
            }
            words.addView(word, -2, -1)
            if (index == current && index != start) word.post {
                if (word.parent === words) scroll.scrollTo((word.right - scroll.width).coerceAtLeast(0), 0)
            }
        }
    }

    fun handleKey(key: Int): Boolean {
        if (!isShown || items.isEmpty()) return false
        val selection = PhysicalKeyboard.selection(key, current)
        val delta = PhysicalKeyboard.pageDelta(key)
        when {
            selection != null -> items.getOrNull(selection)?.select()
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
