package com.openless.app.mainui.compose.overview

import androidx.compose.runtime.Immutable

/**
 * P01 statistics values. A null field means the pinned presentation contract exposes
 * no authoritative snapshot for that aggregate: lifetime characters and saved time have
 * no source here, so they stay null instead of being derived from today's row, relabelled
 * from another metric, or filled with wireframe sample numbers.
 */
@Immutable
data class OverviewStatistics(
    val totalChars: Long? = null,
    val records: Long? = null,
    val savedMinutes: Long? = null,
) {
    init {
        require(totalChars == null || totalChars >= 0L) { "Total characters must be non-negative" }
        require(records == null || records in 0..MAX_HISTORY_COUNT) { "Retained records must be bounded" }
        require(savedMinutes == null || savedMinutes >= 0L) { "Saved time must be non-negative" }
    }
}

sealed interface OverviewStatisticsState {
    data object Loading : OverviewStatisticsState

    /** The authoritative retained-record snapshot exists and reports no records yet. */
    data object FirstUse : OverviewStatisticsState

    data class Loaded(val statistics: OverviewStatistics) : OverviewStatisticsState

    data class Error(val message: String, val canRetry: Boolean = true) : OverviewStatisticsState
}

/**
 * P01 lower-half statistics derive from the retained-record snapshot that the host already
 * projects from the native history port. Unknown or loading data never becomes a zero row.
 */
internal fun overviewStatisticsState(state: OverviewUiState): OverviewStatisticsState =
    when (val history = state.history) {
        OverviewHistoryState.Loading -> OverviewStatisticsState.Loading
        is OverviewHistoryState.Error -> OverviewStatisticsState.Error(history.message, history.canRetry)
        is OverviewHistoryState.Loaded -> if (history.count == 0L) {
            OverviewStatisticsState.FirstUse
        } else {
            OverviewStatisticsState.Loaded(
                OverviewStatistics(
                    totalChars = null,
                    records = history.count,
                    savedMinutes = null,
                ),
            )
        }
    }
