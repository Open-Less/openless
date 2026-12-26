package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeOcrLayoutTest {
    @Test fun geometrylessTextHasNoInventedCoordinates() {
        val layout = ImeOcrLayout.from(listOf(ImeOcrBlock("recognized text")))
        assertEquals("recognized text", layout.text)
        assertTrue(layout.boxes.isEmpty())
        assertEquals(layout.text, ImeOcrPolish.buildPrompt(layout.text, layout))
    }

    @Test fun transformedTextDoesNotCarryOriginalBoxes() {
        val layout = ImeOcrLayout.from(listOf(ImeOcrBlock("original", 10f, 10f, 50f, 30f)), 100, 100)
        assertTrue(ImeOcrPolish.buildPrompt(layout.text, layout).contains("[0.100,0.100,0.400,0.200] original"))
        assertEquals("rewritten", ImeOcrPolish.buildPrompt("rewritten", layout))
    }

    @Test fun coordinatesAreClippedToImageEdges() {
        val layout = ImeOcrLayout.from(listOf(ImeOcrBlock("edge", -10f, -10f, 110f, 110f)), 100, 100)
        assertEquals(ImeOcrLayoutBox("edge", 0f, 0f, 1f, 1f), layout.boxes.single())
    }

    @Test fun segmentedHorizontalRowsKeepReadingOrder() {
        val blocks = (0 until 100).flatMap { row ->
            (0 until 20).map { col ->
                ImeOcrBlock("字", col * 12f, row * 20f, col * 12f + 10f, row * 20f + 10f)
            }
        }.reversed()
        val layout = ImeOcrLayout.from(blocks, 240, 2000)
        assertEquals(List(100) { "字".repeat(20) }.joinToString("\n"), layout.text)
        assertEquals(2000, layout.boxes.size)
        assertEquals(1, layout.columns)
    }
}
