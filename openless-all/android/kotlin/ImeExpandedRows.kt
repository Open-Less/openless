package com.openless.app

import kotlin.math.ceil

/**
 * Expanded candidate rows. Spans are 1, 2, 3 or [columns] cells, picked
 * from the measured single-line width so a label is shown in full
 * whenever any span can hold it: short labels (fits one cell, or at most
 * four grapheme clusters) occupy one cell; medium phrases occupy two
 * cells (half a row); a phrase wider than half a row but no wider than
 * three cells occupies three cells; only a label too wide for the whole
 * row starts a fresh row of its own and wraps onto as many lines as it
 * needs ([lines] from [build]'s wrappedLines), so no text is lost to an
 * ellipsis. An item never straddles a row boundary and never shrinks
 * below its measured need — it wraps to the next row instead. Cells
 * that fit their span on one line stay exactly one line tall. A
 * three-character label therefore never takes the whole row merely
 * because one cell is narrow or the font is large — that misjudgement
 * is what this grapheme guard prevents.
 */
internal class ImeExpandedRows private constructor(
    val count: Int,
    /** Cell column of every item; a full-row item starts at 0. */
    val column: IntArray,
    /** Row index of every item. */
    val row: IntArray,
    /** Cells the item occupies; 1, 2, 3, or [columns]. */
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
         * @param width natural single-line text width of the label (no
         *   padding); [measurePadding] is added internally before span
         *   comparison so the caller compares glyphs against the same
         *   inner width the view will actually have.
         * @param graphemes grapheme-cluster count of the label; labels with at
         *   most [ONE_CELL_MAX_GRAPHEMES] clusters always fit one cell.
         * @param wrappedLines exact line count when the label is laid out across
         *   [span] cells; consulted for full-row labels, which wrap.
         */
        fun build(
            count: Int,
            columns: Int,
            columnWidth: Int,
            fullWidth: Int,
            lineHeight: Int,
            width: (Int) -> Int,
            wrappedLines: (Int, Int) -> Int = { position, _ -> fullRowLines(position, width(position), fullWidth) },
            graphemes: (Int) -> Int = { position -> if (width(position) <= columnWidth) 1 else Int.MAX_VALUE },
            measurePadding: Int = 0,
        ): ImeExpandedRows {
            // For an even column count a two-cell span is exactly half a row.
            val halfSpan = if (columns >= 2) 2 else 1
            // A phrase wider than half a row but no wider than three cells
            // keeps three cells so it still reads in full instead of owning
            // (and ellipsizing inside) a whole row.
            val thirdSpan = if (columns >= 3) 3 else halfSpan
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
            fun closeCurrent(end: Int) {
                var h = lineHeight
                for (j in first until end) h = maxOf(h, lines[j] * lineHeight)
                close(end, h)
            }
            for (i in 0 until count) {
                // Span comparison uses the padded natural width against the
                // padded span outer width supplied by the caller (see the
                // kdoc): glyphs + padding must fit inside span * columnWidth.
                val natural = width(i) + measurePadding
                val clusters = graphemes(i)
                // Span by measured width, guarded by the cluster count: up to
                // four clusters always sit in one cell even if the cell is
                // narrower than the rendered text (the text then centres and
                // may slightly overhang, which still beats owning a whole row).
                val wanted = when {
                    columnWidth <= 0 -> 1
                    clusters <= ONE_CELL_MAX_GRAPHEMES -> 1
                    natural <= columnWidth -> 1
                    natural <= columnWidth * halfSpan -> halfSpan
                    natural <= columnWidth * thirdSpan -> thirdSpan
                    else -> columns
                }
                if (wanted == columns) {
                    if (col != 0) { closeCurrent(i); col = 0 }
                    first = i
                    row[i] = r; column[i] = 0; span[i] = columns
                    // A full-row label wraps instead of ellipsizing: its
                    // exact line count drives the row height so long text
                    // stays fully visible (and tappable) in the grid.
                    lines[i] = wrappedLines(i, columns).coerceAtLeast(1)
                    close(i + 1, lines[i] * lineHeight)
                    col = 0
                } else {
                    // A span that does not fit the remaining cells starts a new
                    // row instead of straddling the boundary (no odd gaps): the
                    // only wrap trigger is "the rest of the row cannot hold the
                    // span the label needs". Trailing empty cells of the closed
                    // row stay blank placeholders — no view is bound there, so
                    // they never respond to clicks.
                    if (col + wanted > columns) { closeCurrent(i); col = 0; first = i }
                    if (col == 0) first = i
                    row[i] = r; column[i] = col; span[i] = wanted
                    // Every span wraps to its measured line count at this
                    // span width. A label the width estimate thought fit
                    // (grapheme guard, font substitution, larger font
                    // scale) then grows the row and wraps instead of
                    // being ellipsized inside a one-line cell.
                    lines[i] = wrappedLines(i, wanted).coerceAtLeast(1)
                    col += wanted
                    if (col == columns) { closeCurrent(i + 1); col = 0 }
                }
            }
            // A trailing partial row closes at the tallest span inside it, so
            // a half-row candidate that wrapped to two lines keeps its height.
            if (col != 0) { closeCurrent(count); col = 0 }
            return ImeExpandedRows(count, column, row, span, lines,
                rowTop.toIntArray(), rowHeight.toIntArray(), rowFirst.toIntArray(), rowLast.toIntArray())
        }

        /** Up to this many perceived characters always fit a single cell. */
        const val ONE_CELL_MAX_GRAPHEMES = 4

        private fun fullRowLines(position: Int, natural: Int, fullWidth: Int): Int =
            if (fullWidth > 0) ceil(natural.toDouble() / fullWidth).toInt().coerceAtLeast(1) else 1
    }
}
