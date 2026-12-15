package com.openless.app.mainui.compose.navigation

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.MainDockEntry
import com.openless.app.mainui.components.MainDockModel
import com.openless.app.mainui.components.MainDockPlan
import com.openless.app.mainui.components.StyleSection
import java.util.Collections

/**
 * Typed route identity shared with the existing native route contract.
 * The serialized form deliberately uses the existing enum names and separator.
 */
@Immutable
data class MainRoute(
    val destination: MainDestination = MainDestination.OVERVIEW,
    val section: StyleSection = StyleSection.MY_STYLES,
) {
    fun routeKey(): String = "${destination.name}:${section.name}"

    companion object {
        val INITIAL = MainRoute()

        /** Invalid destination falls back to Overview; invalid section keeps a valid destination. */
        fun fromRouteKey(key: String?): MainRoute {
            val parts = key?.split(':', limit = 2).orEmpty()
            val destination = MainDestination.values().firstOrNull { it.name == parts.getOrNull(0) }
                ?: MainDestination.OVERVIEW
            val section = StyleSection.values().firstOrNull { it.name == parts.getOrNull(1) }
                ?: StyleSection.MY_STYLES
            return MainRoute(destination, section)
        }
    }
}

/** Immutable state rendered by MainDock; route is the only selection/expansion authority. */
@Immutable
class MainDockUiState(
    val route: MainRoute,
    val labels: DockLabels,
    backStack: List<String> = emptyList(),
    val enabled: Boolean = true,
    val visible: Boolean = true,
) {
    // Copy at the public construction boundary; reducer copies are not the sole protection.
    private val backStackSnapshot: List<String> =
        Collections.unmodifiableList(backStack.takeLast(MAX_BACK_STACK).toList())

    /** A bounded immutable route history shared by the dock and primary adapter. */
    val backStack: List<String> get() = backStackSnapshot
    val expanded: Boolean get() = plan.expanded
    val plan: MainDockPlan get() = MainDockModel.plan(route.destination)
    val entries: List<MainDockEntry> get() = plan.primary + plan.styles
    val selectedEntries: List<MainDockEntry>
        get() = entries.filter(::isSelected)

    fun isSelected(entry: MainDockEntry): Boolean =
        MainDockModel.selected(entry, route.destination,
            if (route.destination == MainDestination.STYLE) StyleSection.MY_STYLES else route.section)

    fun copy(
        route: MainRoute = this.route,
        labels: DockLabels = this.labels,
        backStack: List<String> = this.backStack,
        enabled: Boolean = this.enabled,
        visible: Boolean = this.visible,
    ): MainDockUiState = MainDockUiState(route, labels, backStack, enabled, visible)

    override fun equals(other: Any?): Boolean = other is MainDockUiState &&
        route == other.route && labels == other.labels && backStack == other.backStack &&
        enabled == other.enabled && visible == other.visible

    override fun hashCode(): Int = (((((route.hashCode() * 31) + labels.hashCode()) * 31 +
        backStack.hashCode()) * 31 + enabled.hashCode()) * 31 + visible.hashCode())

    override fun toString(): String =
        "MainDockUiState(route=$route, labels=$labels, backStack=$backStack, " +
            "enabled=$enabled, visible=$visible)"

    companion object {
        fun initial(labels: DockLabels): MainDockUiState = MainDockUiState(MainRoute.INITIAL, labels)
    }
}

/** User intent emitted by the stateless Compose dock; no native command or side effect is carried. */
sealed interface MainDockIntent {
    data class Navigate(val destination: MainDestination) : MainDockIntent
    data class SelectStyleSection(val section: StyleSection) : MainDockIntent
    data object Back : MainDockIntent
}

@Immutable
data class MainDockReduction(val state: MainDockUiState, val consumed: Boolean)

private const val MAX_BACK_STACK = 32

/** Pure route transition function. It owns neither Activity state nor native capabilities. */
fun reduceMainDock(state: MainDockUiState, intent: MainDockIntent): MainDockReduction = when (intent) {
    is MainDockIntent.Navigate -> navigate(state, MainRoute(intent.destination, state.route.section))
    is MainDockIntent.SelectStyleSection ->
        navigate(state, MainRoute(MainDestination.STYLE, intent.section))
    MainDockIntent.Back -> back(state)
}

private fun navigate(state: MainDockUiState, next: MainRoute): MainDockReduction {
    if (state.route == next) return MainDockReduction(state, consumed = true)
    val nextStack = (state.backStack + state.route.routeKey()).takeLast(MAX_BACK_STACK)
    return MainDockReduction(state.copy(route = next, backStack = nextStack), consumed = true)
}

private fun back(state: MainDockUiState): MainDockReduction {
    if (state.backStack.isNotEmpty()) {
        val previous = state.backStack.last()
        return MainDockReduction(
            state = state.copy(
                route = MainRoute.fromRouteKey(previous),
                backStack = state.backStack.dropLast(1),
            ),
            consumed = true,
        )
    }
    if (state.route.destination != MainDestination.OVERVIEW) {
        return MainDockReduction(
            state = state.copy(route = state.route.copy(destination = MainDestination.OVERVIEW)),
            consumed = true,
        )
    }
    return MainDockReduction(state, consumed = false)
}
