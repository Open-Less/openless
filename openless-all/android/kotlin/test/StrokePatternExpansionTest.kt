package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class StrokePatternExpansionTest {
    @Test fun reusedMasksKeepShortWildcardAndLongQueriesIndependent() {
        val index = StrokeIndex(listOf(
            "short" to "h", "long" to "hspnhspnh", "alias" to "hsp",
            "other" to "ss", "alias" to "hs", "last" to "hspnhspn",
        ))
        repeat(2) {
            assertEquals(listOf("other", "alias", "long"), index.matches("**", 3))
            assertEquals(listOf("long"), index.matches("********h", 3))
            assertEquals(listOf("last", "long"), index.matches("********", 3))
            assertEquals(listOf("alias", "long"), index.matches("h*", 2))
            assertEquals(listOf("short", "long"), index.matches("*", 2))
        }
    }

    @Test fun indexedLookupKeepsExactFirstAndDeduplicatesAcrossBuckets() {
        val index = StrokeIndex(listOf(
            "common" to "hspnn", "alias" to "hsph", "other" to "hnp",
            "alias" to "hsp", "rare" to "hsp", "last" to "hspz",
        ))
        assertEquals(listOf("alias", "rare", "common"), index.matches("hsp", 3))
        assertEquals(listOf("other", "alias", "rare", "common"), index.matches("h*p", 4))
        assertEquals(listOf("common", "alias"), index.matches("h", 2))
        assertEquals(listOf("alias", "last", "common"), index.matches("hsp*", 3))
    }

    @Test fun wildcardPrefixStillChecksStrokesBeyondTheIndex() {
        val index = StrokeIndex(listOf(
            "wrong" to "hspnhspns", "longer" to "hspnhspnhp", "exact" to "hspnhspnh",
        ))
        assertEquals(listOf("exact", "longer"), index.matches("********h", 36))
    }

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
