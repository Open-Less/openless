package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeD4Test {
    @Test fun clipboardExpiryUsesOriginalCopyTimeAndIsNotRenewedOnFocus() {
        val stamp = 1700000000000L
        assertEquals(120000L, ImeClipOffer.remaining(stamp, stamp, 0))
        assertEquals(1L, ImeClipOffer.remaining(stamp, stamp + 119999, 0))
        assertEquals(0L, ImeClipOffer.remaining(stamp, stamp + 120000, 0))
        assertEquals(0L, ImeClipOffer.remaining(stamp, stamp - 1, 0))
        assertEquals(0L, ImeClipOffer.remaining(stamp, stamp + 1, stamp))
        assertEquals(0L, ImeClipOffer.remaining(0, 5, 0))
        assertEquals(120000L, ImeClipOffer.remaining(stamp + 1, stamp + 1, stamp))
    }

    @Test fun previewShowsActualTextWithoutSplittingEmojiAndKeepsOriginal() {
        val text = "  中文\n第二行 " + "🙂".repeat(200)
        val offer = ImeClipOffer(4, text)
        assertEquals("中文 第二行 " + "🙂".repeat(153) + "…", offer.preview)
        assertEquals(text, offer.text)
    }

    @Test fun arithmeticSuffixHonorsPrecedenceAndChineseKeyboardSymbols() {
        for ((input, expected) in mapOf("12+34" to "46", "6.3*2" to "12.6", "100/4" to "25",
            "1+2*3" to "7", "12 + 34" to "46", "(2 + 3) * -2" to "-10", "（1＋2）×3" to "9", "0.1+0.2" to "0.3", "1/3" to "0.333333333333",
            "-3÷2" to "-1.5", "3*-2" to "-6", "4-2-2" to "0", "6/2*3" to "9")) {
            val calc = checkNotNull(ImeCalculation.from("总计：$input")) { input }
            assertEquals("=$expected", calc.suffix); assertEquals("$input=$expected", calc.equation)
        }
    }

    @Test fun malformedAndUnboundedExpressionsAreNotPartiallyEvaluated() {
        for (bad in listOf("", "12", "-2", "2+", "1..2+3", "3/0", "6/(1-1)", "(1+2", "2**3", "4++5",
            "a1+2", "2^3+4", "1 2+3", "1 .2+3", "1/0+3", "1+2=3", "2+3.", "1".repeat(25)+"+2", "1+".repeat(60)+"3"))
            assertNull(bad, ImeCalculation.from(bad))
    }

    @Test fun partialRevisionsUseCodePointOffsetsRejectGapsAndReset() {
        val t = ImeTranscript()
        assertTrue(t.update(0, "我🙂是")); assertTrue(t.update(2, "想说"))
        assertEquals("我🙂想说", t.caption)
        assertFalse(t.update(5, "越界")); assertFalse(t.update(-1, "错误"))
        assertTrue(t.update(4, "一句话")); assertEquals("我🙂想说一句话", t.caption)
        assertTrue(t.update(0, "🙂".repeat(50))); assertEquals("🙂".repeat(32), t.caption)
        t.clear(); assertEquals("", t.caption); assertFalse(t.update(1, "旧会话"))
    }

    @Test fun localPunctuationHandlesQuestionsClausesAndAlreadyFormattedSpeech() {
        assertEquals("你好，今天有空吗？", ImeSpeechOutput.punctuate("你好，今天有空吗"))
        assertEquals("我们先吃饭，然后去公园。", ImeSpeechOutput.punctuate("我们先吃饭然后去公园"))
        assertEquals("太好了！", ImeSpeechOutput.punctuate("太好了"))
        assertEquals("今天天气很好。", ImeSpeechOutput.punctuate("今天天气很好"))
        for (text in listOf("", " ", "hello world", "3.14", "你好！", "你好吗？  ", "他说：“好。”", "访问https://example.com", "第一行\n第二行"))
            assertEquals(text, ImeSpeechOutput.punctuate(text))
    }
}
