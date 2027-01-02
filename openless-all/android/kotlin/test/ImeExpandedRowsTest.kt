package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeExpandedRowsTest {
    private fun rows(count: Int, widths: IntArray = IntArray(count) { 40 }) =
        ImeExpandedRows.build(count, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { widths[it] }, wrappedLines = { _, _ -> 1 }, graphemes = { 2 })

    @Test fun shortLabelsKeepTheFourColumnGridAtFixedHeight() {
        val grid = rows(10)
        assertEquals(3, grid.rowCount)
        assertEquals(46 * 3, grid.height)
        for (index in 0 until 8) {
            assertEquals(index / 4, grid.row[index])
            assertEquals((index % 4) * 100, grid.left[index])
            assertEquals(100, grid.width[index])
            assertEquals(1, grid.span[index])
        }
        assertEquals(0, grid.rowTop[0]); assertEquals(46, grid.rowTop[1]); assertEquals(92, grid.rowTop[2])
        for (r in 0 until grid.rowCount) assertEquals(46, grid.rowHeight[r])
        for (i in 0 until grid.count) assertEquals(1, grid.lines[i])
    }

    @Test fun longLabelRoundsUpToWholeColumns() {
        val grid = rows(3, intArrayOf(40, 250, 40))
        assertEquals(0, grid.row[0]); assertEquals(100, grid.width[0])
        assertEquals(0, grid.row[1]); assertEquals(100, grid.left[1]); assertEquals(300, grid.width[1])
        assertEquals(3, grid.span[1])
        assertEquals(1, grid.row[2]); assertEquals(0, grid.left[2]); assertEquals(100, grid.width[2])
        assertEquals(2, grid.rowCount)
    }

    @Test fun measuredWidthsRoundUpToEqualColumns() {
        val grid = rows(3, intArrayOf(40, 120, 160))
        assertEquals(0, grid.left[0]); assertEquals(100, grid.width[0])
        assertEquals(100, grid.left[1]); assertEquals(300, grid.width[1])
        assertEquals(0, grid.left[2]); assertEquals(200, grid.width[2])
        assertEquals(2, grid.rowCount)
        assertEquals(3, grid.span[1]); assertEquals(2, grid.span[2])
    }

    @Test fun anItemThatCannotFitTheRestOfTheRowWrapsInsteadOfStraddling() {
        // Three columns plus one narrow label exactly fill the second row.
        val grid = rows(4, intArrayOf(40, 40, 250, 40))
        assertEquals(0, grid.row[0]); assertEquals(0, grid.left[0])
        assertEquals(0, grid.row[1]); assertEquals(100, grid.left[1])
        assertEquals(1, grid.row[2]); assertEquals(0, grid.left[2]); assertEquals(300, grid.width[2])
        assertEquals(1, grid.row[3]); assertEquals(300, grid.left[3]); assertEquals(100, grid.width[3])
        assertEquals(2, grid.rowCount)
        assertEquals(3, grid.span[2])
    }

    @Test fun aLabelWiderThanTheWholeRowOwnsTheWholeRowOnOneLine() {
        val grid = rows(3, intArrayOf(40, 460, 40))
        assertEquals(0, grid.row[0]); assertEquals(0, grid.left[0])
        assertEquals(1, grid.row[1]); assertEquals(0, grid.left[1]); assertEquals(400, grid.width[1])
        assertEquals(2, grid.row[2]); assertEquals(0, grid.left[2])
        assertEquals(3, grid.rowCount)
        assertEquals(46 * 3, grid.height)
        // The full-row label stays on the single fixed line height.
        assertEquals(1, grid.lines[1])
        assertEquals(46, grid.rowHeight[1])
        assertEquals(4, grid.span[1])
    }

    @Test fun overwideSentenceOwnsAWrappedRowAndFollowingShortWordsKeepTheirSlots() {
        val widthByScreen = listOf(240, 400)
        for (available in widthByScreen) {
            val lineHeight = 46
            val width = available / 4
            val sentenceTextWidth = available + 180
            val grid = ImeExpandedRows.build(4, columns = 4, columnWidth = width, fullWidth = available,
                lineHeight = lineHeight, width = { intArrayOf(40, sentenceTextWidth, 40, 40)[it] },
                wrappedLines = { index, _ -> if (index == 1) 3 else 1 }, measurePadding = 4)
            assertEquals(0, grid.row[0]); assertEquals(0, grid.left[0])
            assertEquals(1, grid.row[1]); assertEquals(0, grid.left[1])
            assertEquals(available, grid.width[1]); assertEquals(3, grid.lines[1])
            assertEquals(lineHeight, grid.rowHeight[0])
            assertEquals(lineHeight * 3, grid.rowHeight[1])
            assertEquals(2, grid.row[2]); assertEquals(0, grid.left[2])
            assertEquals(2, grid.row[3]); assertEquals(width, grid.left[3])
            assertEquals(lineHeight * 5, grid.height)
            assertEquals(1..1, grid.visible(lineHeight, lineHeight * 4))
            assertEquals(2..3, grid.visible(lineHeight * 4, lineHeight * 5))
        }
    }

    @Test fun wrappedLinesAndGraphemeInputsNeverCreateDynamicHeight() {
        // Regression for "dynamic length done as dynamic height": even when
        // the old wrapped-lines measurement reported multiple lines, the row
        // stays exactly one line tall and lines[] is always 1.
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, _ -> 5 }, graphemes = { 3 })
        for (i in 0 until grid.count) {
            assertEquals(1, grid.lines[i])
            assertEquals(4, grid.span[i])
        }
        for (r in 0 until grid.rowCount) assertEquals(46, grid.rowHeight[r])
        assertEquals(46 * grid.rowCount, grid.height)
        assertTrue(grid.height == grid.rowCount * 46)
    }

    @Test fun aThreeCharacterLabelWiderThanANarrowCellGetsAWiderCellNotATallerRow() {
        // Regression: a 3-grapheme label wider than one narrow cell used to be
        // forced into one cell by the grapheme guard, which then grew the row
        // height. It now spans/widens horizontally and stays one line tall.
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, _ -> 3 }, graphemes = { 3 })
        assertEquals(240, grid.width[0])
        assertEquals(4, grid.span[0])
        assertEquals(0..0, grid.visible(0, 46))
        assertEquals(1, grid.lines[0])
        assertEquals(46, grid.rowHeight[0])
        assertEquals(1, grid.row[1])
        assertEquals(92, grid.height)
    }

    @Test fun paddedNaturalWidthDecidesTheMeasuredCellWidth() {
        // desired 96 + padding 4 = 100 fits one 100px base cell exactly;
        // 97 + 4 needs two columns, then stretches across the last empty slot.
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { intArrayOf(96, 97)[it] }, wrappedLines = { _, _ -> 1 },
            graphemes = { intArrayOf(6, 7)[it] }, measurePadding = 4)
        assertEquals(100, grid.width[0])
        assertEquals(300, grid.width[1])
        assertEquals(3, grid.span[1])
        assertEquals(100, grid.left[1])
        assertEquals(1, grid.rowCount)
    }

    @Test fun visibleRangeFollowsFixedRowHeights() {
        val grid = rows(6, intArrayOf(40, 40, 40, 40, 900, 40))
        // Row 0 holds the four short labels; row 1 is the full-row label.
        assertEquals(0..3, grid.visible(0, 46))
        assertEquals(4..4, grid.visible(46, 92))
        assertEquals(4..4, grid.visible(46 + 46 - 1, 46 + 46))
        assertEquals(5..5, grid.visible(46 + 46, 46 + 46 + 46))
        assertFalse(grid.visible(0, 46).contains(4))
        assertTrue(grid.visible(0, grid.height).contains(5))
    }

    @Test fun anEmptyGridNeverPlacesAnything() {
        val grid = rows(0)
        assertEquals(0, grid.rowCount)
        assertEquals(0, grid.height)
        assertTrue(grid.visible(0, 500).isEmpty())
    }

    @Test fun fourthCellThatCannotFitStretchesThirdCellToFillRow() {
        // 四格行已放3格，下一格需要三列放不下时，第三格拉满补齐边框，该格行尾不再留空。
        val grid = rows(5, intArrayOf(40, 40, 40, 250, 40))
        assertEquals(0, grid.row[2]); assertEquals(200, grid.left[2]); assertEquals(200, grid.width[2]); assertEquals(2, grid.span[2])
        assertEquals(1, grid.row[3]); assertEquals(0, grid.left[3]); assertEquals(300, grid.width[3])
        assertEquals(1, grid.row[4]); assertEquals(300, grid.left[4]); assertEquals(100, grid.width[4])
        assertEquals(2, grid.rowCount)
    }

    @Test fun lastRowWithThreeCellsStretchesThirdToFillButAloneDoesNot() {
        val three = rows(3, intArrayOf(40, 40, 40))
        assertEquals(200, three.width[2]); assertEquals(2, three.span[2])
        val alone = rows(2, intArrayOf(40, 40))
        assertEquals(100, alone.width[1]); assertEquals(1, alone.span[1])
        val full = rows(4, intArrayOf(40, 40, 40, 40))
        for (i in 0 until 4) assertEquals(100, full.width[i])
    }
}
