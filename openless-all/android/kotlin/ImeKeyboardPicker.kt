package com.openless.app

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.GridLayout
import android.widget.ScrollView
import android.widget.TextView

/** The keyboard picker contains modes only, never settings or system navigation. */
internal object ImeKeyboardChoices {
    data class Choice(val id: String, val label: String)
    val all = listOf(
        Choice("pinyin9", "拼音九键"), Choice("pinyin26", "拼音二十六键"),
        Choice("handwriting", "手写"),
        Choice("wubi", "五笔键盘"), Choice("double", "双拼键盘"),
        Choice("stroke", "笔画键盘"),
    )
}

internal class ImeKeyboardPicker(
    context: Context,
    palette: ImePalette,
    selected: String,
    onSelect: (String) -> Unit,
) : ScrollView(context) {
    init {
        tag = "ime-keyboard-picker"
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        isFillViewport = true
        isVerticalScrollBarEnabled = false
        overScrollMode = OVER_SCROLL_NEVER
        // A single square pitch for every cell is the only geometry this grid owns:
        // both rows and all three columns then share identical cell sizes and gaps,
        // so no card can sit lower or narrower than its neighbours.
        val margin = dp(4)
        val grid = object : GridLayout(context) {
            override fun onMeasure(widthSpec: Int, heightSpec: Int) {
                val w = View.MeasureSpec.getSize(widthSpec)
                val h = if (View.MeasureSpec.getMode(heightSpec) == View.MeasureSpec.EXACTLY) View.MeasureSpec.getSize(heightSpec) else 0
                val byWidth = (w - 2 * margin) / 3 - 2 * margin
                val byHeight = if (h > 0) (h - 2 * margin) / 2 - 2 * margin else Int.MAX_VALUE
                val side = minOf(dp(IME_TILE_DP), byWidth, byHeight).coerceAtLeast(1)
                val pitch = side + 2 * margin
                val x = ((w - pitch * 3) / 2).coerceAtLeast(0)
                val y = ((h - pitch * 2) / 2).coerceAtLeast(margin)
                setPadding(x, y, x, y)
                for (index in 0 until childCount) {
                    val params = getChildAt(index).layoutParams
                    params.width = side; params.height = side
                }
                super.onMeasure(widthSpec, heightSpec)
            }
        }.apply {
            columnCount = 3; rowCount = 2
            alignmentMode = GridLayout.ALIGN_BOUNDS
            useDefaultMargins = false
            clipToPadding = false
            setPadding(margin, margin, margin, margin)
        }
        ImeKeyboardChoices.all.forEachIndexed { index, choice ->
            val active = choice.id == (if (selected == "english") "pinyin26" else selected)
            val card = TextView(context).apply {
                tag = "ime-keyboard-choice-${choice.id}"
                text = choice.label; gravity = Gravity.CENTER
                // Every label stays on one identical centre line. Auto-size keeps the
                // longest label (拼音二十六键) inside the same square as the shortest,
                // instead of wrapping to a second line that shifts its baseline.
                isSingleLine = true; maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                includeFontPadding = false
                minimumHeight = 0; minHeight = 0
                setAutoSizeTextTypeUniformWithConfiguration(9, 13, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(3), dp(3), dp(3), dp(3))
                setTextColor(if (active) palette.accent else palette.text)
                setTypeface(typeface, if (active) Typeface.BOLD else Typeface.NORMAL)
                isSelected = active; isClickable = true; isFocusable = true
                contentDescription = "${choice.label}，${if (active) "已选中" else "点击切换"}"
                background = GradientDrawable().apply {
                    cornerRadius = dp(12).toFloat()
                    setColor(if (active) (palette.accent and 0x00ffffff) or 0x18000000 else palette.key)
                    setStroke(dp(if (active) 2 else 1), if (active) palette.accent else palette.secondaryText and 0x33ffffff)
                }
                setOnClickListener { onSelect(choice.id) }
            }
            grid.addView(card, GridLayout.LayoutParams(GridLayout.spec(index / 3), GridLayout.spec(index % 3)).apply {
                setMargins(margin, margin, margin, margin)
            })
        }
        addView(grid, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }
}
