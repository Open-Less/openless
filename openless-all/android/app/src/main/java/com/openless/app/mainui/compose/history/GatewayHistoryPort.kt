package com.openless.app.mainui.compose.history

import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeScreenData
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

internal const val HISTORY_REQUEST_TERMINATED_ERROR = "History request terminated before result delivery"

/**
 * Strict wire decode for one history page. The shared display decoder truncates an
 * oversized array to its first 100 rows; here an over-long or inconsistent page must
 * fail closed instead of being silently shortened, and every deterministic decode
 * defect must reach the presentation layer as a non-retryable rejection.
 *
 * Required fields are checked explicitly: Android's `org.json.JSONException` is a
 * checked `Exception`, so relying on a `RuntimeException` catch would let malformed
 * items escape classification on the product runtime.
 */
private fun strictHistoryPage(value: Any): NativeListPage<NativeHistoryRecord> {
    try {
        val page = value as? JSONObject ?: error("Invalid native history page")
        val total = if (page.isNull("total")) error("Invalid history total") else page.getInt("total")
        val items: JSONArray = page.optJSONArray("items") ?: error("Invalid native history page")
        check(total >= 0) { "Invalid history total" }
        check(items.length() <= HISTORY_HARD_PAGE_BOUND) { "History page exceeds hard bound" }
        check(items.length() <= total) { "History page contains more items than its total permits" }
        for (index in 0 until items.length()) {
            val item = items.optJSONObject(index) ?: error("Invalid native history item")
            check(
                !item.isNull("id") && !item.isNull("createdAt") &&
                    !item.isNull("rawTranscript") && !item.isNull("finalText")
            ) { "Invalid native history item" }
        }
        return NativeScreenData.historyPage(value)
    } catch (error: HistoryPageRejectedException) {
        throw error
    } catch (error: Exception) {
        throw HistoryPageRejectedException(error.message ?: "Invalid history page")
    }
}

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
        val cleanupDone = AtomicBoolean(false)
        val callbackLock = Any()
        var callbackSettled = false
        var cancellationRequested = false
        fun cleanup() {
            if (cleanupDone.compareAndSet(false, true)) {
                cache.cancel(requestCacheToken)
                scope.close()
            }
        }
        fun deliver(result: Result<NativeListPage<NativeHistoryRecord>>) {
            val shouldDeliver = synchronized(callbackLock) {
                if (callbackSettled || cancellationRequested) false
                else { callbackSettled = true; true }
            }
            if (shouldDeliver) {
                cleanup()
                onResult(result)
            } else {
                cleanup()
            }
        }
        val call = try {
            gateway.invoke(
                scope = scope,
                command = "get_history_page",
                args = JSONObject().put("offset", offset).put("limit", limit),
                decode = { value -> strictHistoryPage(value) },
            ) { result ->
                val admitted = result.mapCatching { page ->
                    cache.admit(requestCacheToken, offset, page)
                    page
                }
                deliver(admitted)
            }
        } catch (error: Throwable) {
            cleanup()
            throw error
        }
        call.addTerminalListener {
            val shouldDeliver = synchronized(callbackLock) {
                if (callbackSettled || cancellationRequested) false
                else { callbackSettled = true; true }
            }
            if (shouldDeliver) {
                cleanup()
                onResult(Result.failure(IllegalStateException(HISTORY_REQUEST_TERMINATED_ERROR)))
            } else {
                cleanup()
            }
        }
        return HistoryRequestHandle {
            synchronized(callbackLock) { cancellationRequested = true }
            cleanup()
            call.cancel()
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
            val admission = try {
                validate(offset, page)
            } catch (error: HistoryPageRejectedException) {
                throw error
            } catch (error: IllegalArgumentException) {
                // Admission rejects a deterministic contract violation; the caller
                // must be able to distinguish it from a transport failure.
                throw HistoryPageRejectedException(error.message ?: "History page rejected")
            }

            records.clear()
            records.putAll(admission.records)
            retainedPageCount = admission.pageCount
            retainedBytes = admission.bytes
            nextOffset = admission.nextOffset
        } finally {
            if (activeRequestToken == requestToken) activeRequestToken = null
        }
    }

    private class Admission(
        val records: LinkedHashMap<String, NativeHistoryRecord>,
        val pageCount: Int,
        val bytes: Long,
        val nextOffset: Int,
    )

    /** Validates one candidate snapshot completely before the cache mutates anything. */
    private fun validate(offset: Int, page: NativeListPage<NativeHistoryRecord>): Admission {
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
        return Admission(candidate, candidatePageCount, candidateBytes, offset + page.items.size)
    }

    fun get(recordId: String): NativeHistoryRecord? = synchronized(lock) { records[recordId] }
}
