package com.openless.app.mainui.compose.history

import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HistoryStateHolderTest {
    private class Handle : HistoryRequestHandle {
        var cancelled = false
        override fun cancel() {
            cancelled = true
        }
    }

    private data class PageRequest(
        val offset: Int,
        val limit: Int,
        val handle: Handle,
        val callback: (Result<NativeListPage<NativeHistoryRecord>>) -> Unit,
    )

    private data class DetailRequest(
        val id: String,
        val handle: Handle,
        val callback: (Result<NativeHistoryRecord>) -> Unit,
    )

    private class ControlledPort : HistoryPort {
        val pages = mutableListOf<PageRequest>()
        val details = mutableListOf<DetailRequest>()

        override fun loadPage(
            offset: Int,
            limit: Int,
            onResult: (Result<NativeListPage<NativeHistoryRecord>>) -> Unit,
        ): HistoryRequestHandle {
            val request = PageRequest(offset, limit, Handle(), onResult)
            pages += request
            return request.handle
        }

        override fun loadDetail(
            recordId: String,
            onResult: (Result<NativeHistoryRecord>) -> Unit,
        ): HistoryRequestHandle {
            val request = DetailRequest(recordId, Handle(), onResult)
            details += request
            return request.handle
        }

        fun replyPage(index: Int, page: NativeListPage<NativeHistoryRecord>) {
            pages[index].callback(Result.success(page))
        }

        fun failPage(index: Int, message: String) {
            pages[index].callback(Result.failure(IllegalStateException(message)))
        }

        fun failPage(index: Int, error: Throwable) {
            pages[index].callback(Result.failure(error))
        }

        fun replyDetail(index: Int, record: NativeHistoryRecord) {
            details[index].callback(Result.success(record))
        }
    }

    private fun record(
        id: String,
        finalText: String = "final-$id",
        raw: String = "raw-$id",
        audio: Boolean? = false,
    ) = NativeHistoryRecord(
        id = id,
        createdAt = "2026-12-11T00:00:00Z",
        raw = raw,
        finalText = finalText,
        hasAudio = audio,
    )

    private fun page(total: Int, vararg records: NativeHistoryRecord) =
        NativeListPage(total, records.toList())

    private fun records(start: Int, count: Int) =
        List(count) { index -> record("row-${start + index}") }

    @Test
    fun initialEmptyPageIsDistinctFromInitialLoading() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)

        holder.dispatch(HistoryIntent.Start)
        assertEquals(HistoryListPhase.InitialLoading, holder.state.listPhase)
        assertEquals(1, port.pages.size)
        assertEquals(HISTORY_PAGE_REQUEST_LIMIT, port.pages.single().limit)

        port.replyPage(0, page(0))

        assertEquals(HistoryListPhase.Empty, holder.state.listPhase)
        assertTrue(holder.state.items.isEmpty())
        assertEquals(0, holder.state.total)
        assertEquals(0, holder.state.nextOffset)
        assertFalse(holder.state.hasMore)
    }

    @Test
    fun loadedPagePreservesTotalAndRequestsTheNextOffsetWithoutSorting() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(75, record("b"), record("a")))

        assertEquals(listOf("b", "a"), holder.state.items.map { it.id })
        assertEquals(75, holder.state.total)
        assertEquals(2, holder.state.loaded)
        assertEquals(2, holder.state.nextOffset)
        assertTrue(holder.state.hasMore)

        holder.dispatch(HistoryIntent.LoadMore)
        assertEquals(2, port.pages.last().offset)
        assertEquals(HistoryListPhase.PageLoading(2), holder.state.listPhase)
        port.replyPage(1, page(75, record("c")))

        assertEquals(listOf("b", "a", "c"), holder.state.items.map { it.id })
        assertEquals(3, holder.state.loaded)
        assertEquals(3, holder.state.nextOffset)
        assertEquals(75, holder.state.total)
    }

    @Test
    fun theSamePageCannotBeDispatchedTwiceWhileItIsLoading() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(2, record("one")))

        holder.dispatch(HistoryIntent.LoadMore)
        holder.dispatch(HistoryIntent.LoadMore)

        assertEquals(2, port.pages.size)
        assertEquals(1, port.pages[1].offset)
    }

    @Test
    fun pageErrorKeepsRowsAndOffsetAndRetryUsesTheSamePage() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(2, record("one")))
        holder.dispatch(HistoryIntent.LoadMore)
        port.failPage(1, "page unavailable")

        assertEquals(listOf("one"), holder.state.items.map { it.id })
        assertEquals(1, holder.state.nextOffset)
        assertEquals(HistoryListPhase.Error(1, "page unavailable"), holder.state.listPhase)

        holder.dispatch(HistoryIntent.Retry)
        assertEquals(HistoryListPhase.Retrying(1), holder.state.listPhase)
        assertEquals(1, port.pages.last().offset)
        port.replyPage(2, page(2, record("two")))

        assertEquals(HistoryListPhase.Ready, holder.state.listPhase)
        assertEquals(listOf("one", "two"), holder.state.items.map { it.id })
        assertEquals(2, holder.state.nextOffset)
        assertFalse(holder.state.hasMore)
    }

    @Test
    fun impossiblePagesFailClosedWithoutChangingAccumulatedRows() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(2, record("one")))
        val before = holder.state
        holder.dispatch(HistoryIntent.LoadMore)
        port.replyPage(1, page(1, record("two")))

        assertEquals(before.items, holder.state.items)
        assertEquals(before.nextOffset, holder.state.nextOffset)
        assertEquals(
            HistoryListPhase.Error(1, "History page contains more items than its total permits", retryable = false),
            holder.state.listPhase,
        )

        holder.dispatch(HistoryIntent.Refresh)
        val tooLarge = List(HISTORY_HARD_PAGE_BOUND + 1) { record("row-$it") }
        port.pages.last().callback(Result.success(NativeListPage(tooLarge.size, tooLarge)))
        assertEquals(
            HistoryListPhase.Error(0, "History page exceeds hard bound", retryable = false),
            holder.state.listPhase,
        )
        assertTrue(holder.state.items.isEmpty())
    }

    @Test
    fun aggregateStateBoundFailsClosedWithoutGrowingRows() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        val total = HISTORY_MAX_RETAINED_RECORDS + 1
        val pageSize = HISTORY_HARD_PAGE_BOUND
        var offset = 0

        holder.dispatch(HistoryIntent.Start)
        repeat(HISTORY_MAX_RETAINED_RECORDS / pageSize) { pageIndex ->
            if (pageIndex > 0) holder.dispatch(HistoryIntent.LoadMore)
            port.replyPage(pageIndex, page(total, *records(offset, pageSize).toTypedArray()))
            offset += pageSize
        }

        val before = holder.state.items
        holder.dispatch(HistoryIntent.LoadMore)
        port.replyPage(HISTORY_MAX_RETAINED_RECORDS / pageSize, page(total, record("row-$offset")))

        assertEquals(before, holder.state.items)
        assertEquals(offset, holder.state.nextOffset)
        assertEquals(
            HistoryListPhase.Error(offset, HISTORY_RETAINED_RECORD_BOUND_ERROR, retryable = false),
            holder.state.listPhase,
        )

        // The bound cannot be lifted by repeating the same request.
        holder.dispatch(HistoryIntent.Retry)
        assertEquals(offset, holder.state.nextOffset)
        assertEquals(
            HistoryListPhase.Error(offset, HISTORY_RETAINED_RECORD_BOUND_ERROR, retryable = false),
            holder.state.listPhase,
        )
    }

    @Test
    fun duplicateAndNegativeTotalRepliesAreRejected() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(2, record("same"), record("same")))
        assertEquals(
            HistoryListPhase.Error(0, "History page contains duplicate record identities", retryable = false),
            holder.state.listPhase,
        )

        holder.dispatch(HistoryIntent.Refresh)
        port.replyPage(1, page(-1))
        assertEquals(
            HistoryListPhase.Error(0, "Invalid history total", retryable = false),
            holder.state.listPhase,
        )
    }

    @Test
    fun rejectedPortPageIsNotRetriedAndKeepsAccumulatedRows() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(2, record("one")))
        holder.dispatch(HistoryIntent.LoadMore)
        port.failPage(1, HistoryPageRejectedException(HISTORY_RETAINED_PAGE_BOUND_ERROR))

        assertEquals(listOf("one"), holder.state.items.map { it.id })
        assertEquals(
            HistoryListPhase.Error(1, HISTORY_RETAINED_PAGE_BOUND_ERROR, retryable = false),
            holder.state.listPhase,
        )

        val requestsBefore = port.pages.size
        holder.dispatch(HistoryIntent.Retry)
        assertEquals(requestsBefore, port.pages.size)
        assertEquals(
            HistoryListPhase.Error(1, HISTORY_RETAINED_PAGE_BOUND_ERROR, retryable = false),
            holder.state.listPhase,
        )
    }

    @Test
    fun stalePageReplyAfterRefreshCannotOverwriteTheNewGeneration() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        val oldRequest = port.pages[0]
        holder.dispatch(HistoryIntent.Refresh)
        assertEquals(2, port.pages.size)
        assertTrue(oldRequest.handle.cancelled)

        oldRequest.callback(Result.success(page(1, record("stale"))))
        assertTrue(holder.state.items.isEmpty())
        assertEquals(HistoryListPhase.InitialLoading, holder.state.listPhase)

        port.replyPage(1, page(1, record("fresh")))
        assertEquals(listOf("fresh"), holder.state.items.map { it.id })
    }

    @Test
    fun restoringAnIdOnALaterPageWalksForwardUntilItIsFound() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(3, record("a"), record("b")))

        holder.dispatch(HistoryIntent.Restore(HistoryRestoration("history", 9L, "c")))
        assertEquals(2, port.pages.size)
        assertEquals(0, port.pages.last().offset)
        port.replyPage(1, page(3, record("a"), record("b")))

        // The saved selection was not on the first page, so the same bounded walk
        // continues instead of dropping the restoration intent.
        assertEquals(3, port.pages.size)
        assertEquals(2, port.pages.last().offset)
        assertEquals(HistoryListPhase.PageLoading(2), holder.state.listPhase)

        port.replyPage(2, page(3, record("c")))
        assertEquals("c", holder.state.selectedDetailId)
        assertEquals(HistoryDetailPhase.Loading("c"), holder.state.detail)
        assertEquals(1, port.details.size)
    }

    @Test
    fun staleDetailReplyAfterNewRouteCannotRestoreAnOldSelectedRecord() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(1, record("old")))
        holder.dispatch(HistoryIntent.SelectRecord("old"))
        assertEquals(1, port.details.size)

        holder.dispatch(HistoryIntent.RouteActivated("history", 2L))
        port.replyDetail(0, record("old", finalText = "stale detail"))

        assertNull(holder.state.selectedDetailId)
        assertEquals(HistoryDetailPhase.Closed, holder.state.detail)
        assertTrue(holder.state.items.isEmpty())
        assertEquals(HistoryListPhase.InitialLoading, holder.state.listPhase)
    }

    @Test
    fun detailPreservesFullTextsAndCopyUsesTypedEffectOnlyForNonEmptyValue() {
        val port = ControlledPort()
        val effects = mutableListOf<HistoryEffect>()
        val holder = HistoryStateHolder(port, effectSink = HistoryEffectSink(effects::add))
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(1, record("id", finalText = "short", raw = "full raw", audio = true)))
        holder.dispatch(HistoryIntent.SelectRecord("id"))
        port.replyDetail(0, record("id", finalText = "full final", raw = "full raw", audio = true))

        val detail = (holder.state.detail as HistoryDetailPhase.Ready).value
        assertEquals("full final", detail.finalText)
        assertEquals("full raw", detail.raw)
        assertEquals(HistoryAudioAvailability.PRESENT, detail.audio.availability)

        holder.dispatch(HistoryIntent.CopyDetail)
        assertEquals(listOf(HistoryEffect.CopyDetailResult("id", "full final")), effects)
    }

    @Test
    fun emptyDetailDoesNotEmitClipboardEffectAndBackClosesBeforeNavigation() {
        val port = ControlledPort()
        val effects = mutableListOf<HistoryEffect>()
        val holder = HistoryStateHolder(port, effectSink = HistoryEffectSink(effects::add))
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(1, record("id", finalText = "", raw = "", audio = null)))
        holder.dispatch(HistoryIntent.SelectRecord("id"))
        port.replyDetail(0, record("id", finalText = "", raw = "", audio = null))

        val detail = (holder.state.detail as HistoryDetailPhase.Ready).value
        assertEquals("", detail.displayText)
        assertEquals(HistoryAudioAvailability.UNKNOWN, detail.audio.availability)
        holder.dispatch(HistoryIntent.CopyDetail)
        assertTrue(effects.isEmpty())

        holder.dispatch(HistoryIntent.Back)
        assertEquals(HistoryDetailPhase.Closed, holder.state.detail)
        assertNull(holder.state.selectedDetailId)
        assertTrue(effects.isEmpty())
        holder.dispatch(HistoryIntent.Back)
        assertEquals(listOf(HistoryEffect.NavigateBack), effects)
    }

    @Test
    fun triStateAudioMappingNeverCollapsesUnknownIntoAbsent() {
        assertEquals(HistoryAudioAvailability.PRESENT, HistoryAudioState(true).availability)
        assertEquals(HistoryAudioAvailability.ABSENT, HistoryAudioState(false).availability)
        assertEquals(HistoryAudioAvailability.UNKNOWN, HistoryAudioState(null).availability)
        assertFalse(HistoryAudioState(true).playbackAvailable)
        assertFalse(HistoryAudioState(false).exportAvailable)
        assertFalse(HistoryAudioState(null).reprocessAvailable)
    }

    @Test
    fun previewUsesExactlyTwoHundredCodePointsWithoutMutatingFullText() {
        val original = "a".repeat(199) + "😀" + "suffix"
        val record = HistoryRecordUi("id", "now", original, "", null)

        assertEquals(200, record.preview.codePointCount(0, record.preview.length))
        assertTrue(record.preview.endsWith("😀"))
        assertEquals(original, record.raw)
        assertEquals("", HistoryTextPolicy.preview("", ""))
    }

    @Test
    fun restoringAnUnknownSelectedIdCannotReuseAStaleDetail() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(1, record("known")))
        holder.dispatch(HistoryIntent.Restore(HistoryRestoration("history", 4L, "missing")))

        assertNull(holder.state.selectedDetailId)
        assertEquals(HistoryDetailPhase.Closed, holder.state.detail)
        assertEquals(4L, holder.state.routeInstance)
    }

    @Test
    fun restoringASelectedIdWaitsForTheFreshPageBeforeOpeningDetail() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        port.replyPage(0, page(1, record("old")))

        holder.dispatch(HistoryIntent.Restore(HistoryRestoration("history", 5L, "known")))
        assertNull(holder.state.selectedDetailId)
        assertEquals(HistoryListPhase.InitialLoading, holder.state.listPhase)
        assertEquals(2, port.pages.size)

        port.replyPage(1, page(1, record("known")))
        assertEquals("known", holder.state.selectedDetailId)
        assertEquals(HistoryDetailPhase.Loading("known"), holder.state.detail)
        assertEquals(1, port.details.size)
    }

    @Test
    fun backClosingRestoredPendingDetailCancelsLaterResurrection() {
        val port = ControlledPort()
        val holder = HistoryStateHolder(port)
        holder.dispatch(HistoryIntent.Start)
        holder.dispatch(HistoryIntent.Restore(HistoryRestoration("history", 6L, "later")))
        assertEquals(HistoryListPhase.InitialLoading, holder.state.listPhase)

        holder.dispatch(HistoryIntent.Back)
        port.replyPage(1, page(2, record("later"), record("other")))

        assertNull(holder.state.selectedDetailId)
        assertEquals(HistoryDetailPhase.Closed, holder.state.detail)
        assertTrue(port.details.isEmpty())
    }
}
