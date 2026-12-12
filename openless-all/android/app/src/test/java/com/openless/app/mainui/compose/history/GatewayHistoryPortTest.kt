package com.openless.app.mainui.compose.history

import android.content.Context
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException

class GatewayHistoryPortTest {
    private class RejectingDeliveryGateway : NativeUiGateway {
        private val queue = NativeCommandQueue(
            worker = Executor { it.run() },
            delivery = Executor { throw RejectedExecutionException("fixture delivery rejection") },
        ) { _, _ ->
            JSONObject()
                .put("ok", true)
                .put("value", JSONObject().put("total", 0).put("items", JSONArray()))
                .toString()
        }

        override fun openScope(): NativeCommandQueue.Scope = queue.openScope()

        override fun initialize(
            context: Context,
            scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(
            scope,
            "initialize",
            "{}",
            { JSONObject(it).getJSONObject("value") },
            onResult,
        )

        override fun <T> invoke(
            scope: NativeCommandQueue.Scope,
            command: String,
            args: JSONObject,
            decode: (Any) -> T,
            onResult: (Result<T>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(
            scope,
            command,
            args.toString(),
            { decode(JSONObject(it).get("value")) },
            onResult,
        )
    }

    private class FixedPageGateway(private val pageValue: JSONObject) : NativeUiGateway {
        private val queue = NativeCommandQueue(
            worker = Executor { it.run() },
            delivery = Executor { it.run() },
        ) { _, _ ->
            JSONObject().put("ok", true).put("value", pageValue).toString()
        }

        override fun openScope(): NativeCommandQueue.Scope = queue.openScope()

        override fun initialize(
            context: Context,
            scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(
            scope,
            "initialize",
            "{}",
            { JSONObject(it).getJSONObject("value") },
            onResult,
        )

        override fun <T> invoke(
            scope: NativeCommandQueue.Scope,
            command: String,
            args: JSONObject,
            decode: (Any) -> T,
            onResult: (Result<T>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(
            scope,
            command,
            args.toString(),
            { decode(JSONObject(it).get("value")) },
            onResult,
        )
    }

    private fun itemJson(id: String) = JSONObject()
        .put("id", id)
        .put("createdAt", "2026-12-11T00:00:00Z")
        .put("rawTranscript", "raw")
        .put("finalText", "final")
        .put("hasAudioRecording", false)

    private fun record(id: String, finalText: String) = NativeHistoryRecord(
        id = id,
        createdAt = "2026-12-11T00:00:00Z",
        raw = "raw-$finalText",
        finalText = finalText,
        hasAudio = false,
    )

    private fun page(total: Int, vararg records: NativeHistoryRecord) =
        NativeListPage(total, records.toList())

    private fun records(start: Int, count: Int) =
        List(count) { index -> record("row-${start + index}", "detail-${start + index}") }

    private fun cacheWithOldDetail(): HistoryDetailCache {
        val cache = HistoryDetailCache()
        val generation = cache.beginPage(0)
        cache.admit(generation, 0, page(2, record("record-id", "old-detail")))
        return cache
    }

    @Test
    fun rejectedDeliveryCompletesThePortWithOneTerminalFailure() {
        var callbackCount = 0
        var failure: Throwable? = null

        GatewayHistoryPort(RejectingDeliveryGateway()).loadPage(0, HISTORY_PAGE_REQUEST_LIMIT) { result ->
            callbackCount++
            failure = result.exceptionOrNull()
        }

        assertEquals(1, callbackCount)
        assertEquals(HISTORY_REQUEST_TERMINATED_ERROR, failure?.message)

        val holder = HistoryStateHolder(GatewayHistoryPort(RejectingDeliveryGateway()))
        holder.dispatch(HistoryIntent.Start)
        assertEquals(
            HistoryListPhase.Error(0, HISTORY_REQUEST_TERMINATED_ERROR),
            holder.state.listPhase,
        )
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
    fun oversizedWirePageIsRejectedInsteadOfTruncated() {
        val items = JSONArray()
        repeat(HISTORY_HARD_PAGE_BOUND + 1) { index -> items.put(itemJson("row-$index")) }
        var failure: Throwable? = null

        GatewayHistoryPort(FixedPageGateway(JSONObject().put("total", HISTORY_HARD_PAGE_BOUND + 1).put("items", items)))
            .loadPage(0, HISTORY_PAGE_REQUEST_LIMIT) { result -> failure = result.exceptionOrNull() }

        assertTrue(failure is HistoryPageRejectedException)
        assertEquals("History page exceeds hard bound", failure?.message)
    }

    @Test
    fun invalidWireTotalIsRejectedAsANonRetryablePage() {
        var failure: Throwable? = null

        GatewayHistoryPort(FixedPageGateway(JSONObject().put("total", -1).put("items", JSONArray())))
            .loadPage(0, HISTORY_PAGE_REQUEST_LIMIT) { result -> failure = result.exceptionOrNull() }

        assertTrue(failure is HistoryPageRejectedException)
        assertEquals("Invalid history total", failure?.message)
    }

    @Test
    fun malformedWireItemIsRejectedAsANonRetryablePage() {
        val items = JSONArray().put(JSONObject())
        var failure: Throwable? = null

        GatewayHistoryPort(FixedPageGateway(JSONObject().put("total", 1).put("items", items)))
            .loadPage(0, HISTORY_PAGE_REQUEST_LIMIT) { result -> failure = result.exceptionOrNull() }

        assertTrue(failure is HistoryPageRejectedException)
        assertEquals("Invalid native history item", failure?.message)
    }

    @Test
    fun admissionRejectionIsTypedForThePresentationLayer() {
        val cache = HistoryDetailCache()
        val generation = cache.beginPage(0)

        val error = assertThrows(HistoryPageRejectedException::class.java) {
            cache.admit(generation, 0, page(2, record("duplicate", "first"), record("duplicate", "second")))
        }

        assertEquals("History page contains duplicate record identities", error.message)
    }

    @Test
    fun aggregateRecordBoundRejectsRepeatedPagingWithoutChangingTheCache() {
        val cache = HistoryDetailCache()
        val total = HISTORY_MAX_RETAINED_RECORDS + 1
        var offset = 0

        repeat(HISTORY_MAX_RETAINED_RECORDS / HISTORY_HARD_PAGE_BOUND) {
            val generation = cache.beginPage(offset)
            cache.admit(generation, offset, page(total, *records(offset, HISTORY_HARD_PAGE_BOUND).toTypedArray()))
            offset += HISTORY_HARD_PAGE_BOUND
        }

        val generation = cache.beginPage(offset)
        assertThrows(IllegalArgumentException::class.java) {
            cache.admit(generation, offset, page(total, record("row-$offset", "overflow")))
        }

        assertEquals("detail-0", cache.get("row-0")?.finalText)
        assertNull(cache.get("row-$offset"))
    }

    @Test
    fun aggregatePageBoundRejectsRepeatedPagingBeforeRecordBound() {
        val cache = HistoryDetailCache()
        val total = HISTORY_MAX_RETAINED_PAGES + 1
        var offset = 0

        repeat(HISTORY_MAX_RETAINED_PAGES) {
            val generation = cache.beginPage(offset)
            cache.admit(generation, offset, page(total, record("page-$offset", "final-page-$offset")))
            offset++
        }

        val generation = cache.beginPage(offset)
        assertThrows(IllegalArgumentException::class.java) {
            cache.admit(generation, offset, page(total, record("page-$offset", "final-page-$offset")))
        }

        assertNull(cache.get("page-$offset"))
        assertEquals("final-page-${offset - 1}", cache.get("page-${offset - 1}")?.finalText)
    }

    @Test
    fun aggregateByteBoundRejectsAnOversizedRecordWithoutAdmission() {
        val cache = HistoryDetailCache()
        val generation = cache.beginPage(0)
        val oversized = "x".repeat((HISTORY_MAX_RETAINED_BYTES / 2).toInt())

        assertThrows(IllegalArgumentException::class.java) {
            cache.admit(generation, 0, page(1, record("large", oversized)))
        }

        assertNull(cache.get("large"))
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
