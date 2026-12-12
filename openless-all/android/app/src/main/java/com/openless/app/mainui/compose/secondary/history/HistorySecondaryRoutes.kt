package com.openless.app.mainui.compose.secondary.history

import androidx.compose.runtime.Immutable

/** Entries that may open the retained-history secondary route. */
enum class HistorySecondaryEntry(val stableId: String) {
    GLOBAL_FAB("history.entry.fab"),
    STATISTIC_CARD("history.entry.statistic_card"),
}

/** Route identities owned by this secondary surface; global navigation remains the host's owner. */
sealed interface HistorySecondaryRoute {
    val stableId: String
    val entry: HistorySecondaryEntry

    data class List(val source: HistorySecondaryEntry) : HistorySecondaryRoute {
        override val stableId: String = "route.history.secondary"
        override val entry: HistorySecondaryEntry = source
    }

    data class Detail(
        val source: HistorySecondaryEntry,
        val recordId: String,
    ) : HistorySecondaryRoute {
        init {
            require(recordId.isNotBlank()) { "History detail identity must not be blank" }
        }

        override val stableId: String = "route.history.secondary.detail"
        override val entry: HistorySecondaryEntry = source
    }
}

/**
 * Wireframe geometry and transition promises for P08-P10. These are presentation
 * contracts only: the host still owns navigation and the bounded HistoryPort.
 */
object HistorySecondaryRouteContract {
    const val SEARCH_CLEARANCE_DP: Int = 48
    const val DOCK_IS_VISIBLE: Boolean = false
    const val USES_CONTAINER_TRANSFORM: Boolean = true
    const val KEEPS_LIST_MOUNTED_DURING_REFLOW: Boolean = true
    const val AVOIDS_WHITE_FLASH_DURING_REFLOW: Boolean = true

    fun fromFab(): HistorySecondaryRoute.List =
        HistorySecondaryRoute.List(HistorySecondaryEntry.GLOBAL_FAB)

    fun fromStatisticCard(): HistorySecondaryRoute.List =
        HistorySecondaryRoute.List(HistorySecondaryEntry.STATISTIC_CARD)

    fun detail(
        source: HistorySecondaryEntry,
        recordId: String,
    ): HistorySecondaryRoute.Detail = HistorySecondaryRoute.Detail(source, recordId)
}

@Immutable
data class HistorySecondaryRestoration(
    val route: HistorySecondaryRoute,
    val query: String = "",
    val selectedIds: Set<String> = emptySet(),
)
