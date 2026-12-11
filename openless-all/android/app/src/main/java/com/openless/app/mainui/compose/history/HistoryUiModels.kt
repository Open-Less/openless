package com.openless.app.mainui.compose.history

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.screens.NativeHistoryRecord
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeScreenData
import java.util.Collections

const val HISTORY_PAGE_REQUEST_LIMIT = 50
const val HISTORY_HARD_PAGE_BOUND = 100
const val HISTORY_MAX_RETAINED_RECORDS = 500
const val HISTORY_MAX_RETAINED_PAGES = 10
const val HISTORY_MAX_RETAINED_BYTES = 1_048_576L
const val HISTORY_PREVIEW_CODE_POINT_LIMIT = 200
const val HISTORY_RETAINED_RECORD_BOUND_ERROR = "History retained record bound exceeded"
const val HISTORY_RETAINED_PAGE_BOUND_ERROR = "History retained page bound exceeded"
const val HISTORY_RETAINED_BYTE_BOUND_ERROR = "History retained byte bound exceeded"

/**
 * The existing Android history wire contract is page-based. The UI deliberately
 * requests 50 records while retaining a defensive hard bound of 100 records.
 */
object HistoryTextPolicy {
    fun displayText(finalText: String, raw: String): String = finalText.ifBlank { raw }

    /**
     * Preview uses the existing 200 Unicode code-point policy. It is not a
     * grapheme-cluster boundary guarantee.
     */
    fun preview(finalText: String, raw: String): String =
        NativeScreenData.preview(displayText(finalText, raw), HISTORY_PREVIEW_CODE_POINT_LIMIT)
}

enum class HistoryAudioAvailability {
    PRESENT,
    ABSENT,
    UNKNOWN,
}

@Immutable
data class HistoryAudioState(val hasAudio: Boolean?) {
    val availability: HistoryAudioAvailability
        get() = when (hasAudio) {
            true -> HistoryAudioAvailability.PRESENT
            false -> HistoryAudioAvailability.ABSENT
            null -> HistoryAudioAvailability.UNKNOWN
        }

    // This slice presents the truthful capability status; no audio command is
    // invented here and all three actions remain unavailable to the host.
    val playbackAvailable: Boolean get() = false
    val exportAvailable: Boolean get() = false
    val reprocessAvailable: Boolean get() = false
}

@Immutable
data class HistoryRecordUi(
    val id: String,
    val createdAt: String,
    val raw: String,
    val finalText: String,
    val hasAudio: Boolean?,
) {
    val displayText: String get() = HistoryTextPolicy.displayText(finalText, raw)
    val preview: String get() = HistoryTextPolicy.preview(finalText, raw)
    val audio: HistoryAudioState get() = HistoryAudioState(hasAudio)

    companion object {
        fun fromNative(record: NativeHistoryRecord): HistoryRecordUi = HistoryRecordUi(
            id = record.id,
            createdAt = record.createdAt,
            raw = record.raw,
            finalText = record.finalText,
            hasAudio = record.hasAudio,
        )
    }
}

@Immutable
data class HistoryDetailUi(
    val id: String,
    val createdAt: String,
    val raw: String,
    val finalText: String,
    val hasAudio: Boolean?,
) {
    val displayText: String get() = HistoryTextPolicy.displayText(finalText, raw)
    val audio: HistoryAudioState get() = HistoryAudioState(hasAudio)

    companion object {
        fun fromNative(record: NativeHistoryRecord): HistoryDetailUi = HistoryDetailUi(
            id = record.id,
            createdAt = record.createdAt,
            raw = record.raw,
            finalText = record.finalText,
            hasAudio = record.hasAudio,
        )
    }
}

sealed interface HistoryListPhase {
    data object InitialLoading : HistoryListPhase
    data object Empty : HistoryListPhase
    data object Ready : HistoryListPhase
    data class PageLoading(val offset: Int) : HistoryListPhase
    data class Retrying(val offset: Int) : HistoryListPhase
    /** [retryable] is false for deterministic contract violations that the same request cannot fix. */
    data class Error(val offset: Int, val message: String, val retryable: Boolean = true) : HistoryListPhase
}

sealed interface HistoryDetailPhase {
    data object Closed : HistoryDetailPhase
    data class Loading(val recordId: String) : HistoryDetailPhase
    data class Ready(val value: HistoryDetailUi) : HistoryDetailPhase
    data class Error(val recordId: String, val message: String) : HistoryDetailPhase
}

/**
 * Immutable page/detail presentation state. The item snapshot is copied and
 * wrapped at the boundary so a port cannot mutate accumulated rows later.
 */
