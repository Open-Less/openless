package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CompletableFuture

/**
 * Long-sentence recall / adaptive ordering (predict task): the exact-keep count,
 * correction quota and strong-recall threshold scale with the syllable count, and a
 * leading block of exact 2-3 char short words is never displaced by corrections.
 * Decoder probes are stubbed; no Rime, no device.
 */
class ImePinyinRecallAdaptiveTest {
    private fun decodeFrom(words: Map<String, String>): (String) -> CompletableFuture<List<String>> =
        { spelling -> CompletableFuture.completedFuture(listOfNotNull(words[spelling])) }

    @Test fun longSentenceKeepsMoreExactRowsThanShortInput() {
        // 6 syllables (nihaoshijie...): ni|hao|shi|jie|... use a repeated-letter
        // correction so improve runs; exact 6-char rows are kept up to the adaptive 3.
        val rows = listOf("你好世界欢迎您", "你好世界欢迎他", "你好世界欢迎来", "短词", "原词")
        val words = mapOf("nihaoshijiehuanyingnin" to "你好世界欢迎您好呀", "nihaoshijiehuanying" to "新纠错整句词啊")
        val input = "nihaoshijiehuanyingninn"
        val full = ImePinyinRecall.improve(input, rows, { true }, rows.toSet(), decodeFrom(words)).get()
        // The leading exact block (3 whole rows + the exact 2-char 短词） survives above insertions.
        assertEquals(listOf("你好世界欢迎您", "你好世界欢迎他", "你好世界欢迎来", "短词"), full.take(4))
        assertTrue(full.contains("短词"))
    }

    @Test fun shortInputBehavesAsBefore() {
        // 2 syllables: keepExact=1, quota=3, strongAt=3 (the pre-change constants).
        val rows = listOf("你好", "你号", "拟好")
        val improved = ImePinyinRecall.improve("nihaoo", rows, { true }, rows.toSet()) {
            CompletableFuture.completedFuture(listOf("你好"))
        }.get()
        assertEquals("你好", improved.first())
        assertEquals(rows, ImePinyinRecall.improve("nihao", rows, { true }, rows.toSet()) {
            error("strong recall must not probe")
        }.get())
    }

    @Test fun exactShortWordsAreNeverDisplacedByCorrections() {
        // Top rows are exact 3-char and 2-char words; a corrected 4-char phrase must
        // be inserted below them, not above.
        val rows = listOf("三字词", "短词", "原词")
        val input = "sanziciyaa" // san|zi|ci|ya = 4 syllables, trailing repeat triggers improve
        val words = mapOf("sanziciya" to "纠错四字词组")
        val full = ImePinyinRecall.improve(input, rows, { true }, rows.toSet(), decodeFrom(words)).get()
        assertEquals(listOf("三字词", "短词"), full.take(2))
        assertTrue("correction inserted below short words: $full", full.indexOf("纠错四字词组") >= 2)
    }

    @Test fun correctionBudgetGrowsWithSyllableCount() {
        val short = ImePinyinRecall.corrections("nihaoo")        // 2 syllables -> budget 8
        val long = ImePinyinRecall.corrections("nihaoshijieaa")   // 4-5 syllables -> budget > 8
        assertTrue("short budget ${short.size}", short.size <= 8)
        assertTrue("long budget ${long.size} must exceed short-input budget", long.size > short.size)
        // Every returned variant is a complete segmentation (units >= 2, or a shorter single).
        assertTrue(long.all { it.second >= 2 || it.first.length < 14 })
    }

    @Test fun equalLengthCorrectionsRankBeforeShorterDeletions() {
        // 'nuhao' -> 'nihao' is an equal-length (2-syllable) correction; it must be
        // probed before any deletion variant that drops to fewer syllables.
        val variants = ImePinyinRecall.corrections("nuhao")
        val equalIdx = variants.indexOfFirst { it.first == "nihao" }
        assertTrue("nihao variant present: $variants", equalIdx >= 0)
        val shorter = variants.filter { it.second < 2 }
        assertTrue(shorter.all { variants.indexOf(it) > equalIdx })
    }
}
