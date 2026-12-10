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
    private val cache = LinkedHashMap<String, NativeHistoryRecord>()
    private var cacheGeneration = 0L

    override fun loadPage(
        offset: Int,
        limit: Int,
        onResult: (Result<NativeListPage<NativeHistoryRecord>>) -> Unit,
    ): HistoryRequestHandle {
        require(offset >= 0) { "History offset must be non-negative" }
        require(limit in 1..HISTORY_HARD_PAGE_BOUND) { "History limit must be between 1 and 100" }
        val requestCacheGeneration = synchronized(cache) {
            if (offset == 0) {
                cache.clear()
                cacheGeneration++
            }
            cacheGeneration
        }
        val scope = gateway.openScope()
        val call = try {
            gateway.invoke(
                scope = scope,
                command = "get_history_page",
                args = JSONObject().put("offset", offset).put("limit", limit),
                decode = NativeScreenData::historyPage,
            ) { result ->
                try {
                    result.onSuccess { page ->
                        synchronized(cache) {
                            if (requestCacheGeneration == cacheGeneration) {
                                page.items.forEach { cache[it.id] = it }
                            }
                        }
                    }
                    onResult(result)
                } finally {
                    scope.close()
                }
            }
        } catch (error: Throwable) {
            scope.close()
            throw error
        }
        return HistoryRequestHandle {
            call.cancel()
            scope.close()
        }
    }

    override fun loadDetail(
        recordId: String,
        onResult: (Result<NativeHistoryRecord>) -> Unit,
    ): HistoryRequestHandle {
        require(recordId.isNotBlank()) { "History identity is required" }
        val record = synchronized(cache) { cache[recordId] }
        onResult(
            record?.let { Result.success(it) }
                ?: Result.failure(IllegalStateException("History detail is not in the loaded page cache")),
        )
        return HistoryRequestHandle { }
    }
}