@Immutable
class HistoryUiState(
    val routeKey: String = "history",
    val routeInstance: Long = 0L,
    val listPhase: HistoryListPhase = HistoryListPhase.InitialLoading,
    items: List<HistoryRecordUi> = emptyList(),
    val total: Int = 0,
    val loaded: Int = 0,
    val nextOffset: Int = 0,
    val hasMore: Boolean = false,
    val activeRequestGeneration: Long? = null,
    val selectedDetailId: String? = null,
    val detail: HistoryDetailPhase = HistoryDetailPhase.Closed,
) {
    private val itemSnapshot: List<HistoryRecordUi> =
        Collections.unmodifiableList(items.toList())

    val items: List<HistoryRecordUi> get() = itemSnapshot

    fun copy(
        routeKey: String = this.routeKey,
        routeInstance: Long = this.routeInstance,
        listPhase: HistoryListPhase = this.listPhase,
        items: List<HistoryRecordUi> = this.items,
        total: Int = this.total,
        loaded: Int = this.loaded,
        nextOffset: Int = this.nextOffset,
        hasMore: Boolean = this.hasMore,
        activeRequestGeneration: Long? = this.activeRequestGeneration,
        selectedDetailId: String? = this.selectedDetailId,
        detail: HistoryDetailPhase = this.detail,
    ): HistoryUiState = HistoryUiState(
        routeKey = routeKey,
        routeInstance = routeInstance,
        listPhase = listPhase,
        items = items,
        total = total,
        loaded = loaded,
        nextOffset = nextOffset,
        hasMore = hasMore,
        activeRequestGeneration = activeRequestGeneration,
        selectedDetailId = selectedDetailId,
        detail = detail,
    )

    override fun equals(other: Any?): Boolean = other is HistoryUiState &&
        routeKey == other.routeKey &&
            routeInstance == other.routeInstance &&
            listPhase == other.listPhase &&
            items == other.items &&
            total == other.total &&
            loaded == other.loaded &&
            nextOffset == other.nextOffset &&
            hasMore == other.hasMore &&
            activeRequestGeneration == other.activeRequestGeneration &&
            selectedDetailId == other.selectedDetailId &&
            detail == other.detail

    override fun hashCode(): Int {
        var result = routeKey.hashCode()
        result = 31 * result + routeInstance.hashCode()
        result = 31 * result + listPhase.hashCode()
        result = 31 * result + items.hashCode()
        result = 31 * result + total
        result = 31 * result + loaded
        result = 31 * result + nextOffset
        result = 31 * result + hasMore.hashCode()
        result = 31 * result + (activeRequestGeneration?.hashCode() ?: 0)
        result = 31 * result + (selectedDetailId?.hashCode() ?: 0)
        result = 31 * result + detail.hashCode()
        return result
    }

    override fun toString(): String =
        "HistoryUiState(routeKey=$routeKey, routeInstance=$routeInstance, " +
            "listPhase=$listPhase, items=$items, total=$total, loaded=$loaded, " +
            "nextOffset=$nextOffset, hasMore=$hasMore, " +
            "activeRequestGeneration=$activeRequestGeneration, " +
            "selectedDetailId=$selectedDetailId, detail=$detail)"
}

sealed interface HistoryIntent {
    data object Start : HistoryIntent
    data object Stop : HistoryIntent
    data object Refresh : HistoryIntent
    data object Retry : HistoryIntent
    data object LoadMore : HistoryIntent
    data class RouteActivated(val routeKey: String, val routeInstance: Long) : HistoryIntent
    data class SelectRecord(val recordId: String) : HistoryIntent
    data object CopyDetail : HistoryIntent
    data object CloseDetail : HistoryIntent
    data object Back : HistoryIntent
    data class Restore(val value: HistoryRestoration) : HistoryIntent
}

sealed interface HistoryEffect {
    /** The host adapter owns clipboard access; the Composable never does. */
    data class CopyDetailResult(val recordId: String, val text: String) : HistoryEffect
    data object NavigateBack : HistoryEffect
}

@Immutable
data class HistoryRestoration(
    val routeKey: String,
    val routeInstance: Long,
    val selectedDetailId: String?,
)

fun interface HistoryStateSink {
    fun onStateChanged(state: HistoryUiState)
}

fun interface HistoryEffectSink {
    fun onEffect(effect: HistoryEffect)
}

internal fun NativeListPage<NativeHistoryRecord>.toHistoryRecords(): List<HistoryRecordUi> =
    items.map(HistoryRecordUi::fromNative)

private fun retainedByteSize(
    id: String,
    createdAt: String,
    raw: String,
    finalText: String,
): Long = id.toByteArray(Charsets.UTF_8).size.toLong() +
    createdAt.toByteArray(Charsets.UTF_8).size.toLong() +
    raw.toByteArray(Charsets.UTF_8).size.toLong() +
    finalText.toByteArray(Charsets.UTF_8).size.toLong() +
    1L

internal fun NativeHistoryRecord.retainedByteSize(): Long =
    retainedByteSize(id, createdAt, raw, finalText)

internal fun HistoryRecordUi.retainedByteSize(): Long =
    retainedByteSize(id, createdAt, raw, finalText)
