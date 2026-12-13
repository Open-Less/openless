package com.openless.app

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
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
        val grid = object : GridLayout(context) {
            override fun onMeasure(widthSpec: Int, heightSpec: Int) {
                val w = View.MeasureSpec.getSize(widthSpec)
                val h = if (View.MeasureSpec.getMode(heightSpec) == View.MeasureSpec.EXACTLY) View.MeasureSpec.getSize(heightSpec) else 0
                val side = minOf(dp(IME_TILE_DP), (w - dp(20)) / 4 - dp(8)).coerceAtLeast(1)
                val pitch = side + 2 * dp(4)
                val x = ((w - pitch * 3) / 2).coerceAtLeast(0)
                val y = ((h - pitch * 2) / 2).coerceAtLeast(dp(4))
                setPadding(x, y, x, y)
                for (index in 0 until childCount) {
                    val params = getChildAt(index).layoutParams
                    params.width = side; params.height = side
                }
                super.onMeasure(widthSpec, heightSpec)
            }
        }.apply {
            columnCount = 3; rowCount = 2
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        ImeKeyboardChoices.all.forEachIndexed { index, choice ->
            val active = choice.id == (if (selected == "english") "pinyin26" else selected)
            val card = TextView(context).apply {
                tag = "ime-keyboard-choice-${choice.id}"
                text = choice.label; textSize = 13f; gravity = Gravity.CENTER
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
                setMargins(dp(4), dp(4), dp(4), dp(4))
            })
        }
        addView(grid, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }
}
