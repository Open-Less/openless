package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class EnglishPredictionRowsTest {
    @Test fun localOrActorCanFillAllSlots() {
        val local = RimePrediction.EnglishRows("the ", emptyList())
        assertFalse(local.needsSupplement)
        assertEquals(listOf("first", "same", "other", "new", "best", "next"), local.initial)
        val actor = listOf("one", "two", "three", "four", "five", "six")
        val full = RimePrediction.EnglishRows("unknownword ", actor)
        assertFalse(full.needsSupplement)
        assertEquals(actor, full.withSupplement(listOf("seven")))
    }

    @Test fun duplicateAndInvalidRowsDoNotSuppressTheSupplement() {
        val rows = RimePrediction.EnglishRows("unknownword ", listOf("one", "one", " ", "2", "-", "two"))
        assertTrue(rows.needsSupplement)
        assertEquals(listOf("one", "two", "three"), rows.withSupplement(listOf("two", "three")))
    }

    @Test fun matchesOriginalMergeAcrossAllFillLevels() {
        val words = listOf("one", "two", "", "two", "a-b", "three", "four", "five", "six", "seven")
        for (before in listOf("the ", "I ", " ", "unknownword ", "hello!", "今天")) {
            for (n in 0..words.size) {
                val actor = words.take(n)
                val extra = words.reversed()
                val expected = (RimePrediction.englishNext(before) + actor + extra)
                    .filter { it.isNotBlank() && it.all { c -> c.isLetter() } }.distinct().take(6)
                val rows = RimePrediction.EnglishRows(before, actor)
                assertEquals(expected, if (rows.needsSupplement) rows.withSupplement(extra) else rows.initial)
            }
        }
    }
}
