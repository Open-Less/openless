package com.openless.app

import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.StateListDrawable
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.roundToInt

/** Fixed rails outside the virtualized candidate viewport. */
internal class ImeExpandedCandidates(
    private val viewport: ScrollView,
    private val palette: ImePalette,
    private val english: Boolean,
    private val enabledNow: () -> Boolean,
    private val collapse: () -> Unit,
    private val toggle: () -> Unit,
) : LinearLayout(viewport.context) {
    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()
    private val choices = LinearLayout(context).apply { orientation = VERTICAL }
    private val left = ScrollView(context).apply { addView(choices); visibility = GONE }
    private val right = LinearLayout(context).apply { orientation = VERTICAL; tag = "ime-expanded-actions" }
    private var source = ""
    private var selected: String? = null
    var delete: () -> Unit = {}
    var filter: (String, String?) -> Unit = { _, _ -> }
    private val mode by lazy { button("mode", "全字", "All", toggle) }

    private fun button(id: String, zh: String, en: String, action: () -> Unit) = TextView(context).apply {
        tag = "ime-expanded-$id"
        text = if (english) en else zh
        gravity = Gravity.CENTER
        textSize = 15f
        setTextColor(palette.text)
        isFocusable = true
        background = StateListDrawable().apply {
            for (state in listOf(android.R.attr.state_pressed, android.R.attr.state_focused, android.R.attr.state_selected))
                addState(intArrayOf(state), ColorDrawable(palette.key))
        }
        setOnClickListener { if (enabledNow()) action() }
    }

    init {
        visibility = GONE
        setBackgroundColor(palette.surface)
        addView(left, LayoutParams(dp(60), -1))
        addView(viewport, LayoutParams(0, -1, 1f))
        addView(right, LayoutParams(dp(52), -1))
    }

    fun buildActions() {
        fun page(direction: Int) = viewport.smoothScrollBy(0, direction * (viewport.height / dp(46)).coerceAtLeast(1) * dp(46))
        listOf(button("back", "返回", "Back", collapse), button("delete", "删除", "Del") { delete() }, mode,
            button("up", "上翻", "Up") { page(-1) }, button("down", "下翻", "Down") { page(1) })
            .forEach { right.addView(it, LayoutParams(-1, 0, 1f)) }
    }

    fun showMode(single: Boolean) {
        mode.text = if (english) { if (single) "Single" else "All" } else if (single) "单字" else "全字"
        mode.isSelected = single
    }

    fun bind(draft: String) {
        if (source == draft) return
        source = draft
        selected = null
        choices.removeAllViews()
        left.scrollTo(0, 0)
        val prefixes = ImePinyinRecall.boundaries(draft)
        left.visibility = if (prefixes.isEmpty()) GONE else VISIBLE
        for (prefix in prefixes) {
            val item = button("prefix-$prefix", prefix, prefix) {
                if (source == draft) {
                    selected = if (selected == prefix) null else prefix
                    for (i in 0 until choices.childCount) choices.getChildAt(i).isSelected = prefixes[i] == selected
                    filter(draft, selected)
                }
            }
            choices.addView(item, LayoutParams(-1, dp(46)))
        }
    }

    fun resetFilter() {
        if (selected != null) {
            selected = null
            for (i in 0 until choices.childCount) choices.getChildAt(i).isSelected = false
            filter(source, null)
        }
    }
}
