package com.openless.app

/**
 * Expanded candidate row geometry: measured horizontal widths on a fixed
 * single-line height.
 *
 * Rows normally use [lineHeight]. A cell wider than the available row is
 * placed alone and may wrap to [maxWrappedLines], with that row's measured
 * height included in all vertical geometry.
 *
 * The horizontal size is dynamic instead: width(i) (plus [measurePadding])
 * is compared against one base grid column ([columnWidth]). A short label
 * that fits one base cell occupies exactly one base cell (narrow grid, so
 * four short labels still fill a row). A label wider than one base cell
 * gets a proportionally wider cell equal to its measured width, and a
 * label wider than the whole row ([fullWidth]) owns the whole row. Items
 * pack left to right from [left]; an item that cannot fit the remaining
 * width of its row wraps to the next row instead of straddling the
 * boundary, and the trailing space of the row stays blank.
 *
 * [span] and [lines] remain for callers that reason in grid columns: span
 * is the number of whole grid columns the measured width covers and lines
 * is always 1 because nothing wraps.
 */
internal class ImeExpandedRows private constructor(
    val count: Int,
    /** Horizontal start (px) of every item inside its row. */
    val left: IntArray,
    /** Measured width (px) of every item; at least one column, at most [fullWidth]. */
    val width: IntArray,
    /** Row index of every item. */
    val row: IntArray,
    /** Whole grid columns covered by the measured width; 1..[columns]. */
    val span: IntArray,
    /** Measured wrapped line count for each item. */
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
         * @param columns grid columns used as the base narrow cell count.
         * @param columnWidth outer width of one base grid cell; the minimum
         *   width of every cell so short labels keep the familiar grid.
         * @param fullWidth total outer width of one row (the widest a cell
         *   can become). A label wider than this owns the whole row.
         * @param lineHeight minimum height of each row.
         * @param width natural single-line text width of the label (no
         *   padding); [measurePadding] is added internally before the width
         *   comparison so the cell is sized against the same inner width the
         *   view will actually have.
         * @param wrappedLines optional measurement for full-row labels. Values
         *   are capped by [maxWrappedLines].
         * @param graphemes ignored; kept for source compatibility. Span follows
         *   the measured width, not a character-count shortcut.
         */
        fun build(
            count: Int,
            columns: Int,
            columnWidth: Int,
            fullWidth: Int,
            lineHeight: Int,
            width: (Int) -> Int,
            wrappedLines: (Int, Int) -> Int = { _, _ -> 1 },
            @Suppress("UNUSED_PARAMETER") graphemes: (Int) -> Int = { 1 },
            measurePadding: Int = 0,
            maxWrappedLines: Int = 3,
        ): ImeExpandedRows {
            require(columns > 0)
            require(lineHeight > 0)
            val rowWidth = fullWidth.coerceAtLeast(1)
            val minCell = columnWidth.coerceIn(1, rowWidth)
            val left = IntArray(count)
            val cellWidth = IntArray(count)
            val row = IntArray(count)
            val span = IntArray(count)
            val lines = IntArray(count)
            val rowTop = ArrayList<Int>()
            val rowHeight = ArrayList<Int>()
            val rowFirst = ArrayList<Int>()
            val rowLast = ArrayList<Int>()
            var r = 0
            var activeHeight = lineHeight
            var first = 0
            var x = 0
            var y = 0
            fun close(end: Int) {
                rowTop.add(y); rowHeight.add(activeHeight)
                rowFirst.add(first); rowLast.add(end)
                y += activeHeight; r++
                activeHeight = lineHeight
            }
            for (i in 0 until count) {
                val needed = width(i) + measurePadding
                val overwide = needed > rowWidth
                val wantedSpan = if (overwide) columns
                else ((needed + minCell - 1) / minCell).coerceIn(1, columns)
                val wanted = wantedSpan * minCell
                if (x > 0 && x + wanted > rowWidth) { close(i); first = i; x = 0 }
                val w = wanted.coerceAtMost(rowWidth - x)
                row[i] = r; left[i] = x; cellWidth[i] = w
                lines[i] = if (overwide) wrappedLines(i, w - measurePadding)
                    .coerceIn(1, maxWrappedLines.coerceAtLeast(1)) else 1
                if (lines[i] > 1) activeHeight = lineHeight * lines[i]
                span[i] = (w / minCell).coerceIn(1, columns)
                x += w
                if (overwide || x >= rowWidth) { close(i + 1); first = i + 1; x = 0 }
            }
            if (x > 0) close(count)
            return ImeExpandedRows(count, left, cellWidth, row, span, lines,
                rowTop.toIntArray(), rowHeight.toIntArray(), rowFirst.toIntArray(), rowLast.toIntArray())
        }
    }
}
