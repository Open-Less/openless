package com.openless.app.mainui.compose.secondary.history

import androidx.compose.runtime.Immutable

/** Stable product-owned semantics identifiers for P08-P10. */
object HistorySecondarySemantics {
    const val ROOT = "openless.history.secondary"
    const val SEARCH = "$ROOT.search"
    const val MENU = "$ROOT.menu"
    const val MENU_PANEL = "$MENU.panel"
    const val OPEN_DETAIL = "$ROOT.open_detail"
    const val CLOSE_DETAIL = "$ROOT.close_detail"
    const val SELECT_MODE = "$ROOT.select_mode"
    const val SELECT_ALL = "$ROOT.select_all"
    const val EXIT_SELECTION = "$ROOT.exit_selection"
    const val SELECTION_BAR = "$ROOT.selection_bar"
    const val PEEL_ACTIONS = "$ROOT.peel.actions"
    const val DISMISS_PEEL = "$ROOT.peel.dismiss"
    const val REORDER_LAYER = "$ROOT.reflow"
    const val STATUS = "$ROOT.status"
    const val RETRY = "$ROOT.retry"

    fun record(recordId: String): String = "$ROOT.record.$recordId"
    fun selection(recordId: String): String = "${record(recordId)}.selection"
}

@Immutable
data class HistorySecondaryUiState(
    val route: HistorySecondaryRoute = HistorySecondaryRouteContract.fromFab(),
    val query: String = "",
    val menuOpen: Boolean = false,
    val selection: HistorySelectionState = HistorySelectionState(),
    val liftedRecordId: String? = null,
    val detailOpen: Boolean = false,
) {
    init {
        require(query.codePointCount(0, query.length) <= QUERY_CODE_POINT_LIMIT) {
            "History search query exceeds the presentation bound"
        }
        liftedRecordId?.let { require(it.isNotBlank()) { "Lifted history identity must not be blank" } }
    }

    val dockVisible: Boolean get() = HistorySecondaryRouteContract.DOCK_IS_VISIBLE
    val searchClearanceDp: Int get() = HistorySecondaryRouteContract.SEARCH_CLEARANCE_DP
    val reflowKeepsListMounted: Boolean
        get() = HistorySecondaryRouteContract.KEEPS_LIST_MOUNTED_DURING_REFLOW

    fun copy(
        route: HistorySecondaryRoute = this.route,
        query: String = this.query,
        menuOpen: Boolean = this.menuOpen,
        selection: HistorySelectionState = this.selection,
        liftedRecordId: String? = this.liftedRecordId,
        detailOpen: Boolean = this.detailOpen,
    ): HistorySecondaryUiState = HistorySecondaryUiState(
        route = route,
        query = query,
        menuOpen = menuOpen,
        selection = selection,
        liftedRecordId = liftedRecordId,
        detailOpen = detailOpen,
    )
}

const val QUERY_CODE_POINT_LIMIT: Int = 200
