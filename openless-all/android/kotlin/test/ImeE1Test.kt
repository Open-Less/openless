package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeE1Test {
    private val layer = ImeKeyboardLayer.LETTERS
    private val zh = ImeTypingLanguage.PINYIN
    private fun keys(language: ImeTypingLanguage) = ImeKeyboardLayouts.rows(
        layer, language, ImeLetterCase.LOWER, "Enter", false).flatten()

    @Test fun same26KeysSwitchBackToSwipeLegends() {
        for (language in listOf(zh, ImeTypingLanguage.ENGLISH)) {
            val letters = keys(language).filter { it.id.startsWith("letters_") }
            assertEquals(26, letters.size)
            for (mode in listOf("wubi", "pinyin26", "double", "english", null)) {
                val legends = letters.map { key ->
                    ImeKeyLabels.codeHint(key, language, layer, mode) ?: ImeKeyLabels.secondary(key, false)
                }
                if (language == zh && (mode == "double" || mode == "wubi")) {
                    assertEquals(if (mode == "double") "iu" else "金儿", legends.first())
                    assertTrue(legends.none { it.isNullOrEmpty() })
                } else assertEquals("1234567890~@#!%&*()'/-_:;?", legends.joinToString(""))
            }
            assertNull(ImeKeyLabels.codeHint(letters.first(), language, ImeKeyboardLayer.NUMBERS, "wubi"))
        }
    }

    @Test fun paintedRowsShareRoundedBoundaries() {
        for (scale in listOf(1f, .75f, 1.25f)) {
            var start = 0
            for (height in listOf(156, 158, 158)) {
                val bottom = ImeKeyGeometry.rowTop(start, scale) + ImeKeyGeometry.rowHeight(start, height, scale)
                start += height
                assertEquals((16 * scale).toInt(), ImeKeyGeometry.rowTop(start, scale) - bottom)
            }
        }
        assertEquals(15f, ImeKeyGeometry.PREEDIT_SP, 0f)
        assertEquals(19f, ImeKeyGeometry.EXPANDED_SP, 0f)
    }

    @Test fun toolSlotsHaveOnePitchEvenWhenHeightOrWidthLimited() {
        val gap = ImeKeyGeometry.TILE_GAP_DP
        assertEquals(12, gap)
        for ((w, h, expected) in listOf(Triple(340, 180, 74), Triple(265, 180, 66), Triple(340, 127, 63))) {
            val pitch = ImeKeyGeometry.tilePitch(w, h, 62, gap)
            assertEquals(expected, pitch)
            assertTrue(4 * pitch <= w && 2 * pitch <= h)
        }
    }

    @Test fun bottomPunctuationUsesWholeKeyCenterPlusBaselineOffset() {
        val bottom = keys(zh).associateBy { it.id }
        for ((id, mark, bounds) in listOf(Triple("bottom_comma", "，", listOf(7, -12, 16, 5)),
            Triple("bottom_period", "。", listOf(2, -15, 19, 1)))) {
            assertEquals(mark, bottom.getValue(id).label)
            val (left, top, right, bottomY) = bounds
            for (size in listOf(90, 91, 139, 140)) {
                val x = ImeKeyGeometry.inkOrigin(size, left, right)
                val y = ImeKeyGeometry.punctuationBaseline(size, top, bottomY, 2f)
                assertEquals(size / 2f, x + (left + right) / 2f, 0f)
                assertEquals(size / 2f + 8f, y + (top + bottomY) / 2f, 0f)
            }
        }
    }
}
