package com.openless.app

import android.content.Context
import android.view.View
import android.view.ViewGroup

/**
 * Five equal columns by four equal rows with a merged cell supported through
 * [rowSpan]. Used by the T9 and stroke key surfaces so the bottom row, side
 * rails and the merged Enter stay pixel-aligned.
 */
internal class ImeFiveColumnBoard(
    context: Context,
    // Optional per-column weights (relative widths); null/short/non-positive
    // entries fall back to equal columns so existing boards are unchanged.
    private val columnWeights: FloatArray? = null,
    // Thumb-split row insets by row: row 1 (second grid row) outer half-key
    // inset, mirrored from the 26-key split (isSplitInsetRow). Null keeps
    // every slot flush, so normal T9 and stroke boards are unchanged.
    private val splitInsetRows: BooleanArray? = null
) : ViewGroup(context) {
    private data class Slot(val view: View, val col: Int, val row: Int, val rowSpan: Int = 1)
    private val slots = mutableListOf<Slot>()

    private fun columnWeight(col: Int): Float {
        val w = columnWeights?.getOrNull(col) ?: return 1f
        return if (w > 0f && w.isFinite()) w else 1f
    }

    private fun columnLeft(col: Int, totalWidth: Float): Float {
        val total = (0 until 5).sumOf { columnWeight(it).toDouble() }.toFloat()
        if (total <= 0f) return col * totalWidth / 5f
        var left = 0f
        for (i in 0 until col) left += totalWidth * columnWeight(i) / total
        return left
    }

    private fun columnWidth(col: Int, totalWidth: Float): Float {
        val total = (0 until 5).sumOf { columnWeight(it).toDouble() }.toFloat()
        if (total <= 0f) return totalWidth / 5f
        return totalWidth * columnWeight(col) / total
    }

    init { tag = "ime-five-column-board" }

    fun addSlot(view: View, col: Int, row: Int, rowSpan: Int = 1) {
        slots.add(Slot(view, col, row, rowSpan))
        addView(view, ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }

    override fun generateDefaultLayoutParams(): ViewGroup.LayoutParams =
        ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)

    private fun gapPx(): Float = maxOf(3f * resources.displayMetrics.density, width / 150f)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val h = MeasureSpec.getSize(heightMeasureSpec)
        val gap = maxOf(3f * resources.displayMetrics.density, w / 150f)
        val unitH = h / 4f
        slots.forEach { slot ->
            val insetW = slotInsetWidth(slot, w.toFloat())
            val cw = (columnWidth(slot.col, w.toFloat()) - insetW - gap).toInt().coerceAtLeast(1)
            val ch = (unitH * slot.rowSpan - gap).toInt().coerceAtLeast(1)
            slot.view.measure(
                MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(ch, MeasureSpec.EXACTLY),
            )
        }
        setMeasuredDimension(w, h)
    }

    /** Outer half-key inset shrinks a slot on the outer edge only. */
    private fun slotInsetWidth(slot: Slot, totalWidth: Float): Float {
        if (splitInsetRows?.getOrElse(slot.row) { false } != true) return 0f
        val colW = columnWidth(slot.col, totalWidth)
        // Row-1 (second row) keys in cols 0/4 are side rails; cols 1/3 are
        // the outer keys of each thumb half in split T9 (cols 2 is the
        // seam column and stays flush, mirroring the 26-key split seam).
        return if (slot.col == 0 || slot.col == 4 || slot.col == 1 || slot.col == 3) colW * 0.25f else 0f
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val gap = gapPx()
        val unitH = height / 4f
        slots.forEach { slot ->
            val colLeft = columnLeft(slot.col, width.toFloat())
            val colRight = colLeft + columnWidth(slot.col, width.toFloat())
            val insetW = slotInsetWidth(slot, width.toFloat())
            val left = (colLeft + gap / 2f + if (slot.col == 0 || slot.col == 1) insetW else 0f).toInt()
            val right = (colRight - gap / 2f - if (slot.col == 4 || slot.col == 3) insetW else 0f).toInt().coerceAtLeast(left + 1)
            val top = (slot.row * unitH + gap / 2f).toInt()
            val bottom = ((slot.row + slot.rowSpan) * unitH - gap / 2f).toInt().coerceAtLeast(top + 1)
            slot.view.layout(left, top, right, bottom)
        }
    }
}

/** Split/thumb layout: duplicate G and V at the centre seam and split Space left/right. */
internal fun splitThumbLayout(rows: List<List<ImeKeySpec>>): List<List<ImeKeySpec>> = rows.map { row ->
    val gIndex = row.indexOfFirst { it.id == "letters_r2_c5" }
    val vIndex = row.indexOfFirst { it.id == "letters_r3_c4" }
    val spaceIndex = row.indexOfFirst { it.id == "space" && it.action == ImeKeyAction.Space }
    when {
        gIndex >= 0 -> row.take(gIndex + 1) + row[gIndex].copy(id = "letters_r2_g_right") + row.drop(gIndex + 1)
        vIndex >= 0 -> {
            val shiftIndex = row.indexOfFirst { it.id == "shift" || it.id == "syllable_separator" }
            val adjusted = row.mapIndexed { index, spec ->
                when {
                    index == shiftIndex -> spec.copy(weight = 1f)
                    spec.action == ImeKeyAction.Backspace -> spec.copy(weight = 1f)
                    else -> spec
                }
            }
            adjusted.take(vIndex + 1) + adjusted[vIndex].copy(id = "letters_r3_v_right") + adjusted.drop(vIndex + 1)
        }
        spaceIndex >= 0 -> row.take(spaceIndex + 1) + row[spaceIndex].copy(id = "space_right") + row.drop(spaceIndex + 1)
        else -> row
    }
}
