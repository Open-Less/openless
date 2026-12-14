package com.openless.app.mainui.compose.history

import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException

/**
 * Reducer/state holder for the isolated History presentation slice.
 *
 * The port is typed, and every asynchronous reply is admitted only when both
 * its page-generation fence and request identity still match the active route.
 */
class HistoryStateHolder(
    private val port: HistoryPort,
    private val stateSink: HistoryStateSink = HistoryStateSink { },
    private val effectSink: HistoryEffectSink = HistoryEffectSink { },
    private val uiExecutor: Executor = Executor { command -> command.run() },
) : AutoCloseable {
    var state: HistoryUiState = HistoryUiState()
        private set

    private var active = false
    private var disposed = false
    private var pageGeneration = 0L
    private var requestSequence = 0L
    private var activePage: PageRequest? = null
    private var activeDetail: DetailRequest? = null
    private var pendingRestoredDetailId: String? = null
    private var retainedPageCount = 0
    private var retainedBytes = 0L

    fun dispatch(intent: HistoryIntent) {
        if (disposed && intent !is HistoryIntent.Stop) return
        when (intent) {
            HistoryIntent.Start -> start()
            HistoryIntent.Stop -> stop()
            HistoryIntent.Refresh -> if (active) refresh()
            HistoryIntent.Retry -> if (active) retry()
            HistoryIntent.LoadMore -> if (active) loadMore()
            is HistoryIntent.RouteActivated -> routeActivated(intent)
            is HistoryIntent.SelectRecord -> if (active) selectRecord(intent.recordId)
            HistoryIntent.CopyDetail -> copyDetail()
            HistoryIntent.CloseDetail -> closeDetail()
            HistoryIntent.Back -> back()
            is HistoryIntent.Restore -> restore(intent.value)
        }
    }

    fun saveRestoration(): HistoryRestoration = HistoryRestoration(
        routeKey = state.routeKey,
        routeInstance = state.routeInstance,
        selectedDetailId = state.selectedDetailId,
    )

    override fun close() {
        if (disposed) return
        active = false
        pageGeneration++
        cancelRequests()
        publish(state.copy(
            activeRequestGeneration = null,
            selectedDetailId = null,
            detail = HistoryDetailPhase.Closed,
        ))
        disposed = true
    }

    private fun start() {
        if (disposed || active) return
        active = true
        pageGeneration++
        cancelRequests()
        resetRetainedBudget()
        publish(blankPageState(HistoryListPhase.InitialLoading))
        requestPage(offset = 0, phase = HistoryListPhase.InitialLoading)
    }

    private fun stop() {
        if (!active) return
        active = false
        pageGeneration++
        cancelRequests()
        val phase = when {
            state.items.isEmpty() && state.listPhase !is HistoryListPhase.Error ->
                HistoryListPhase.InitialLoading
            state.items.isEmpty() -> state.listPhase
            else -> HistoryListPhase.Ready
        }
        publish(state.copy(
            listPhase = phase,
            activeRequestGeneration = null,
            selectedDetailId = null,
            detail = HistoryDetailPhase.Closed,
        ))
    }

    private fun routeActivated(intent: HistoryIntent.RouteActivated) {
        if (state.routeKey == intent.routeKey && state.routeInstance == intent.routeInstance) return
        pageGeneration++
        pendingRestoredDetailId = null
        cancelRequests()
        resetRetainedBudget()
        publish(HistoryUiState(
            routeKey = intent.routeKey,
            routeInstance = intent.routeInstance,
            listPhase = HistoryListPhase.InitialLoading,
        ))
        if (active) requestPage(offset = 0, phase = HistoryListPhase.InitialLoading)
    }

    private fun refresh() {
        pageGeneration++
        pendingRestoredDetailId = null
        cancelRequests()
        resetRetainedBudget()
        publish(blankPageState(HistoryListPhase.InitialLoading))
        requestPage(offset = 0, phase = HistoryListPhase.InitialLoading)
    }

    private fun retry() {
        val error = state.listPhase as? HistoryListPhase.Error ?: return
        // A deterministic contract violation cannot be fixed by repeating the same request.
        if (!error.retryable) return
        pageGeneration++
        cancelRequests()
        publish(state.copy(
            listPhase = HistoryListPhase.Retrying(error.offset),
            activeRequestGeneration = null,
            selectedDetailId = null,
            detail = HistoryDetailPhase.Closed,
        ))
        requestPage(offset = error.offset, phase = HistoryListPhase.Retrying(error.offset))
    }

    private fun loadMore() {
        if (state.listPhase !is HistoryListPhase.Ready || !state.hasMore) return
        if (activePage != null) return
        requestPage(offset = state.nextOffset, phase = HistoryListPhase.PageLoading(state.nextOffset))
    }

    private fun selectRecord(recordId: String) {
        if (recordId.isBlank()) return
        if (state.items.none { it.id == recordId }) return
        pendingRestoredDetailId = null
        val currentDetail = state.detail
        if (state.selectedDetailId == recordId && currentDetail is HistoryDetailPhase.Loading &&
            activeDetail?.recordId == recordId
        ) return
        if (state.selectedDetailId == recordId && currentDetail is HistoryDetailPhase.Ready &&
            currentDetail.value.id == recordId
        ) return

        cancelDetailRequest()
        val request = DetailRequest(
            pageGeneration = pageGeneration,
            recordId = recordId,
            token = nextRequestToken(),
        )
        activeDetail = request
        publish(state.copy(
            activeRequestGeneration = request.token,
            selectedDetailId = recordId,
            detail = HistoryDetailPhase.Loading(recordId),
        ))
        try {
            val handle = port.loadDetail(recordId) { result ->
                deliver { completeDetail(request, result) }
            }
            if (activeDetail === request) {
                request.handle = handle
            } else {
                runCatching { handle.cancel() }
            }
        } catch (error: Throwable) {
            completeDetail(request, Result.failure(error))
        }
    }

    private fun copyDetail() {
        val detail = (state.detail as? HistoryDetailPhase.Ready)?.value ?: return
        val text = detail.displayText
        if (text.isNotEmpty()) {
            effectSink.onEffect(HistoryEffect.CopyDetailResult(detail.id, text))
        }
    }

    private fun closeDetail() {
        pendingRestoredDetailId = null
        if (state.selectedDetailId == null && state.detail is HistoryDetailPhase.Closed) return
        cancelDetailRequest()
        publish(state.copy(
            activeRequestGeneration = currentRequestToken(),
            selectedDetailId = null,
            detail = HistoryDetailPhase.Closed,
        ))
    }

    private fun back() {
        if (state.selectedDetailId != null || state.detail !is HistoryDetailPhase.Closed ||
            pendingRestoredDetailId != null
        ) {
            closeDetail()
        } else {
            effectSink.onEffect(HistoryEffect.NavigateBack)
        }
    }

    private fun restore(value: HistoryRestoration) {
        pageGeneration++
        pendingRestoredDetailId = value.selectedDetailId?.takeIf { it.isNotBlank() }
        cancelRequests()
        resetRetainedBudget()
        publish(HistoryUiState(
            routeKey = value.routeKey,
            routeInstance = value.routeInstance,
        ))
        if (active) {
            requestPage(offset = 0, phase = HistoryListPhase.InitialLoading)
        }
    }

    private fun requestPage(offset: Int, phase: HistoryListPhase) {
        if (!active || disposed) return
        if (offset < 0 || activePage?.offset == offset) return
        val request = PageRequest(
            pageGeneration = pageGeneration,
            offset = offset,
            token = nextRequestToken(),
        )
        activePage = request
        publish(state.copy(listPhase = phase, activeRequestGeneration = request.token))
        try {
            val handle = port.loadPage(offset, HISTORY_PAGE_REQUEST_LIMIT) { result ->
                deliver { completePage(request, result) }
            }
            if (activePage === request) {
                request.handle = handle
            } else {
                runCatching { handle.cancel() }
            }
        } catch (error: Throwable) {
            completePage(request, Result.failure(error))
        }
    }

    private fun completePage(
        request: PageRequest,
        result: Result<NativeListPage<NativeHistoryRecord>>,
    ) {
        if (!isCurrent(request)) return
        activePage = null
        result.fold(
            onSuccess = { page ->
                val admission = runCatching { validatePage(request, page) }
                    .getOrElse { error ->
                        // A rejected page is a deterministic contract violation for this
                        // request; repeating it unchanged cannot succeed.
                        publishPageError(request.offset, errorMessage(error), retryable = false)
                        return
                    }
                val appended = admission.records
                val merged = state.items + appended
                val nextOffset = request.offset + appended.size
                retainedPageCount = admission.pageCount
                retainedBytes = admission.bytes
                publish(state.copy(
                    listPhase = if (merged.isEmpty()) {
                        HistoryListPhase.Empty
                    } else {
                        HistoryListPhase.Ready
                    },
                    items = merged,
                    total = page.total,
                    loaded = merged.size,
                    nextOffset = nextOffset,
                    hasMore = nextOffset < page.total,
                    activeRequestGeneration = currentRequestToken(),
                ))
                val pendingId = pendingRestoredDetailId
                if (pendingId != null && merged.any { it.id == pendingId }) {
                    pendingRestoredDetailId = null
                    selectRecord(pendingId)
                } else if (pendingId != null && hasMoreFor(page.total, nextOffset)) {
                    // The restored selection lives on a later page. Continue the same
                    // bounded page walk instead of leaving the intent unresolved.
                    requestPage(offset = nextOffset, phase = HistoryListPhase.PageLoading(nextOffset))
                } else {
                    pendingRestoredDetailId = null
                }
            },
            onFailure = { error ->
                // Admission rejections are deterministic for this request; port or
                // transport failures stay retryable.
                publishPageError(
                    request.offset,
                    errorMessage(error),
                    retryable = error !is HistoryPageRejectedException,
                )
            },
        )
    }

    private fun validatePage(
        request: PageRequest,
        page: NativeListPage<NativeHistoryRecord>,
    ): PageAdmission {
        require(page.total >= 0) { "Invalid history total" }
        require(request.offset == state.nextOffset) { "History page offset does not match state" }
        require(request.offset <= page.total) { "History page offset exceeds total" }
        require(page.items.size <= HISTORY_HARD_PAGE_BOUND) { "History page exceeds hard bound" }
        require(page.items.size <= page.total - request.offset) {
            "History page contains more items than its total permits"
        }
        val appended = page.toHistoryRecords()
        require(appended.all { it.id.isNotBlank() }) { "History page contains a blank record identity" }
        require(appended.map { it.id }.toSet().size == appended.size) {
            "History page contains duplicate record identities"
        }
        require(appended.none { candidate -> state.items.any { it.id == candidate.id } }) {
            "History page repeats an accumulated record identity"
        }
        val candidateRecordCount = if (request.offset == 0) {
            appended.size
        } else {
            state.items.size + appended.size
        }
        require(candidateRecordCount <= page.total) {
            "History page total is smaller than accumulated rows"
        }
        val pageBytes = appended.sumOf(HistoryRecordUi::retainedByteSize)
        val candidatePageCount = if (request.offset == 0) 1 else retainedPageCount + 1
        val candidateBytes = if (request.offset == 0) pageBytes else retainedBytes + pageBytes
        require(candidateRecordCount <= HISTORY_MAX_RETAINED_RECORDS) {
            HISTORY_RETAINED_RECORD_BOUND_ERROR
        }
        require(candidatePageCount <= HISTORY_MAX_RETAINED_PAGES) {
            HISTORY_RETAINED_PAGE_BOUND_ERROR
        }
        require(candidateBytes <= HISTORY_MAX_RETAINED_BYTES) {
            HISTORY_RETAINED_BYTE_BOUND_ERROR
        }
        require(appended.isNotEmpty() || request.offset >= page.total) {
            "Empty history page cannot advance before total"
        }
        return PageAdmission(appended, candidatePageCount, candidateBytes)
    }

    private fun completeDetail(request: DetailRequest, result: Result<NativeHistoryRecord>) {
        if (!isCurrent(request)) return
        activeDetail = null
        result.fold(
            onSuccess = { record ->
                val value = runCatching {
                    require(record.id == request.recordId) { "History detail identity mismatch" }
                    require(record.id.isNotBlank()) { "History detail identity is blank" }
                    HistoryDetailUi.fromNative(record)
                }.getOrElse { error ->
                    publishDetailError(request.recordId, errorMessage(error))
                    return
                }
                publish(state.copy(
                    activeRequestGeneration = currentRequestToken(),
                    selectedDetailId = request.recordId,
                    detail = HistoryDetailPhase.Ready(value),
                ))
            },
            onFailure = { publishDetailError(request.recordId, errorMessage(it)) },
        )
    }

    private fun publishPageError(offset: Int, message: String, retryable: Boolean = true) {
        // A deterministic rejection ends the pending restoration attempt; a retryable
        // failure keeps it so the retried page can still resolve the saved selection.
        if (!retryable) pendingRestoredDetailId = null
        // Existing rows remain intact. Offset/total are not advanced.
        publish(state.copy(
            listPhase = HistoryListPhase.Error(offset, message, retryable),
            activeRequestGeneration = currentRequestToken(),
        ))
    }

    private fun publishDetailError(recordId: String, message: String) {
        publish(state.copy(
            activeRequestGeneration = currentRequestToken(),
            selectedDetailId = recordId,
            detail = HistoryDetailPhase.Error(recordId, message),
        ))
    }

    private fun cancelRequests() {
        val page = activePage
        val detail = activeDetail
        activePage = null
        activeDetail = null
        runCatching { page?.handle?.cancel() }
        runCatching { detail?.handle?.cancel() }
    }

    private fun cancelDetailRequest() {
        val detail = activeDetail
        activeDetail = null
        runCatching { detail?.handle?.cancel() }
    }

    private fun blankPageState(phase: HistoryListPhase): HistoryUiState = state.copy(
        listPhase = phase,
        items = emptyList(),
        total = 0,
        loaded = 0,
        nextOffset = 0,
        hasMore = false,
        activeRequestGeneration = null,
        selectedDetailId = null,
        detail = HistoryDetailPhase.Closed,
    )

    private fun resetRetainedBudget() {
        retainedPageCount = 0
        retainedBytes = 0L
    }

    private fun currentRequestToken(): Long? = activePage?.token ?: activeDetail?.token

    private fun hasMoreFor(total: Int, nextOffset: Int): Boolean = nextOffset < total

    private fun nextRequestToken(): Long {
        requestSequence++
        return requestSequence
    }

    private fun isCurrent(request: PageRequest): Boolean =
        active && !disposed && activePage === request && request.pageGeneration == pageGeneration

    private fun isCurrent(request: DetailRequest): Boolean =
        active && !disposed && activeDetail === request && request.pageGeneration == pageGeneration

    private fun deliver(block: () -> Unit) {
        try {
            uiExecutor.execute(block)
        } catch (_: RejectedExecutionException) {
            // A rejected UI executor is a terminal presentation failure; run
            // the fenced reducer once rather than leaving a loading state stuck.
            block()
        }
    }

    private fun publish(next: HistoryUiState) {
        if (disposed) return
        state = next
        stateSink.onStateChanged(next)
    }

    private fun errorMessage(error: Throwable): String =
        error.message?.trim()?.take(240)?.ifEmpty { null }
            ?: error::class.simpleName
            ?: "History operation failed"

    private class PageRequest(
        val pageGeneration: Long,
        val offset: Int,
        val token: Long,
        var handle: HistoryRequestHandle? = null,
    )

    private data class PageAdmission(
        val records: List<HistoryRecordUi>,
        val pageCount: Int,
        val bytes: Long,
    )

    private class DetailRequest(
        val pageGeneration: Long,
        val recordId: String,
        val token: Long,
        var handle: HistoryRequestHandle? = null,
    )
}
