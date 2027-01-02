package com.openless.app.mainui.components

import android.content.Context
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import kotlin.math.abs
import kotlin.math.roundToInt

/** Three logical pages with leading/trailing duplicates. Only idle seam positions are rebased. */
internal class NativeLoopingHeroPager(context: Context, private val pageChanged: (Int) -> Unit,
    factory: (Int) -> View
) : HorizontalScrollView(context) {
    private val pages = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL; isBaselineAligned = false }
    private var pageWidth = 0
    private var step = 1
    private var pendingPosition = true
    private var rebasing = false
    private var dragging = false
    var logicalPage = 0
        private set
    private val logical = listOf(2, 0, 1, 2, 0)
    private val settle = Runnable { settlePosition() }
    init {
        isHorizontalScrollBarEnabled = false
        overScrollMode = OVER_SCROLL_NEVER
        isSaveEnabled = false // Physical duplicate indices must never become persisted logical state.
        logical.forEachIndexed { physical, index ->
            pages.addView(factory(index).apply {
                if (physical == 0 || physical == 4) importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            }, LinearLayout.LayoutParams(context.dp(288), -1).apply { if (physical < 4) marginEnd = context.dp(12) })
        }
        addView(pages, android.widget.FrameLayout.LayoutParams(-2, -2))
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = View.MeasureSpec.getSize(widthMeasureSpec)
        if (w > 0 && w != pageWidth) {
            pageWidth = w; step = w + context.dp(12); pendingPosition = true
            removeCallbacks(settle)
            for (i in 0 until pages.childCount) pages.getChildAt(i).layoutParams =
                (pages.getChildAt(i).layoutParams as LinearLayout.LayoutParams).apply { width = w }
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        super.onLayout(changed, l, t, r, b)
        if (pendingPosition && pageWidth > 0) {
            pendingPosition = false
            rebase(logicalPage + 1)
        }
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) { dragging = true; removeCallbacks(settle) }
        val result = super.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            dragging = false; removeCallbacks(settle); postDelayed(settle, 90)
        }
        return result
    }
    override fun onScrollChanged(l: Int, t: Int, oldl: Int, oldt: Int) {
        super.onScrollChanged(l, t, oldl, oldt)
        if (rebasing || pendingPosition) return
        val index = (l.toFloat() / step).roundToInt().coerceIn(0, 4)
        logicalPage = logical[index]; pageChanged(logicalPage)
        if (!dragging) { removeCallbacks(settle); postDelayed(settle, 90) }
    }
    private fun rebase(physical: Int) {
        rebasing = true
        scrollTo(physical * step, 0)
        logicalPage = logical[physical]
        rebasing = false
        pageChanged(logicalPage)
    }
    private fun settlePosition() {
        if (dragging || pendingPosition || pageWidth <= 0) return
        val page = (scrollX.toFloat() / step).roundToInt().coerceIn(0, 4)
        val target = page * step
        if (abs(scrollX - target) > 1) {
            if (nativeMotionEnabled()) smoothScrollTo(target, 0) else scrollTo(target, 0)
            removeCallbacks(settle); postDelayed(settle, 90)
        } else if (page == 0 || page == 4) rebase(if (page == 0) 3 else 1)
    }
    fun showPage(logicalIndex: Int) {
        require(logicalIndex in 0..2)
        if (pendingPosition || pageWidth <= 0) { logicalPage = logicalIndex; return }
        val target = logical.indices.filter { logical[it] == logicalIndex }.minBy { abs(it * step - scrollX) }
        if (nativeMotionEnabled()) smoothScrollTo(target * step, 0) else scrollTo(target * step, 0)
        removeCallbacks(settle); postDelayed(settle, 90)
    }
    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD)
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD)
    }
    override fun performAccessibilityAction(action: Int, arguments: android.os.Bundle?): Boolean = when (action) {
        AccessibilityNodeInfo.ACTION_SCROLL_FORWARD -> { showPage((logicalPage + 1) % 3); true }
        AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD -> { showPage((logicalPage + 2) % 3); true }
        else -> super.performAccessibilityAction(action, arguments)
    }
    override fun onDetachedFromWindow() { removeCallbacks(settle); dragging = false; super.onDetachedFromWindow() }
}

/** Visible marks use geometry, not Button font padding/minWidth. Entire strip remains accessible. */
internal class NativeHeroIndicators(context: Context, private val theme: MainUiTheme, private val select: (Int) -> Unit) : View(context) {
    var selectedPage = 0
        set(value) { field = value; contentDescription = "${value + 1} / 3"; invalidate() }
    private val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
    init { isClickable = true; isFocusable = true; contentDescription = "1 / 3"; setOnClickListener { select((selectedPage + 1) % 3) } }
    override fun onDraw(canvas: android.graphics.Canvas) {
        for (index in 0..2) {
            paint.color = theme.text; paint.alpha = if (index == selectedPage) 255 else 80
            canvas.drawCircle(width / 2f + (index - 1) * context.dp(12f), height / 2f, context.dp(if (index == selectedPage) 3.5f else 3f), paint)
        }
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_UP) {
            isPressed = false
            select(((event.x - width / 2f) / context.dp(12f)).roundToInt().plus(1).coerceIn(0, 2))
            return true
        }
        return super.onTouchEvent(event)
    }
}
