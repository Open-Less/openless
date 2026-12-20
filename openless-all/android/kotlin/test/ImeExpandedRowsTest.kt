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

    @Test fun longLabelGetsAProportionallyWiderCellNotATallerRow() {
        // 250px: wider than one 100px base column, so the cell itself widens
        // to the measured width instead of staying one column and wrapping.
        val grid = rows(3, intArrayOf(40, 250, 40))
        assertEquals(0, grid.row[0]); assertEquals(0, grid.left[0]); assertEquals(100, grid.width[0])
        assertEquals(0, grid.row[1]); assertEquals(100, grid.left[1]); assertEquals(250, grid.width[1])
        assertEquals(3, grid.span[1])
        // The short label cannot fit the remaining 50px, so it wraps.
        assertEquals(1, grid.row[2]); assertEquals(0, grid.left[2]); assertEquals(100, grid.width[2])
        assertEquals(2, grid.rowCount)
        assertEquals(92, grid.height)
        assertEquals(46, grid.rowTop[1])
        for (r in 0 until grid.rowCount) assertEquals(46, grid.rowHeight[r])
    }

    @Test fun measuredWidthsPackDynamicallyAcrossTheRow() {
        // 100 + 120 + 160 = 380 fits one row; widths follow measurement
        // instead of snapping the longer labels to fixed multi-column spans.
        val grid = rows(3, intArrayOf(40, 120, 160))
        assertEquals(1, grid.rowCount)
        assertEquals(0, grid.left[0]); assertEquals(100, grid.width[0])
        assertEquals(100, grid.left[1]); assertEquals(120, grid.width[1])
        assertEquals(220, grid.left[2]); assertEquals(160, grid.width[2])
        assertEquals(46, grid.height)
        assertTrue(grid.span[2] > grid.span[0])
    }

    @Test fun anItemThatCannotFitTheRestOfTheRowWrapsInsteadOfStraddling() {
        // Two short labels fill columns 0-1; the 250px label needs 250 of the
        // remaining 200px, so it starts a new row at left 0 and the next
        // short label shares that row (250 + 100 <= 400).
        val grid = rows(4, intArrayOf(40, 40, 250, 40))
        assertEquals(0, grid.row[0]); assertEquals(0, grid.left[0])
        assertEquals(0, grid.row[1]); assertEquals(100, grid.left[1])
        assertEquals(1, grid.row[2]); assertEquals(0, grid.left[2]); assertEquals(250, grid.width[2])
        assertEquals(1, grid.row[3]); assertEquals(250, grid.left[3]); assertEquals(100, grid.width[3])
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

    @Test fun anOverlongSentenceIsCappedAtTheFullRowWidthWithoutGrowingTheRow() {
        val grid = rows(3, intArrayOf(40, 1200, 40))
        assertEquals(400, grid.width[1])
        assertEquals(0, grid.left[1])
        assertEquals(1, grid.row[1])
        assertEquals(46, grid.rowHeight[1])
        assertEquals(1, grid.lines[1])
        assertEquals(3, grid.rowCount)
        assertEquals(46 * 3, grid.height)
    }

    @Test fun wrappedLinesAndGraphemeInputsNeverCreateDynamicHeight() {
        // Regression for "dynamic length done as dynamic height": even when
        // the old wrapped-lines measurement reported multiple lines, the row
        // stays exactly one line tall and lines[] is always 1.
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, _ -> 5 }, graphemes = { 3 })
        for (i in 0 until grid.count) {
            assertEquals(1, grid.lines[i])
            assertEquals(3, grid.span[i])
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
        assertEquals(180, grid.width[0])
        assertEquals(3, grid.span[0])
        assertEquals(1, grid.lines[0])
        assertEquals(46, grid.rowHeight[0])
        assertEquals(1, grid.row[1])
        assertEquals(92, grid.height)
    }

    @Test fun paddedNaturalWidthDecidesTheMeasuredCellWidth() {
        // desired 96 + padding 4 = 100 fits one 100px base cell exactly;
        // desired 97 + padding 4 = 101 widens the cell to 101px.
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { intArrayOf(96, 97)[it] }, wrappedLines = { _, _ -> 1 },
            graphemes = { intArrayOf(6, 7)[it] }, measurePadding = 4)
        assertEquals(100, grid.width[0])
        assertEquals(101, grid.width[1])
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
}
