package com.openless.app.mainui.compose.secondary.history

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.compose.history.HistoryRecordUi

/**
 * Reducer boundary for the secondary history chrome. The bounded HistoryStateHolder
 * remains the sole owner of records and errors; this reducer owns only route UI.
 */
@Immutable
data class HistorySecondaryReduction(
    val state: HistorySecondaryUiState,
    val effect: HistorySecondaryEffect? = null,
)

sealed interface HistorySecondaryEffect {
    data class OpenDetail(val route: HistorySecondaryRoute.Detail) : HistorySecondaryEffect
    data object NavigateBack : HistorySecondaryEffect
    data class PerformSelection(val operation: HistorySelectionOperation, val ids: Set<String>) : HistorySecondaryEffect
    data class PerformPeel(val operation: HistoryPeelOperation, val recordId: String) : HistorySecondaryEffect
}

fun reduceHistorySecondary(
    state: HistorySecondaryUiState,
    intent: HistorySecondaryIntent,
    records: List<HistoryRecordUi>,
): HistorySecondaryReduction {
    val availableIds = historyVisibleRecords(state, records).mapTo(linkedSetOf()) { it.id }
    return when (intent) {
        HistorySecondaryIntent.ToggleMenu -> HistorySecondaryReduction(state.copy(menuOpen = !state.menuOpen))
        HistorySecondaryIntent.EnterSelection -> HistorySecondaryReduction(
            state.copy(menuOpen = false, selection = state.selection.copy(isSelecting = true)),
        )
        HistorySecondaryIntent.SelectAll -> HistorySecondaryReduction(
            state.copy(selection = reduceHistorySelection(
                state.selection,
                HistorySelectionIntent.SelectAll,
                availableIds,
            )),
        )
        HistorySecondaryIntent.ExitSelection -> HistorySecondaryReduction(
            state.copy(selection = state.selection.clear()),
        )
        is HistorySecondaryIntent.ToggleSelection -> HistorySecondaryReduction(
            state.copy(selection = if (intent.recordId in availableIds) {
                state.selection.toggle(intent.recordId)
            } else {
                state.selection
            }),
        )
        is HistorySecondaryIntent.PerformSelection -> HistorySecondaryReduction(
            state,
            HistorySecondaryEffect.PerformSelection(intent.operation, state.selection.selectedIds),
        )
        is HistorySecondaryIntent.LiftRecord -> if (intent.recordId in availableIds) {
            HistorySecondaryReduction(state.copy(liftedRecordId = intent.recordId))
        } else {
            HistorySecondaryReduction(state)
        }
        is HistorySecondaryIntent.PerformPeel -> if (
            intent.recordId == state.liftedRecordId && intent.recordId in availableIds
        ) {
            HistorySecondaryReduction(
                state.copy(liftedRecordId = null),
                HistorySecondaryEffect.PerformPeel(intent.operation, intent.recordId),
            )
        } else {
            HistorySecondaryReduction(state)
        }
        HistorySecondaryIntent.DismissPeel -> HistorySecondaryReduction(state.copy(liftedRecordId = null))
        HistorySecondaryIntent.CloseDetail -> HistorySecondaryReduction(
            state.copy(detailOpen = false),
        )
    }
}

internal fun historyVisibleRecords(
    state: HistorySecondaryUiState,
    records: List<HistoryRecordUi>,
): List<HistoryRecordUi> = records.filter { record ->
    state.query.isBlank() || record.displayText.contains(state.query, ignoreCase = true)
}
