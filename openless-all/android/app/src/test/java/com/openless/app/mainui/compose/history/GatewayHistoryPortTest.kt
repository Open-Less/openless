package com.openless.app.mainui.compose.history

import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class GatewayHistoryPortTest {
    private fun record(id: String, finalText: String) = NativeHistoryRecord(
        id = id,
        createdAt = "2026-12-11T00:00:00Z",
        raw = "raw-$finalText",
        finalText = finalText,
        hasAudio = false,
    )

    private fun page(total: Int, vararg records: NativeHistoryRecord) =
        NativeListPage(total, records.toList())

    private fun cacheWithOldDetail(): HistoryDetailCache {
        val cache = HistoryDetailCache()
        val generation = cache.beginPage(0)
        cache.admit(generation, 0, page(2, record("record-id", "old-detail")))
        return cache
    }

    @Test
    fun rejectedRepeatedPageLeavesThePreviouslyAdmittedDetailDtoReadable() {
        val cache = cacheWithOldDetail()
        val generation = cache.beginPage(1)

        assertThrows(IllegalArgumentException::class.java) {
            cache.admit(generation, 1, page(2, record("record-id", "rejected-detail")))
        }

        assertEquals("old-detail", cache.get("record-id")?.finalText)
    }

    @Test
    fun validRefreshCanReplaceAnIdentityOnlyAfterTheFreshPageIsAdmitted() {
        val cache = cacheWithOldDetail()
        val generation = cache.beginPage(0)

        cache.admit(generation, 0, page(2, record("record-id", "fresh-detail")))

        assertEquals("fresh-detail", cache.get("record-id")?.finalText)
    }

    @Test
    fun everyListedInvalidPageShapeLeavesTheExistingCacheUntouched() {
        val cache = cacheWithOldDetail()
        val invalidPages = listOf(
            page(2, record("", "blank-id")),
            page(3, record("duplicate", "first"), record("duplicate", "second")),
            page(2, record("record-id", "repeated-id")),
            page(-1),
            page(HISTORY_HARD_PAGE_BOUND + 2, *List(HISTORY_HARD_PAGE_BOUND + 1) { index ->
                record("large-$index", "large-$index")
            }.toTypedArray()),
            page(1, record("too-many-for-total", "too-many-for-total")),
            page(3),
        )

        invalidPages.forEach { invalidPage ->
            val generation = cache.beginPage(1)
            assertThrows(IllegalArgumentException::class.java) {
                cache.admit(generation, 1, invalidPage)
            }
            assertEquals("old-detail", cache.get("record-id")?.finalText)
        }
    }
}
