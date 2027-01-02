package com.openless.app

import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.StateListDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.ViewConfiguration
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
    private var railSpelling = ""
    private var selected: String? = null
    var delete: () -> Unit = {}
    var filter: (String, String?) -> Unit = { _, _ -> }
    private val mode by lazy { button("mode", "全部", "All", toggle).apply { visibility = GONE } }

    fun setModeAvailable(available: Boolean) {
        mode.visibility = if (available) VISIBLE else GONE
        if (!available) showMode(false)
    }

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
        // A rail tap advances one syllable; a press dragged past touch slop
        // (e.g. a horizontal swipe starting on the rail) must not advance
        // it on release, even if the pointer returns inside the button.
        // Slop expiry mirrors the candidate cells. cancelPendingInputEvents
        // alone does not stop a later UP click, so expiry is a real flag
        // the click path checks.
        var downX = 0f
        var downY = 0f
        var expired = false
        setOnTouchListener { view, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> { downX = event.x; downY = event.y; expired = false }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> expired = true
                MotionEvent.ACTION_MOVE -> if (event.pointerCount != 1 ||
                    ImeCandidateStrip.PressSlop.beyondSlop(downX, downY, event.x, event.y,
                        ViewConfiguration.get(view.context).scaledTouchSlop)) expired = true
                MotionEvent.ACTION_UP -> if (event.pointerCount != 1 ||
                    ImeCandidateStrip.PressSlop.beyondSlop(downX, downY, event.x, event.y,
                        ViewConfiguration.get(view.context).scaledTouchSlop)) expired = true
            }
            false
        }
        setOnClickListener { if (enabledNow() && !expired) action() }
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
        listOf(button("back", "返回", "Back", collapse), button("delete", "删除", "Del") {
            val path = selected
            if (path == null) delete() else selectPath(parentPath(path))
        }, mode,
            button("up", "上翻", "Up") { page(-1) }, button("down", "下翻", "Down") { page(1) })
            .forEach { right.addView(it, LayoutParams(-1, 0, 1f)) }
        // The owner may have enabled the mode before the first expansion.
    }

    fun showMode(single: Boolean) {
        if (mode.isSelected == single) return
        mode.text = if (english) { if (single) "Single" else "All" } else if (single) "单字" else "全部"
        mode.isSelected = single
    }

    fun bind(draft: String, spelling: String = draft) {
        if (source == draft && railSpelling == spelling) return
        source = draft
        railSpelling = spelling
        selected = null
        rebuildRail()
    }

    private fun parentPath(path: String) = path.substringBeforeLast('\'', "").ifEmpty { null }

    private fun selectPath(next: String?) {
        selected = next
        rebuildRail()
        filter(source, next)
    }

    private fun rebuildRail() {
        val draft = source
        val path = selected
        val spelling = railSpelling
        fun after(lock: String?) = if (lock == null) spelling else ImePinyinRecall.remainder(spelling, lock).orEmpty()
        val remaining = after(path)
        // At the end, offer replacements for the last lock, not extensions of it.
        val base = if (path != null && remaining.isEmpty()) parentPath(path) else path
        val prefixes = ImePinyinRecall.boundaries(remaining.ifEmpty { after(base) })
        choices.removeAllViews()
        left.scrollTo(0, 0)
        left.visibility = if (path == null && prefixes.isEmpty()) GONE else VISIBLE
        fun choose(next: String?) {
            if (source != draft || railSpelling != spelling || selected != path) return
            selectPath(next)
        }
        // Advance the spelling cursor independently of choosing a Han conversion.
        // The checked syllable undoes one step; no implicit editor write.
        if (path != null) {
            val last = path.substringAfterLast('\'')
            val undo = button("undo-prefix", last, last) {
                choose(parentPath(path))
            }
            undo.isSelected = true
            choices.addView(undo, LayoutParams(-1, dp(46)))
        }
        for (prefix in prefixes) {
            val next = if (base == null) prefix else "$base'$prefix"
            if (next == path) continue // Already shown as the checked undo button.
            val item = button("prefix-$prefix", prefix, prefix) {
                choose(next)
            }
            choices.addView(item, LayoutParams(-1, dp(46)))
        }
    }

    fun resetFilter() {
        if (selected != null) {
            selected = null
            rebuildRail()
            filter(source, null)
        }
    }
}
