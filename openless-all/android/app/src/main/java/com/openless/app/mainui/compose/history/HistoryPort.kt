package com.openless.app.mainui.compose.history

import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage

/**
 * Typed history capability seam. Implementations own NativeUiGateway/JSON/JNI;
 * this presentation package never receives command names or wire payloads.
 */
interface HistoryPort {
    /** Requests one existing `get_history_page` page with the supplied offset/limit. */
    fun loadPage(
        offset: Int,
        limit: Int,
        onResult: (Result<NativeListPage<NativeHistoryRecord>>) -> Unit,
    ): HistoryRequestHandle

    /**
     * Resolves a full existing history DTO for a loaded identity. This is a
     * presentation seam, not a new native command; a host may resolve it from
     * its typed page/cache adapter.
     */
    fun loadDetail(
        recordId: String,
        onResult: (Result<NativeHistoryRecord>) -> Unit,
    ): HistoryRequestHandle
}

fun interface HistoryRequestHandle {
    fun cancel()
}
