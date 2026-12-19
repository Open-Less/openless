package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeExpandedRowsTest {
    private fun rows(count: Int, wide: Set<Int> = emptySet(), wideWidth: Int = 260, lines: Int = 1) =
        ImeExpandedRows.build(count, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it in wide) wideWidth else 40 }, wrappedLines = { _, _ -> lines },
            graphemes = { if (it in wide) 24 else 2 })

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

    @Test fun aLabelTooWideForTheWholeRowOwnsAWholeRow() {
        val grid = rows(6, wide = setOf(1), wideWidth = 360)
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

    @Test fun aPhraseWiderThanHalfARowButWithinThreeCellsTakesThreeCells() {
        // 250px: wider than two 100px cells, narrower than three (300px).
        // It reads in full across three cells instead of owning a whole row.
        val grid = ImeExpandedRows.build(4, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 1) 250 else 40 }, wrappedLines = { _, _ -> 1 }, graphemes = { if (it == 1) 9 else 2 })
        // The first short label keeps column 0; the phrase fills columns 1-3
        // of the same row, so the next label starts a fresh row.
        assertEquals(3, grid.span[1])
        assertEquals(1, grid.column[1])
        assertEquals(0, grid.row[1])
        assertEquals(1, grid.row[2])
        assertEquals(0, grid.column[2])
        assertEquals(2, grid.rowCount)
    }

    @Test fun aThreeCellSpanThatCannotFitTheRestOfTheRowWraps() {
        // Two short labels occupy columns 0-1; a three-cell label needs
        // columns 0-2, so it wraps instead of straddling the boundary.
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 2) 250 else 40 }, wrappedLines = { _, _ -> 1 }, graphemes = { if (it == 2) 9 else 2 })
        assertEquals(0, grid.row[0]); assertEquals(0, grid.column[0])
        assertEquals(0, grid.row[1]); assertEquals(1, grid.column[1])
        assertEquals(1, grid.row[2]); assertEquals(0, grid.column[2]); assertEquals(3, grid.span[2])
        assertEquals(2, grid.rowCount)
    }

    @Test fun aSentenceWiderThanTheWholeRowWrapsInsteadOfEllipsizing() {
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 1) 1200 else 40 }, wrappedLines = { _, s -> if (s == 4) 4 else 2 }, graphemes = { if (it == 1) 160 else 2 })
        // A full-row sentence wraps onto its measured line count so no
        // text is lost behind an ellipsis.
        assertEquals(4, grid.lines[1])
        assertEquals(46 * 4, grid.rowHeight[1])
        // short neighbours carry their measured 2 lines (jgrid measured-lines), so row 0 is 92px
        assertEquals(46 * 2, grid.rowTop[1])
        assertEquals(46 * 2 + 46 * 4, grid.rowTop[2])
        assertEquals(46 * 2 + 46 * 4 + 46 * 2, grid.height)
    }

    @Test fun paddedNaturalWidthDecidesSpanAgainstOuterCellWidth() {
        // desired 96 + padding 4 = 100 fits one 100px cell exactly;
        // desired 97 + padding 4 = 101 needs two cells. The caller passes
        // the outer column width and the raw glyph width, matching the
        // EXACTLY colW*span the grid measures.
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { intArrayOf(96, 97)[it] }, wrappedLines = { _, _ -> 1 },
            graphemes = { intArrayOf(6, 7)[it] }, measurePadding = 4)
        assertEquals(1, grid.span[0])
        assertEquals(2, grid.span[1])
        assertEquals(1, grid.column[1])
    }

    @Test fun visibleRangeFollowsRowHeights() {
        val grid = ImeExpandedRows.build(6, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 4) 900 else 40 }, wrappedLines = { _, s -> if (s == 4) 3 else 1 }, graphemes = { if (it == 4) 120 else 2 })
        // Row 1 is the wrapped full-row label (3 lines); row 2 starts after it.
        assertEquals(0..3, grid.visible(0, 46))
        assertEquals(4..4, grid.visible(46, 92))
        assertEquals(4..4, grid.visible(46 + 46 * 3 - 1, 46 + 46 * 3))
        assertEquals(5..5, grid.visible(46 + 46 * 3, 46 + 46 * 3 + 46))
        assertFalse(grid.visible(0, 46).contains(4))
        assertTrue(grid.visible(0, grid.height).contains(5))
    }


    @Test fun threeCharactersNeverTakeTheWholeRowEvenWhenOneCellIsNarrow() {
        // Regression: a 3-grapheme label wider than one narrow cell must stay
        // in a single cell (span 1), never own the full row.
        val grid = ImeExpandedRows.build(6, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, _ -> 1 }, graphemes = { 3 })
        assertEquals(2, grid.rowCount)
        for (i in 0 until 6) { assertEquals(1, grid.span[i]); assertEquals(i % 4, grid.column[i]) }
    }

    @Test fun fourCharactersFitOneCellAndFiveTakeTwoCells() {
        val grid = ImeExpandedRows.build(4, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { if (it == 1) 100 else 180 }, wrappedLines = { _, s -> if (s == 2) 1 else 2 },
            graphemes = { intArrayOf(4, 5, 1, 3)[it] })
        assertEquals(1, grid.span[0])
        assertEquals(2, grid.span[1])
        assertEquals(1, grid.column[1])
        assertEquals(1, grid.span[2])
        assertEquals(3, grid.column[2])
        assertEquals(1, grid.span[3])
    }

    @Test fun aMediumPhraseTakesTwoCellsHalfARow() {
        // 150px: wider than one 100px cell, narrower than two (200px).
        val grid = ImeExpandedRows.build(4, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 1) 150 else 40 }, wrappedLines = { _, _ -> 1 }, graphemes = { if (it == 1) 6 else 2 })
        assertEquals(2, grid.span[1])
        assertEquals(1, grid.column[1])
        // One short label fills the rest of the row; the next starts a new row.
        assertEquals(0, grid.row[1]); assertEquals(0, grid.row[2]); assertEquals(3, grid.column[2])
        assertEquals(1, grid.row[3]); assertEquals(0, grid.column[3])
    }

    @Test fun aHalfRowCandidateStaysOneLine() {
        val grid = ImeExpandedRows.build(3, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 0) 150 else 40 }, wrappedLines = { _, s -> if (s == 2) 2 else 1 },
            graphemes = { if (it == 0) 9 else 2 })
        assertEquals(2, grid.span[0]); assertEquals(2, grid.lines[0])
        assertEquals(46 * 2, grid.rowHeight[0])
        // Items 1-2 share the half row beside item 0 in the same single-line row.
        assertEquals(0, grid.row[2]); assertEquals(3, grid.column[2])
        assertEquals(46 * 2, grid.height)
    }

    @Test fun aHalfRowSpanThatCannotFitStartsANewRow() {
        // Two short labels occupy columns 0-1; a half-row label cannot fit in
        // the remaining two columns? It fits exactly columns 2-3.
        val fits = ImeExpandedRows.build(3, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 2) 150 else 40 }, wrappedLines = { _, _ -> 1 }, graphemes = { if (it == 2) 6 else 2 })
        assertEquals(0, fits.row[2]); assertEquals(2, fits.column[2]); assertEquals(2, fits.span[2])
        // One short label in column 3 pushes the half-row label to the next row.
        val pushed = ImeExpandedRows.build(4, columns = 4, columnWidth = 100, fullWidth = 400, lineHeight = 46,
            width = { if (it == 3) 150 else 40 }, wrappedLines = { _, _ -> 1 }, graphemes = { if (it == 3) 6 else 2 })
        assertEquals(1, pushed.row[3]); assertEquals(0, pushed.column[3]); assertEquals(2, pushed.span[3])
    }

    @Test fun anEmptyGridNeverPlacesAnything() {
        val grid = rows(0)
        assertEquals(0, grid.rowCount)
        assertEquals(0, grid.height)
        assertTrue(grid.visible(0, 500).isEmpty())
    }
}
