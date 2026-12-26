package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** Pinned occupied slots above a separate, scrollable tool catalogue. */
internal class ImeToolbarEditor(
    context: Context,
    private val palette: ImePalette,
    private val prefs: SharedPreferences,
    private val onClose: () -> Unit = {},
    private val onChanged: () -> Unit,
) : LinearLayout(context) {
    private var slots = ImeToolbarConfig.slots(prefs)
    private var selected: String? = null
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private fun round(color: Int, radius: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(radius).toFloat() }
    private fun text(value: String, size: Float = 12f) = TextView(context).apply {
        this.text = value; textSize = size; setTextColor(palette.text); gravity = Gravity.CENTER
    }
    init { clipChildren=false; clipToPadding=false; setPadding(0,dp(10),0,0); tag = "ime-toolbar-editor"; orientation = VERTICAL; isClickable = true; setBackgroundColor(palette.surface); render() }
    private fun toggle(id: String) {
        slots = ImeToolbarConfig.toggle(slots, id, id !in slots)
        selected = id
        render()
    }
    private fun confirm() {
        ImeToolbarConfig.saveSlots(prefs, slots)
        onChanged(); onClose()
    }
    private fun render() {
        val catalogueOffset = findViewWithTag<ScrollView>("ime-toolbar-catalog-scroll")?.scrollY ?: 0
        removeAllViews()
        val visible = slots.filterNotNull()
        if (selected !in visible) selected = visible.firstOrNull()
        val slotView = ImeToolbarSlots(context).apply { tag = "ime-toolbar-slots" }
        this.slots.forEachIndexed { index, id ->
            if (id == null) {
                slotView.addView(text("＋").apply {
                    tag = "ime-toolbar-empty-slot-$index"
                    contentDescription = "空槽，添加工具"
                    background = round(palette.key, 18)
                    setOnClickListener { this@ImeToolbarEditor.findViewWithTag<View>("ime-toolbar-catalog")?.requestFocus() }
                })
            } else slotView.addView(slot(id, id == selected) {
                selected = id; render()
            })
        }
        val top = object : FrameLayout(context) {
            init { clipChildren=false; clipToPadding=false }
            override fun onMeasure(w: Int, h: Int) {
                val scale = toolbarScale(w)
                slotView.sizeSlots(scale)
                for (index in 1..2) getChildAt(index).layoutParams.width = (240 * scale).toInt()
                super.onMeasure(w, h)
            }
        }
        top.addView(slotView, FrameLayout.LayoutParams(-1, -1))
        top.addView(text("取消", 14f).apply {
            tag = "ime-toolbar-editor-cancel"
            setOnClickListener { onClose() }
        }, FrameLayout.LayoutParams(0, -1, Gravity.LEFT))
        top.addView(text("确认", 14f).apply {
            tag = "ime-toolbar-editor-done"; setTextColor(palette.accent)
            setOnClickListener { confirm() }
        }, FrameLayout.LayoutParams(0, -1, Gravity.RIGHT))
        addView(top, LayoutParams(-1, dp(54)))
        addView(text("已添加 ${visible.size}/${ImeToolbarConfig.MAX_VISIBLE} · 新工具填入首个空槽，点 − 移除", 11f).apply { setTextColor(palette.secondaryText) }, LayoutParams(-1, dp(26)))
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL; tag = "ime-toolbar-catalog"
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        ImeToolbarConfig.order(prefs).chunked(4).forEach { group ->
            val row = LinearLayout(context)
            group.forEach { id ->
                val added = id in visible
                val full = !added && visible.size >= ImeToolbarConfig.MAX_VISIBLE
                row.addView(tile(id, added, full) {
                    if (added || visible.size < ImeToolbarConfig.MAX_VISIBLE) toggle(id)
                    else announceForAccessibility("工具栏已满，移除一项后可添加")
                }.apply {
                    // Full + unadded: truly disabled (no click can fire), dimmed; spoken reason lives in the tile label.
                    isEnabled = !full
                    alpha = if (full) .45f else 1f
                }, LayoutParams(0, dp(88), 1f))
            }
            repeat(4 - group.size) { row.addView(View(context), LayoutParams(0, dp(88), 1f)) }
            grid.addView(row)
        }
        addView(ScrollView(context).apply {
            tag = "ime-toolbar-catalog-scroll"; isFillViewport = true; overScrollMode = OVER_SCROLL_NEVER
            addView(grid, android.view.ViewGroup.LayoutParams(-1, -2))
            addOnLayoutChangeListener(object : View.OnLayoutChangeListener {
                override fun onLayoutChange(v: View, l: Int, t: Int, r: Int, b: Int, ol: Int, ot: Int, or: Int, ob: Int) {
                    v.removeOnLayoutChangeListener(this); scrollTo(0, catalogueOffset)
                }
            })
        }, LayoutParams(-1, 0, 1f).apply { setMargins(dp(12), 0, dp(12), dp(8)) })
    }
    private fun slot(id: String, active: Boolean, click: () -> Unit): View {
        val title = ImeToolbarConfig.labels.getValue(id)
        return FrameLayout(context).apply {
            tag = "ime-toolbar-slot-$id"; contentDescription = "$title，点按选择排序"; isFocusable = true
            val pill = FrameLayout(context).apply {
                isSelected = active
                setOnClickListener { click() }
            }
            pill.addView(object : TextView(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                override fun onDraw(canvas: Canvas) {
                    paint.color = currentTextColor
                    ImeIcons.toolbar(canvas, paint, id, width, height)
                }
            }.apply {
                text = ""
                gravity = Gravity.CENTER
                includeFontPadding = false
                setTextColor(if (active) palette.accent else palette.text)
                background = null
            }, FrameLayout.LayoutParams(-1, -1))
            addView(pill, FrameLayout.LayoutParams(-1, -1))
            clipChildren = false
            setOnClickListener { click() }
            addView(text("−", 12f).apply {
                tag = "ime-toolbar-delete-$id"; contentDescription = "移除$title"; setTextColor(android.graphics.Color.WHITE)
                background = round(palette.auxiliary, 10)
                setOnClickListener { toggle(id) }
            }, FrameLayout.LayoutParams(dp(16), dp(16), Gravity.TOP or Gravity.END).apply {
                topMargin = -dp(7); marginEnd = -dp(4)
            })
        }
    }
    private fun tile(id: String, active: Boolean, full: Boolean = false, click: () -> Unit): View {
        val title = ImeToolbarConfig.labels.getValue(id)
        return FrameLayout(context).apply {
            tag = "ime-toolbar-option-$id"
            contentDescription = title + when {
                active -> "，已添加，点按移除"
                full -> "，工具栏已满，移除一项后可添加"
                else -> "，点按添加"
            }
            isFocusable = true; setOnClickListener { click() }
            val column = LinearLayout(context).apply { orientation = VERTICAL; gravity = Gravity.CENTER; setPadding(dp(3), dp(5), dp(3), dp(3)) }
            column.addView(object : View(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
                override fun onDraw(canvas: Canvas) {
                    paint.color = palette.text
                    ImeIcons.toolbar(canvas, paint, id, width, height)
                }
            }, LayoutParams(dp(44), dp(44)))
            column.addView(text(title, 11f).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END }, LayoutParams(-1, dp(26)))
            addView(column, FrameLayout.LayoutParams(-1, -1))
            if (active) addView(text("✓").apply { setTextColor(palette.accent) }, FrameLayout.LayoutParams(dp(24), dp(24), Gravity.TOP or Gravity.END))
        }
    }
}
