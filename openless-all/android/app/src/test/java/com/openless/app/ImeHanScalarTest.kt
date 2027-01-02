package com.openless.app

import java.util.concurrent.CompletableFuture
import org.junit.Assert.*
import org.junit.Test

class ImeHanScalarTest {
    @Test fun packagedBiangIsOneHanAndItsRepeatedFormIsTwo() {
        assertEquals(listOf("𰻝"), ImePinyinSpace.rankSpelling("b", listOf("𰻝𰻝", "𰻝", "🙂")))
        assertEquals(2, ImeChineseCandidateOrder.hanCount("𰻝𰻝"))
        assertEquals("𰻝", ImePinyinSpace.convert("biang") { "𰻝" })
    }

    @Test fun supplementaryHanIsOneChoiceButNotEverySurrogatePairIsHan() {
        val rows = listOf("𠮷", "𠮷人", "🙂", "吉", "\uD842", "\uDFB7", "")
        assertEquals(listOf("𠮷", "吉"), ImePinyinSpace.rankSpelling("j", rows))
        assertEquals("𠮷", ImePinyinSpace.convert("ji") { "𠮷" })
        assertEquals(3, ImeChineseCandidateOrder.prefixEnd("吉𠮷🙂hao"))
    }

    @Test fun selectedExtensionMapsToOriginalSpellingWithoutSplittingThePair() {
        for (prefix in listOf("j", "ji")) {
            val display = ImePinyinDisplay.from(prefix + "hao", "𠮷 hao")
            assertEquals("𠮷hao", display.text)
            assertEquals(0, display.hit(1))
            assertEquals(prefix.length, display.hit(2))
            assertEquals(2, display.caret(prefix.length))
            if (prefix.length == 2) assertEquals(0, display.caret(1))
            assertEquals("hao", (prefix + "hao").drop(display.hit(2)))
        }
    }

    @Test fun separatedPrefixPreservesUnconvertedTail() {
        assertEquals("hao", ImePinyinRecall.remainder("𠮷ni'hao", "ni"))
        val prefix = ImePinyinRecall.fallback("ji'hao", emptyList(), { true }) {
            CompletableFuture.completedFuture(listOf("𠮷", "🙂", "𠮷人", "𠮷"))
        }.get()!!
        assertEquals(listOf("𠮷"), prefix.characters)
        assertEquals("hao", "ji'hao".drop(prefix.consumeEnd))
    }
}
