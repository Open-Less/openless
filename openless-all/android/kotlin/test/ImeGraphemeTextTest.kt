package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeGraphemeTextTest {
    private val family = "👨‍👩‍👧"          // ZWJ family sequence
    private val thumbs = "👍🏽"              // skin-tone modifier
    private val flag = "🇨🇳"
    private val keycap = "1️⃣"

    @Test fun truncationNeverSplitsSurrogatePairs() {
        val text = "a😀b😀c"
        val cut = ImeGraphemeText.safePrefix(text, 3)
        assertEquals("a😀b", cut)
        assertTrue(noLoneSurrogate(cut))
    }

    @Test fun previewKeepsWholeZwjSequenceAndMarksTheCut() {
        val text = "前缀${family}后缀".repeat(20)
        val preview = ImeGraphemeText.preview(text, 12)
        assertTrue(noLoneSurrogate(preview))
        assertTrue(preview.endsWith("…"))
        // Every included family cluster stays complete: no dangling ZWJ.
        assertFalse(preview.dropLast(1).endsWith("\u200D"))
        assertTrue(preview.contains(family))
    }

    @Test fun previewOfShortTextIsUnchanged() {
        val text = "  hello 世界  "
        assertEquals("hello 世界", ImeGraphemeText.preview(text, 64))
        assertFalse(ImeGraphemeText.preview(text, 64).endsWith("…"))
    }

    @Test fun graphemeCountTreatsEmojiSequencesAsSingleCharacters() {
        assertEquals(1, ImeGraphemeText.graphemeCount(family))
        assertEquals(1, ImeGraphemeText.graphemeCount(thumbs))
        assertEquals(1, ImeGraphemeText.graphemeCount(flag))
        assertEquals(1, ImeGraphemeText.graphemeCount(keycap))
        assertEquals(2, ImeGraphemeText.graphemeCount("🇨🇳🇺🇸"))
        assertEquals(3, ImeGraphemeText.graphemeCount("ab中"))
    }

    @Test fun safePrefixStopsBetweenCompleteClusters() {
        assertEquals(flag, ImeGraphemeText.safePrefix("${flag}${flag}", 1))
        assertEquals(family, ImeGraphemeText.safePrefix("${family}${family}", 1))
        assertEquals(thumbs, ImeGraphemeText.safePrefix("${thumbs}!", 1))
        assertEquals(keycap, ImeGraphemeText.safePrefix("${keycap}${keycap}", 1))
    }

    @Test fun emptyAndZeroBudgetsAreSafe() {
        assertEquals("", ImeGraphemeText.preview("", 8))
        assertEquals("", ImeGraphemeText.safePrefix("abc", 0))
        assertEquals("", ImeGraphemeText.safePrefix("", 8))
    }

    @Test fun emojiAtTheExactPreviewBoundaryStaysWhole() {
        // Clipboard panel cuts at 96 graphemes: put an emoji exactly on the
        // old UTF-16 cut (95 ASCII + one family ZWJ sequence started by '👨')
        // where take(96) would have kept only the high surrogate.
        val text = "a".repeat(95) + family + thumbs + "tail"
        val preview = ImeGraphemeText.preview(text, 96)
        assertTrue(noLoneSurrogate(preview))
        assertFalse(preview.dropLast(1).endsWith("\u200D"))
        assertEquals(95, preview.dropLast(1).takeWhile { it == 'a' }.length)
        // Skin-tone cluster right after the boundary is never detached.
        val second = ImeGraphemeText.preview("x".repeat(9) + thumbs + family, 10)
        assertTrue(noLoneSurrogate(second))
        assertTrue(second.dropLast(1).endsWith(thumbs))
    }

    @Test fun loneSurrogatesAreDroppedInsteadOfRenderingAsBoxes() {
        val broken = "a" + "\uD83D" + "b" + "\uDE00" + "c"
        assertEquals("abc", ImeGraphemeText.dropLoneSurrogates(broken))
        // A cut that would end on a high surrogate can never leak into a preview.
        val preview = ImeGraphemeText.preview("😀".repeat(100), 1)
        assertTrue(noLoneSurrogate(preview))
    }

    @Test fun clipboardPreviewKeepsThreeLinesAndOriginalBreaks() {
        val three = "line one\nline two\nline three"
        assertEquals(three, ImeGraphemeText.clipboardPreview(three))
        assertEquals("$three\n", ImeGraphemeText.clipboardPreview("$three\n")) // trailing terminator kept, not a 4th line
        assertEquals("a\n\nb", ImeGraphemeText.clipboardPreview("a\n\nb"))
        assertEquals("a\n b \n c ", ImeGraphemeText.clipboardPreview("a\n b \n c "))
    }

    @Test fun clipboardPreviewEllipsizesBeyondThreeLinesAndLongLines() {
        assertEquals("1\n2\n3\u2026", ImeGraphemeText.clipboardPreview("1\n2\n3\n4\n5"))
        assertEquals("1\n2\n3\u2026", ImeGraphemeText.clipboardPreview("1\n2\n3\n4"))
        val long = ImeGraphemeText.clipboardPreview("word ".repeat(40))
        assertTrue(long.endsWith("\u2026"))
        assertEquals(96, ImeGraphemeText.graphemeCount(long.dropLast(1)))
        val emoji = ImeGraphemeText.clipboardPreview(family.repeat(120))
        assertTrue(emoji.endsWith("\u2026"))
        assertTrue(noLoneSurrogate(emoji))
        assertFalse(emoji.dropLast(1).endsWith("\u200D"))
    }

    @Test fun clipboardPreviewNormalizesCrLfWithoutCollapsingBreaks() {
        assertEquals("a\nb\nc", ImeGraphemeText.clipboardPreview("a\r\nb\rc"))
        assertEquals("", ImeGraphemeText.clipboardPreview(""))
        assertEquals("  \n  ", ImeGraphemeText.clipboardPreview("  \n  "))
    }

    private fun noLoneSurrogate(value: String): Boolean {
        var index = 0
        while (index < value.length) {
            val char = value[index]
            if (char.isHighSurrogate()) {
                if (index + 1 >= value.length || !value[index + 1].isLowSurrogate()) return false
                index += 2
                continue
            }
            if (char.isLowSurrogate()) return false
            index++
        }
        return true
    }
}
