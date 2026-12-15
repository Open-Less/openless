package com.openless.app.mainui.compose.secondary.history

import androidx.compose.runtime.Immutable

/** Operations exposed by the P10 multi-select action bar. */
enum class HistorySelectionOperation(val stableId: String) {
    COPY("history.selection.copy"),
    DELETE("history.selection.delete"),
    SHARE("history.selection.share"),
}

@Immutable
class HistorySelectionState(
    selectedIds: Set<String> = emptySet(),
    val isSelecting: Boolean = false,
) {
    private val selectedIdSnapshot: Set<String> = selectedIds.toSet()
    val selectedIds: Set<String> get() = selectedIdSnapshot

    init {
        require(selectedIds.none(String::isBlank)) { "History selection identities must not be blank" }
    }

    val selectedCount: Int get() = selectedIds.size

    fun copy(
        selectedIds: Set<String> = this.selectedIds,
        isSelecting: Boolean = this.isSelecting,
    ): HistorySelectionState = HistorySelectionState(selectedIds, isSelecting)

    override fun equals(other: Any?): Boolean = other is HistorySelectionState &&
        selectedIds == other.selectedIds && isSelecting == other.isSelecting

    override fun hashCode(): Int = 31 * selectedIds.hashCode() + isSelecting.hashCode()

    fun toggle(recordId: String): HistorySelectionState {
        require(recordId.isNotBlank()) { "History selection identity must not be blank" }
        val next = selectedIds.toMutableSet().also {
            if (!it.add(recordId)) it.remove(recordId)
        }
        return copy(selectedIds = next, isSelecting = true)
    }

    fun selectAll(ids: Iterable<String>): HistorySelectionState {
        val next = ids.toSet()
        require(next.none(String::isBlank)) { "History selection identities must not be blank" }
        return copy(selectedIds = next, isSelecting = true)
    }

    fun clear(): HistorySelectionState = copy(selectedIds = emptySet(), isSelecting = false)
}

sealed interface HistorySelectionIntent {
    data class Toggle(val recordId: String) : HistorySelectionIntent
    data object SelectAll : HistorySelectionIntent
    data object Exit : HistorySelectionIntent
    data class Perform(val operation: HistorySelectionOperation) : HistorySelectionIntent
}

/** Pure, bounded selection reducer; deletion/storage remains outside this seam. */
fun reduceHistorySelection(
    state: HistorySelectionState,
    intent: HistorySelectionIntent,
    availableIds: Set<String>,
): HistorySelectionState = when (intent) {
    is HistorySelectionIntent.Toggle -> if (intent.recordId in availableIds) {
        state.toggle(intent.recordId)
    } else {
        state
    }
    HistorySelectionIntent.SelectAll -> state.selectAll(availableIds)
    HistorySelectionIntent.Exit -> state.clear()
    is HistorySelectionIntent.Perform -> state
}
