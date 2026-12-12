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
    private var selected: String? = null
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private fun round(color: Int, radius: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(radius).toFloat() }
    private fun text(value: String, size: Float = 12f) = TextView(context).apply {
        this.text = value; textSize = size; setTextColor(palette.text); gravity = Gravity.CENTER
    }
    init { clipChildren=false; clipToPadding=false; setPadding(0,dp(10),0,0); tag = "ime-toolbar-editor"; orientation = VERTICAL; isClickable = true; setBackgroundColor(palette.surface); render() }
    private fun save(visible: List<String>) {
        val rest = ImeToolbarConfig.order(prefs).filterNot { it in visible }
        prefs.edit().putString("ime_toolbar_order", (visible + rest).joinToString(","))
            .putString("ime_toolbar_hidden", (ImeToolbarConfig.labels.keys - visible.toSet()).joinToString(",")).apply()
        onChanged(); render()
    }
    private fun render() {
        val catalogueOffset = findViewWithTag<ScrollView>("ime-toolbar-catalog-scroll")?.scrollY ?: 0
        removeAllViews()
        val visible = ImeToolbarConfig.visible(prefs)
        if (selected !in visible) selected = visible.firstOrNull()
        val slots = ImeToolbarSlots(context).apply { tag = "ime-toolbar-slots" }
        visible.forEach { id -> slots.addView(slot(id, id == selected) {
            selected = id; render()
        }) }
        repeat(ImeToolbarConfig.MAX_VISIBLE - visible.size) { index ->
            slots.addView(text("＋").apply {
                tag = "ime-toolbar-empty-slot-${visible.size + index}"
                contentDescription = "空槽，添加工具"
                background = round(palette.key, 18)
                setOnClickListener { findViewWithTag<View>("ime-toolbar-catalog")?.requestFocus() }
            })
        }
        val top = object : FrameLayout(context) {
            init { clipChildren=false; clipToPadding=false }
            override fun onMeasure(w: Int, h: Int) {
                val scale = MeasureSpec.getSize(w) / 1080f
                slots.sizeSlots(scale)
                val size = (90 * scale).toInt()
                (getChildAt(1).layoutParams as FrameLayout.LayoutParams).apply {
                    width = size; height = size; leftMargin = (68 * scale).toInt()
                }
                super.onMeasure(w, h)
            }
        }
        top.addView(slots, FrameLayout.LayoutParams(-1, -1))
        top.addView(text("✓", 25f).apply {
            tag = "ime-toolbar-editor-done"; contentDescription = "完成定制工具栏"
            setTextColor(android.graphics.Color.WHITE); background = round(palette.accent, 24)
            setOnClickListener { onClose() }
        }, FrameLayout.LayoutParams(0, 0, Gravity.LEFT or Gravity.CENTER_VERTICAL))
        addView(top, LayoutParams(-1, dp(54)))
        addView(text("已添加 ${visible.size}/${ImeToolbarConfig.MAX_VISIBLE} · 按添加顺序排列，点 − 移除", 11f).apply { setTextColor(palette.secondaryText) }, LayoutParams(-1, dp(26)))
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL; tag = "ime-toolbar-catalog"
            background = round(palette.key, 20); setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        ImeToolbarConfig.order(prefs).chunked(4).forEach { group ->
            val row = LinearLayout(context)
            group.forEach { id ->
                val added = id in visible
                row.addView(tile(id, added) {
                    if (added) { selected = id; save(visible.filterNot { it == id }) }
                    else if (visible.size < ImeToolbarConfig.MAX_VISIBLE) { selected = id; save(visible + id) }
                    else announceForAccessibility("工具栏已满，请先移除一项")
                }.apply {
                    isEnabled = added || visible.size < ImeToolbarConfig.MAX_VISIBLE
                    alpha = if (isEnabled) 1f else .45f
                }, LayoutParams(0, dp(88), 1f))
            }
            repeat(4 - group.size) { row.addView(View(context), LayoutParams(0, dp(88), 1f)) }
            grid.addView(row)
        }
        addView(ScrollView(context).apply {
            tag = "ime-toolbar-catalog-scroll"; isFillViewport = true; overScrollMode = OVER_SCROLL_NEVER
            background = round(palette.key, 20); clipToOutline = true; clipToPadding = true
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
                background = round(if (active) androidx.core.graphics.ColorUtils.blendARGB(palette.key, palette.accent, .16f) else palette.key, 24)
                setOnClickListener { click() }
            }
            pill.addView(object : View(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                override fun onDraw(canvas: Canvas) {
                    paint.color = if (active) palette.accent else palette.text
                    if (id == "voice") {
                        val scale = width / 256f
                        ImeIcons.microphone(canvas, paint, 42 * scale, height / 2f, 45 * scale)
                        paint.textSize = 37 * scale
                        paint.typeface = android.graphics.Typeface.DEFAULT_BOLD
                        canvas.drawText("语音输入", 77 * scale, height / 2f - (paint.ascent() + paint.descent()) / 2, paint)
                    } else ImeIcons.tool(canvas, paint, id, width / 2f, height / 2f, width * .58f)
                }
            }, FrameLayout.LayoutParams(-1, -1))
            addView(pill, FrameLayout.LayoutParams(-1, -1))
            clipChildren = false
            setOnClickListener { click() }
            addView(text("−", 12f).apply {
                tag = "ime-toolbar-delete-$id"; contentDescription = "移除$title"; setTextColor(android.graphics.Color.WHITE)
                background = round(palette.auxiliary, 10)
                setOnClickListener { save(ImeToolbarConfig.visible(prefs).filterNot { it == id }) }
            }, FrameLayout.LayoutParams(dp(16), dp(16), Gravity.TOP or Gravity.END).apply {
                topMargin = -dp(7); marginEnd = -dp(4)
            })
        }
    }
    private fun tile(id: String, active: Boolean, click: () -> Unit): View {
        val title = ImeToolbarConfig.labels.getValue(id)
        return FrameLayout(context).apply {
            tag = "ime-toolbar-option-$id"
            contentDescription = title + if (active) "，已添加，点按移除" else "，点按添加"
            isFocusable = true; setOnClickListener { click() }
            val column = LinearLayout(context).apply { orientation = VERTICAL; gravity = Gravity.CENTER; setPadding(dp(3), dp(5), dp(3), dp(3)) }
            column.addView(object : View(context) {
                private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
                init { background = round(if (active) androidx.core.graphics.ColorUtils.blendARGB(palette.key, palette.accent, .16f) else palette.surface, 24); importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
                override fun onDraw(canvas: Canvas) {
                    paint.color = if (active) palette.accent else palette.text
                    ImeIcons.tool(canvas, paint, id, width / 2f, height / 2f, dp(24).toFloat())
                }
            }, LayoutParams(dp(44), dp(44)))
            column.addView(text(title, 11f).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END }, LayoutParams(-1, dp(26)))
            addView(column, FrameLayout.LayoutParams(-1, -1))
            if (active) addView(text("✓").apply { setTextColor(palette.accent) }, FrameLayout.LayoutParams(dp(24), dp(24), Gravity.TOP or Gravity.END))
        }
    }
}
