package com.openless.app.mainui.compose.history

import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeScreenData
import org.json.JSONObject

/**
 * Existing native gateway adapter for the isolated History slice. The only wire
 * command here is the already-supported `get_history_page`; detail resolves from
 * the full DTOs retained in the typed page cache and does not invent a command.
 */
class GatewayHistoryPort(
    private val gateway: NativeUiGateway,
) : HistoryPort {
    private val cache = HistoryDetailCache()

    override fun loadPage(
        offset: Int,
        limit: Int,
        onResult: (Result<NativeListPage<NativeHistoryRecord>>) -> Unit,
    ): HistoryRequestHandle {
        require(offset >= 0) { "History offset must be non-negative" }
        require(limit in 1..HISTORY_HARD_PAGE_BOUND) { "History limit must be between 1 and 100" }
        val requestCacheToken = cache.beginPage(offset)
        val scope = gateway.openScope()
        val call = try {
            gateway.invoke(
                scope = scope,
                command = "get_history_page",
                args = JSONObject().put("offset", offset).put("limit", limit),
                decode = NativeScreenData::historyPage,
            ) { result ->
                try {
                    val admitted = result.mapCatching { page ->
                        cache.admit(requestCacheToken, offset, page)
                        page
                    }
                    onResult(admitted)
                } finally {
                    scope.close()
                }
            }
        } catch (error: Throwable) {
            cache.cancel(requestCacheToken)
            scope.close()
            throw error
        }
        return HistoryRequestHandle {
            cache.cancel(requestCacheToken)
            call.cancel()
            scope.close()
        }
    }

    override fun loadDetail(
        recordId: String,
        onResult: (Result<NativeHistoryRecord>) -> Unit,
    ): HistoryRequestHandle {
        require(recordId.isNotBlank()) { "History identity is required" }
        val record = cache.get(recordId)
        onResult(
            record?.let { Result.success(it) }
                ?: Result.failure(IllegalStateException("History detail is not in the loaded page cache")),
        )
        return HistoryRequestHandle { }
    }
}

/**
 * Admits only pages that satisfy the local bounded history contract. Admission
 * validates a candidate snapshot first, then commits it atomically so a rejected
 * page cannot overwrite a DTO already usable by the detail path.
 */
internal class HistoryDetailCache {
    private val lock = Any()
    private val records = LinkedHashMap<String, NativeHistoryRecord>()
    private var requestSequence = 0L
    private var activeRequestToken: Long? = null
    private var nextOffset = 0
    private var retainedPageCount = 0
    private var retainedBytes = 0L

    fun beginPage(offset: Int): Long = synchronized(lock) {
        require(offset >= 0) { "History offset must be non-negative" }
        requestSequence++
        requestSequence.also { activeRequestToken = it }
    }

    fun cancel(requestToken: Long) = synchronized(lock) {
        if (activeRequestToken == requestToken) activeRequestToken = null
    }

    fun admit(
        requestToken: Long,
        offset: Int,
        page: NativeListPage<NativeHistoryRecord>,
    ) = synchronized(lock) {
        if (activeRequestToken != requestToken) return@synchronized

        try {
            require(page.total >= 0) { "Invalid history total" }
            require(offset == 0 || offset == nextOffset) {
                "History page offset does not match cache"
            }
            require(offset <= page.total) { "History page offset exceeds total" }
            require(page.items.size <= HISTORY_HARD_PAGE_BOUND) { "History page exceeds hard bound" }
            require(page.items.size <= page.total - offset) {
                "History page contains more items than its total permits"
            }

            val candidate: LinkedHashMap<String, NativeHistoryRecord> = if (offset == 0) {
                LinkedHashMap()
            } else {
                LinkedHashMap(records)
            }
            val ids = page.items.map { it.id }
            require(ids.all { it.isNotBlank() }) { "History page contains a blank record identity" }
            require(ids.toSet().size == ids.size) {
                "History page contains duplicate record identities"
            }
            require(ids.none(candidate::containsKey)) {
                "History page repeats an accumulated record identity"
            }
            val candidateRecordCount = candidate.size + page.items.size
            require(candidateRecordCount <= page.total) {
                "History page total is smaller than accumulated rows"
            }
            val pageBytes = page.items.sumOf(NativeHistoryRecord::retainedByteSize)
            val candidatePageCount = if (offset == 0) 1 else retainedPageCount + 1
            val candidateBytes = if (offset == 0) pageBytes else retainedBytes + pageBytes
            require(candidateRecordCount <= HISTORY_MAX_RETAINED_RECORDS) {
                HISTORY_RETAINED_RECORD_BOUND_ERROR
            }
            require(candidatePageCount <= HISTORY_MAX_RETAINED_PAGES) {
                HISTORY_RETAINED_PAGE_BOUND_ERROR
            }
            require(candidateBytes <= HISTORY_MAX_RETAINED_BYTES) {
                HISTORY_RETAINED_BYTE_BOUND_ERROR
            }
            require(page.items.isNotEmpty() || offset >= page.total) {
                "Empty history page cannot advance before total"
            }

            page.items.forEach { candidate[it.id] = it }
            records.clear()
            records.putAll(candidate)
            retainedPageCount = candidatePageCount
            retainedBytes = candidateBytes
            nextOffset = offset + page.items.size
        } finally {
            if (activeRequestToken == requestToken) activeRequestToken = null
        }
    }

    fun get(recordId: String): NativeHistoryRecord? = synchronized(lock) { records[recordId] }
}
