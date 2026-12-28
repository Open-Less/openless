package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class StrokePatternExpansionTest {
    private val keys = listOf('h', 's', 'p', 'n', 'z')

    @Test fun plainCodePassesThrough() {
        assertEquals(listOf("hspnz"), expandStrokePattern("hspnz"))
    }

    @Test fun wildcardCoverageIsExhaustiveUpToFour() {
        for (wildcards in 1..4) {
            val codes = expandStrokePattern("*".repeat(wildcards))
            var expected = 1
            repeat(wildcards) { expected *= keys.size }
            assertEquals("$wildcards wildcards", expected, codes.size)
            assertEquals("$wildcards wildcards must not repeat", codes.size, codes.toSet().size)
            assertTrue(
                "$wildcards wildcards must stay wildcards",
                codes.all { code -> code.length == wildcards && code.all { it in keys } },
            )
        }
        assertEquals(
            setOf("hhs", "hss", "hps", "hns", "hzs"),
            expandStrokePattern("h*s").toSet(),
        )
    }

    @Test fun threeWildcardsStillReachTheOnlyMatch() {
        val codes = expandStrokePattern("***phhspnpphs")
        assertEquals(125, codes.size)
        assertTrue("expansion dropped the only match for 新", "nhnphhspnpphs" in codes)
    }

    @Test fun manyWildcardsNeverPinPositionToAStroke() {
        for (wildcards in 5..8) {
            val codes = expandStrokePattern("*".repeat(wildcards))
            assertEquals("$wildcards wildcards", 625, codes.size)
            assertEquals("$wildcards wildcards must not repeat", codes.size, codes.toSet().size)
            for (position in 0 until wildcards) {
                assertEquals(
                    "position $position of $wildcards wildcards",
                    keys.toSet(),
                    codes.mapTo(mutableSetOf()) { it[position] },
                )
            }
        }
    }

    @Test fun wildcardFilteringCoversCodesBeyondTheExpansionSample() {
        val entries = listOf(
            "first" to "hhhhhhhh",
            "later" to "sshhhhhh",
            "exact" to "nhnphhspnpphs",
        )
        assertEquals(
            listOf("first", "later", "exact"),
            filterStrokeEntries("********", entries, 36),
        )
    }
}
