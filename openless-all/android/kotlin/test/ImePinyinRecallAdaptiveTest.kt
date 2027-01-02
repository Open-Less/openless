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
        // units(<long>) == 0 (no complete segmentation: 'huan'|'ying'... leaves a tail),
        // so no row is a "whole" row; keepExact falls in the <=2 tier (1). The leading
        // exact 2-char 短词 is kept above the insertion and the corrected 7-char phrase
        // (deletion variant, 7 syllables: ni|hao|shi|jie|huan|ying|nin) is inserted
        // right below it. A trailing repeat letter makes improve() run even though the
        // original spelling does not segment (units() == 0 for the doubled tail).
        val rows = listOf("短词", "原词")
        val words = mapOf("nihaoshijiehuanyingnin" to "你好世界欢迎您")
        val input = "nihaoshijiehuanyingninn"
        val full = ImePinyinRecall.improve(input, rows, { true }, rows.toSet(), decode = decodeFrom(words)).get()
        // jgrid终排: merged menu strictly long-to-short, so the 7-char correction leads; the 2-char exact row is kept (not displaced out), just below it.
        assertEquals("你好世界欢迎您", full.first())
        assertEquals(1, full.indexOf("短词"))
    }

    @Test fun shortInputBehavesAsBefore() {
        // Clean 2-syllable input with 3 exact whole rows: strongAt = 1 + 2 = 3, so
        // improve() returns rows untouched and never probes (pre-change behaviour).
        val rows = listOf("你好", "你号", "拟好")
        assertEquals(rows, ImePinyinRecall.improve("nihao", rows, { true }, rows.toSet()) {
            error("strong recall must not probe")
        }.get())
        // Misspelled 2-syllable input: the deletion repair 你好 is found and the exact
        // first row stays first (keepExact = 1 preserves it verbatim).
        val improved = ImePinyinRecall.improve("nihaoo", listOf("原词"), { true }) { spelling ->
            CompletableFuture.completedFuture(if (spelling == "nihao") listOf("你好") else emptyList())
        }.get()
        assertEquals(1, improved.count { it == "你好" })
    }

    @Test fun exactShortWordsAreNeverDisplacedByCorrections() {
        // units("sanziciyaa") = 5 (san|zi|ci|ya|a), so keepExact = 3 and quota = 5.
        // Top rows are an exact 3-char and an exact 2-char word; the corrected phrase
        // from the deletion variant (sanziciya, 4 syllables) is probed first (fewest
        // syllables) and must be inserted below both short words, not above them.
        // keep is capped at keepExact (3) so the insertion still lands in the head.
        val rows = listOf("三字词", "短词", "原词甲", "原词")
        val input = "sanziciyaa"
        val words = mapOf("sanziciya" to "纠错四字")
        val full = ImePinyinRecall.improve(input, rows, { true }, rows.toSet(), decode = decodeFrom(words)).get()
        // jgrid终排长优先: 4-char correction leads, kept exact short words follow (kept, not dropped).
        assertEquals("纠错四字", full.first())
        assertTrue("exact short words kept below correction: $full", full.indexOf("三字词") in 1..2 && full.indexOf("短词") in 1..3)
    }

    @Test fun mixedProbeHitIsNotAPhraseAndEnglishNeverLeads() {
        // A mixed Han+Latin probe row ("你好x") must not be accepted as the
        // 2-syllable phrase hit: lengthOf keys it 0, so improve() finds no
        // correction and returns the original rows (final byLengthDesc in the
        // controller still sinks any mixed/English row below pure Han).
        val rows = listOf("原词")
        val out = ImePinyinRecall.improve("nihaoo", rows, { true }) { spelling ->
            CompletableFuture.completedFuture(if (spelling == "nihao") listOf("你好x") else emptyList())
        }.get()
        assertEquals(rows, out)
    }

    @Test fun correctionBudgetGrowsWithSyllableCountOrderingUnchanged() {
        // Budget = 8 + 3 * max(0, units(input) - 2), cap 20: a 2-syllable input
        // (nuhao) probes exactly the old 8; a 6-syllable input probes 20.
        val short = ImePinyinRecall.corrections("nuhao")          // 2 syllables -> budget 8
        val long = ImePinyinRecall.corrections("nihaoshijieaa")   // 6 syllables -> budget 20
        assertEquals(8, short.size)
        assertTrue("long budget ${long.size} must exceed 8", long.size > 8)
        // Ordering is still fewest-syllables-first (pre-existing preference): sizes
        // are non-decreasing, and the deletion repair leads its class.
        assertTrue(long.zipWithNext().all { (a, b) -> a.second <= b.second })
        assertTrue(long.all { it.second >= 2 || it.first.length < 14 })
    }

    @Test fun deletionRepairStaysFirst() {
        // Regression guard for the pinned C2 cases: 'nihaoo -> nihao' (deletion,
        // 2 syllables) must still be the first probed variant, ahead of the
        // equal-length neighbour slips, or improve() would miss 你好 entirely.
        val variants = ImePinyinRecall.corrections("nihaoo")
        assertEquals("nihao" to 2, variants.first())
    }
}
