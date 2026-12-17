package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeExpandedRowsTest {
    private fun rows(count: Int, wide: Set<Int> = emptySet(), wideWidth: Int = 260, lines: Int = 1) =
        ImeExpandedRows.build(count, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it in wide) wideWidth else 40 }, wrappedLines = { lines })

    @Test fun shortLabelsKeepTheFourColumnGrid() {
        val grid = rows(10)
        assertEquals(3, grid.rowCount)
        assertEquals(46 * 3, grid.height)
        for (index in 0 until 8) {
            assertEquals(index / 4, grid.row[index])
            assertEquals(index % 4, grid.column[index])
            assertEquals(1, grid.span[index])
        }
        assertEquals(0, grid.rowTop[0]); assertEquals(46, grid.rowTop[1]); assertEquals(92, grid.rowTop[2])
    }

    @Test fun aLabelTooWideForOneCellOwnsAWholeRow() {
        val grid = rows(6, wide = setOf(1))
        assertEquals(listOf(0, 1, 2), listOf(grid.row[0], grid.row[1], grid.row[2]))
        assertEquals(4, grid.span[1])
        assertEquals(0, grid.column[1])
        // The short label cannot share the wide label's row; it starts the next one.
        assertEquals(2, grid.row[2])
        assertEquals(0, grid.column[2])
        assertEquals(1, grid.lines[1])
        assertEquals(46, grid.rowHeight[1])
        assertEquals(46, grid.rowTop[1])
        assertEquals(92, grid.rowTop[2])
    }

    @Test fun aSentenceWiderThanTheWholeRowWrapsInsteadOfEliding() {
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 1) 1200 else 40 }, wrappedLines = { 4 })
        assertEquals(4, grid.lines[1])
        assertEquals(4 * 46, grid.rowHeight[1])
        assertEquals(46, grid.rowTop[1])
        // Wrapping grows the row; the following label starts below the wrapped text.
        assertEquals(46 + 4 * 46, grid.rowTop[2])
        assertEquals(46 + 4 * 46 + 46, grid.height)
    }

    @Test fun visibleRangeFollowsRowHeights() {
        val grid = ImeExpandedRows.build(6, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 4) 900 else 40 }, wrappedLines = { 3 })
        // Rows: 0..3 (items 0-3, 46px), 4 (tall), 5 (46px).
        assertEquals(0..3, grid.visible(0, 46))
        assertEquals(4..4, grid.visible(46, 92))
        assertEquals(5..5, grid.visible(46 + 3 * 46, 46 + 3 * 46 + 46))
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
