package com.openless.app

import kotlin.math.ceil

/**
 * Expanded candidate rows. A label wider than one cell owns a whole row instead
 * of being elided; if the full row still cannot hold it the row wraps onto as
 * many lines as the text needs. Labels that fit stay in the fixed grid, so the
 * ordinary four-column layout is unchanged.
 */
internal class ImeExpandedRows private constructor(
    val count: Int,
    /** Cell column of every item; a full-row item starts at 0. */
    val column: IntArray,
    /** Row index of every item. */
    val row: IntArray,
    /** Cells the item occupies; 1 or [columns]. */
    val span: IntArray,
    /** Lines the item needs inside its span. */
    val lines: IntArray,
    val rowTop: IntArray,
    val rowHeight: IntArray,
    /** First item of every row (inclusive). */
    val rowFirst: IntArray,
    /** One past the last item of every row (exclusive). */
    val rowLast: IntArray,
) {
    val rowCount get() = rowHeight.size
    val height get() = if (rowHeight.isEmpty()) 0 else rowTop[rowTop.lastIndex] + rowHeight[rowHeight.lastIndex]

    /** Contiguous item range whose rows intersect `[top, bottom)`. */
    fun visible(top: Int, bottom: Int): IntRange {
        if (count <= 0 || rowCount == 0) return IntRange.EMPTY
        var lo = 0
        var hi = rowCount
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (rowTop[mid] + rowHeight[mid] <= top) lo = mid + 1 else hi = mid
        }
        if (lo >= rowCount) return IntRange.EMPTY
        var end = lo
        while (end < rowCount && rowTop[end] < bottom) end++
        if (end <= lo) return IntRange.EMPTY
        return rowFirst[lo]..(rowLast[end - 1] - 1)
    }

    companion object {
        /**
         * @param width natural single-line width of the label, including its padding.
         * @param wrappedLines exact line count when the label is laid out across a
         *   whole row; consulted only for labels too wide for one cell.
         */
        fun build(
            count: Int,
            columns: Int,
            columnWidth: Int,
            fullWidth: Int,
            lineHeight: Int,
            width: (Int) -> Int,
            wrappedLines: (Int) -> Int,
        ): ImeExpandedRows {
            require(columns > 0)
            require(lineHeight > 0)
            val column = IntArray(count)
            val row = IntArray(count)
            val span = IntArray(count)
            val lines = IntArray(count)
            val rowTop = ArrayList<Int>()
            val rowHeight = ArrayList<Int>()
            val rowFirst = ArrayList<Int>()
            val rowLast = ArrayList<Int>()
            var r = 0
            var col = 0
            var first = 0
            var y = 0
            fun close(end: Int, height: Int) {
                rowTop.add(y); rowHeight.add(height)
                rowFirst.add(first); rowLast.add(end)
                y += height; r++
            }
            for (i in 0 until count) {
                val natural = width(i)
                val wide = columnWidth > 0 && natural > columnWidth
                if (wide) {
                    if (col != 0) { close(i, lineHeight); col = 0 }
                    first = i
                    row[i] = r; column[i] = 0; span[i] = columns
                    val lineCount = if (fullWidth > 0) ceil(natural.toDouble() / fullWidth).toInt().coerceAtLeast(1)
                    else 1
                    lines[i] = maxOf(lineCount, wrappedLines(i).coerceAtLeast(1))
                    close(i + 1, lines[i] * lineHeight)
                    col = 0
                } else {
                    if (col == 0) first = i
                    row[i] = r; column[i] = col; span[i] = 1; lines[i] = 1
                    col++
                    if (col == columns) { close(i + 1, lineHeight); col = 0 }
                }
            }
            if (col != 0) close(count, lineHeight)
            return ImeExpandedRows(count, column, row, span, lines,
                rowTop.toIntArray(), rowHeight.toIntArray(), rowFirst.toIntArray(), rowLast.toIntArray())
        }
    }
}
