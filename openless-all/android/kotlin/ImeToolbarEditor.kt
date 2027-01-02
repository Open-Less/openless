package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/** Pinned occupied slots above a separate, paged tool catalogue. */
internal class ImeToolbarEditor(
    context: Context,
    private val palette: ImePalette,
    private val prefs: SharedPreferences,
    private val onClose: () -> Unit = {},
    private val onChanged: () -> Unit,
) : LinearLayout(context) {
    private var slots = ImeToolbarConfig.slots(prefs)
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private fun round(color: Int, radius: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(radius).toFloat() }
    private fun text(value: String, size: Float = 12f) = TextView(context).apply {
        this.text = value; textSize = size; setTextColor(palette.text); gravity = Gravity.CENTER
    }
    init { clipChildren=false; clipToPadding=false; tag = "ime-toolbar-editor"; orientation = VERTICAL; isClickable = true; setBackgroundColor(palette.surface); render() }
    private fun toggle(id: String) {
        slots = ImeToolbarConfig.toggle(slots, id, id !in slots)
        render()
    }
    private fun confirm() {
        ImeToolbarConfig.saveSlots(prefs, slots)
        onChanged(); onClose()
    }
    private var page = 0
    private fun render() {
        removeAllViews()
        val slotView = ImeToolbarSlots(context).apply { tag = "ime-toolbar-slots" }
        slots.forEachIndexed { index, id ->
            slotView.addView(if (id == null) text("＋", 16f).apply {
                tag = "ime-toolbar-empty-slot-$index"
                contentDescription = "空槽，请点下方图标添加工具"
                background = round(palette.auxiliary, 8)
            } else slot(id))
        }
        val top = object : FrameLayout(context) {
            override fun onMeasure(w: Int, h: Int) {
                slotView.sizeSlots(toolbarScale(w))
                for (i in 1..2) getChildAt(i).layoutParams.width = MeasureSpec.getSize(w) / 6
                super.onMeasure(w, h)
            }
        }
        top.addView(slotView, FrameLayout.LayoutParams(-1, -1))
        top.addView(arrow(false), FrameLayout.LayoutParams(0, -1, Gravity.LEFT))
        top.addView(arrow(true), FrameLayout.LayoutParams(0, -1, Gravity.RIGHT))
        addView(top, LayoutParams(-1, dp(50)))
        val hint = text("点击图标可自定义工具栏").apply {
            setTextColor(palette.secondaryText)
            accessibilityLiveRegion = ACCESSIBILITY_LIVE_REGION_POLITE
        }
        addView(hint, LayoutParams(-1, dp(24)))
        val pages = ImeToolbarConfig.order(prefs).chunked(8)
        val dots = LinearLayout(context).apply { gravity = Gravity.CENTER }
        val grid = object : android.widget.ViewFlipper(context) {
            private var start = 0f
            private val slop = android.view.ViewConfiguration.get(context).scaledTouchSlop
            override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
                if (event.actionMasked == MotionEvent.ACTION_DOWN) start = event.x
                return event.actionMasked == MotionEvent.ACTION_MOVE && kotlin.math.abs(event.x - start) > slop
            }
            override fun onTouchEvent(event: MotionEvent): Boolean {
                if (event.actionMasked == MotionEvent.ACTION_UP && kotlin.math.abs(event.x - start) > maxOf(slop, width / 10)) {
                    selectPage(page + if (event.x < start) 1 else -1)
                }
                return true
            }
            fun selectPage(index: Int) {
                page = index.coerceIn(0, pages.lastIndex)
                displayedChild = page
                for (i in pages.indices) dots.getChildAt(i).apply {
                    isSelected = i == page
                    background = round(if (isSelected) palette.accent else palette.auxiliary, 3)
                    layoutParams = layoutParams.apply { width = dp(if (isSelected) 12 else 6) }
                }
            }
        }
        grid.tag = "ime-toolbar-catalog"
        pages.forEachIndexed { index, ids ->
            val sheet = LinearLayout(context).apply { orientation = VERTICAL }
            repeat(2) { rowIndex ->
                val row = LinearLayout(context)
                repeat(4) { col ->
                    val id = ids.getOrNull(rowIndex * 4 + col)
                    val cell = FrameLayout(context)
                    if (id != null) {
                        val full = id !in slots && null !in slots
                        cell.addView(tile(id, id in slots, full) {
                            if (full) hint.text = "工具栏已满，请先移除一项" else toggle(id)
                        }, FrameLayout.LayoutParams(dp(62), dp(62), Gravity.CENTER))
                    }
                    row.addView(cell, LayoutParams(0, -1, 1f))
                }
                sheet.addView(row, LayoutParams(-1, 0, 1f))
            }
            grid.addView(sheet)
            dots.addView(View(context).apply {
                contentDescription = "第${index + 1}页"
                setOnClickListener { grid.selectPage(index) }
            }, LayoutParams(dp(6), dp(6)).apply { setMargins(dp(3), 0, dp(3), 0) })
        }
        grid.selectPage(page)
        addView(grid, LayoutParams(-1, 0, 1f).apply { setMargins(dp(20), 0, dp(20), 0) })
        addView(dots, LayoutParams(-1, dp(30)))
    }
    private fun arrow(done: Boolean) = object : View(context) {
        private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = if (done) palette.secondaryText else palette.text
            strokeWidth = resources.displayMetrics.density * 1.3f
            strokeCap = Paint.Cap.ROUND
        }
        init {
            tag = if (done) "ime-toolbar-editor-done" else "ime-toolbar-editor-cancel"
            contentDescription = if (done) "确认" else "取消"
            setOnClickListener { if (done) confirm() else onClose() }
        }
        override fun onDraw(canvas: Canvas) {
            val x = width / 2f; val y = height / 2f
            val dy = dp(3) * if (done) 1 else -1
            canvas.drawLine(x - dp(7), y - dy, x, y + dy, ink)
            canvas.drawLine(x, y + dy, x + dp(7), y - dy, ink)
            if (done) canvas.drawLine(0f, y - dp(11), 0f, y + dp(11), ink)
        }
    }
    private fun icon(id: String, color: Int) = object : View(context) {
        private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color }
        override fun onDraw(canvas: Canvas) { ImeIcons.toolbar(canvas, ink, id, width, height) }
    }
    private fun slot(id: String) = FrameLayout(context).apply {
        val title = ImeToolbarConfig.labels.getValue(id)
        tag = "ime-toolbar-slot-$id"; contentDescription = "移除$title"
        background = round(palette.auxiliary, 8)
        clipChildren = false
        setOnClickListener { toggle(id) }
        addView(icon(id, palette.text), FrameLayout.LayoutParams(-1, -1))
        addView(text("−", 11f).apply {
            tag = "ime-toolbar-delete-$id"; includeFontPadding = false
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            setTextColor(android.graphics.Color.WHITE)
            background = round(palette.error, 7)
            setOnClickListener { toggle(id) }
        }, FrameLayout.LayoutParams(dp(13), dp(13), Gravity.TOP or Gravity.END).apply {
            topMargin = -dp(4); marginEnd = -dp(4)
        })
    }
    private fun tile(id: String, active: Boolean, full: Boolean, click: () -> Unit) =
        LinearLayout(context).apply {
            val title = ImeToolbarConfig.labels.getValue(id)
            tag = "ime-toolbar-option-$id"
            contentDescription = title + when {
                active -> "，已添加，点按移除"
                full -> "，工具栏已满，移除一项后可添加"
                else -> "，点按添加"
            }
            orientation = VERTICAL; gravity = Gravity.CENTER
            isFocusable = true; isSelected = active
            background = round(palette.key, 12)
            setOnClickListener { click() }
            addView(icon(id, if (active) palette.accent else palette.text), LayoutParams(-1, 0, 2f))
            addView(text(title).apply {
                setTextColor(if (active) palette.accent else palette.secondaryText)
                isSingleLine = true; includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(8, 12, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
            }, LayoutParams(-1, 0, 1f))
            setPadding(dp(2), 0, dp(2), dp(4))
        }
}
