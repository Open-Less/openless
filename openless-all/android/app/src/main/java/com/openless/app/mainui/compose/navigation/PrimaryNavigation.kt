package com.openless.app.mainui.compose.navigation

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.MainDockEntry
import com.openless.app.mainui.components.MainDockModel
import com.openless.app.mainui.components.StyleSection
import com.openless.app.mainui.compose.motion.EdgeBackDecision
import java.util.Collections

private const val MAX_BACK_STACK = 32

/** Stable route identifiers for the global navigation contract. */
enum class PrimaryRouteId(val stableId: String) {
    HOME("route.home"),
    HISTORY("route.history"),
    VOCABULARY("route.vocabulary"),
    SETTINGS("route.settings"),
    STYLES("route.styles"),
}

/**
 * Typed primary routes. [mainRoute] is the compatibility bridge to the existing
 * shared destination and style-section identifiers; it is not a second route
 * namespace.
 */
sealed interface PrimaryNavigationRoute {
    val id: PrimaryRouteId
    val mainRoute: MainRoute

    data object Home : PrimaryNavigationRoute {
        override val id: PrimaryRouteId = PrimaryRouteId.HOME
        override val mainRoute: MainRoute = MainRoute(MainDestination.OVERVIEW)
    }

    data class History(val section: StyleSection = StyleSection.MY_STYLES) : PrimaryNavigationRoute {
        override val id: PrimaryRouteId = PrimaryRouteId.HISTORY
        override val mainRoute: MainRoute = MainRoute(MainDestination.HISTORY, section)
    }

    data object Vocabulary : PrimaryNavigationRoute {
        override val id: PrimaryRouteId = PrimaryRouteId.VOCABULARY
        override val mainRoute: MainRoute = MainRoute(MainDestination.VOCABULARY)
    }

    data object Settings : PrimaryNavigationRoute {
        override val id: PrimaryRouteId = PrimaryRouteId.SETTINGS
        override val mainRoute: MainRoute = MainRoute(MainDestination.SETTINGS)
    }

    data class Styles(val section: StyleSection = StyleSection.MY_STYLES) : PrimaryNavigationRoute {
        override val id: PrimaryRouteId = PrimaryRouteId.STYLES
        override val mainRoute: MainRoute = MainRoute(MainDestination.STYLE, section)
    }

    companion object {
        fun fromMainRoute(route: MainRoute): PrimaryNavigationRoute = when (route.destination) {
            MainDestination.OVERVIEW -> Home
            MainDestination.HISTORY -> History(route.section)
            MainDestination.VOCABULARY -> Vocabulary
            MainDestination.SETTINGS -> Settings
            MainDestination.STYLE -> Styles(route.section)
        }
    }
}

fun PrimaryNavigationRoute.toMainRoute(): MainRoute = mainRoute

fun MainRoute.toPrimaryNavigationRoute(): PrimaryNavigationRoute =
    PrimaryNavigationRoute.fromMainRoute(this)

fun MainDockUiState.toPrimaryNavigationState(): PrimaryNavigationState =
    PrimaryNavigationState(
        route = route.toPrimaryNavigationRoute(),
        backStack = backStack.map(MainRoute::fromRouteKey).map(MainRoute::toPrimaryNavigationRoute),
        enabled = enabled,
        visible = visible,
    )

/** The four permanent dock items. History remains a shared destination, but is FAB-only. */
enum class GlobalDockItem(
    val destination: MainDestination,
    val stableId: String,
) {
    HOME(MainDestination.OVERVIEW, "dock.home"),
    VOCABULARY(MainDestination.VOCABULARY, "dock.vocabulary"),
    STYLES(MainDestination.STYLE, "dock.styles"),
    SETTINGS(MainDestination.SETTINGS, "dock.settings"),
}

/** Typed routes opened from the global FAB. */
enum class FabRoute(val stableId: String) {
    CURRENT_PAGE("fab.current_page"),
    MARKET("fab.market"),
    TRANSLATION("fab.translation"),
    HISTORY("fab.history"),
}

/** Caller-provided localized descriptions for global navigation containers and actions. */
@Immutable
data class GlobalNavigationAccessibilityLabels(
    val dock: String,
    val openFab: String,
    val closeFab: String,
    val fabMenu: String,
) {
    init {
        require(dock.isNotBlank()) { "Global dock accessibility label must not be blank" }
        require(openFab.isNotBlank()) { "Open FAB accessibility label must not be blank" }
        require(closeFab.isNotBlank()) { "Close FAB accessibility label must not be blank" }
        require(fabMenu.isNotBlank()) { "FAB menu accessibility label must not be blank" }
    }
}

fun FabRoute.toPrimaryNavigationRoute(current: PrimaryNavigationRoute = PrimaryNavigationRoute.Home): PrimaryNavigationRoute = when (this) {
    FabRoute.CURRENT_PAGE -> current
    FabRoute.MARKET -> PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE)
    FabRoute.TRANSLATION -> PrimaryNavigationRoute.Styles(StyleSection.TRANSLATION)
    FabRoute.HISTORY -> PrimaryNavigationRoute.History()
}

fun PrimaryNavigationRoute.toFabRouteOrNull(): FabRoute? = when (this) {
    is PrimaryNavigationRoute.Styles -> when (section) {
        StyleSection.MARKETPLACE -> FabRoute.MARKET
        StyleSection.TRANSLATION -> FabRoute.TRANSLATION
        StyleSection.MY_STYLES -> null
    }
    is PrimaryNavigationRoute.History -> FabRoute.HISTORY
    else -> null
}

/**
 * Global dock layout and label contract. It delegates labels to the shared M4
 * model instead of copying or editing its history-compatible plan.
 */
object GlobalDockContract {
    val items: List<GlobalDockItem> = GlobalDockItem.values().toList()

    fun label(item: GlobalDockItem, labels: DockLabels): String =
        MainDockModel.label(MainDockEntry(destination = item.destination), labels)

    fun routeFor(
        item: GlobalDockItem,
        current: PrimaryNavigationRoute,
    ): PrimaryNavigationRoute = when (item) {
        GlobalDockItem.HOME -> PrimaryNavigationRoute.Home
        GlobalDockItem.VOCABULARY -> PrimaryNavigationRoute.Vocabulary
        GlobalDockItem.STYLES -> PrimaryNavigationRoute.Styles(
            section = (current as? PrimaryNavigationRoute.Styles)?.section
                ?: StyleSection.MY_STYLES,
        )
        GlobalDockItem.SETTINGS -> PrimaryNavigationRoute.Settings
    }

    fun selectedIndex(route: PrimaryNavigationRoute): Int? =
        items.indexOfFirst { it.destination == route.mainRoute.destination }.takeIf { it >= 0 }
}

@Immutable
class PrimaryNavigationRestoration(
    val route: PrimaryNavigationRoute,
    backStack: List<PrimaryNavigationRoute> = emptyList(),
    val activeFabRoute: FabRoute? = route.toFabRouteOrNull(),
) {
    private val backStackSnapshot: List<PrimaryNavigationRoute> =
        Collections.unmodifiableList(backStack.takeLast(MAX_BACK_STACK).toList())

    val backStack: List<PrimaryNavigationRoute> get() = backStackSnapshot

    override fun equals(other: Any?): Boolean = other is PrimaryNavigationRestoration &&
        route == other.route && backStack == other.backStack && activeFabRoute == other.activeFabRoute

    override fun hashCode(): Int = ((route.hashCode() * 31) + backStack.hashCode()) * 31 +
        (activeFabRoute?.hashCode() ?: 0)

    override fun toString(): String =
        "PrimaryNavigationRestoration(route=$route, backStack=$backStack, " +
            "activeFabRoute=$activeFabRoute)"
}

@Immutable
class PrimaryNavigationState(
    val route: PrimaryNavigationRoute = PrimaryNavigationRoute.Home,
    val fabMenuOpen: Boolean = false,
    val activeFabRoute: FabRoute? = route.toFabRouteOrNull(),
    backStack: List<PrimaryNavigationRoute> = emptyList(),
    val enabled: Boolean = true,
    val visible: Boolean = true,
) {
    private val backStackSnapshot: List<PrimaryNavigationRoute> =
        Collections.unmodifiableList(backStack.takeLast(MAX_BACK_STACK).toList())

    val backStack: List<PrimaryNavigationRoute> get() = backStackSnapshot
    val selectedDockItem: GlobalDockItem? get() =
        GlobalDockContract.items.firstOrNull { it.destination == route.mainRoute.destination }
    val restoration: PrimaryNavigationRestoration
        get() = PrimaryNavigationRestoration(route, backStack, activeFabRoute)

    fun copy(
        route: PrimaryNavigationRoute = this.route,
        fabMenuOpen: Boolean = this.fabMenuOpen,
        activeFabRoute: FabRoute? = this.activeFabRoute,
        backStack: List<PrimaryNavigationRoute> = this.backStack,
        enabled: Boolean = this.enabled,
        visible: Boolean = this.visible,
    ): PrimaryNavigationState = PrimaryNavigationState(
        route = route,
        fabMenuOpen = fabMenuOpen,
        activeFabRoute = activeFabRoute,
        backStack = backStack,
        enabled = enabled,
        visible = visible,
    )

    override fun equals(other: Any?): Boolean = other is PrimaryNavigationState &&
        route == other.route && fabMenuOpen == other.fabMenuOpen &&
        activeFabRoute == other.activeFabRoute && backStack == other.backStack &&
        enabled == other.enabled && visible == other.visible

    override fun hashCode(): Int = (((((route.hashCode() * 31) + fabMenuOpen.hashCode()) * 31 +
        (activeFabRoute?.hashCode() ?: 0)) * 31 + backStack.hashCode()) * 31 +
        enabled.hashCode()) * 31 + visible.hashCode()

    override fun toString(): String =
        "PrimaryNavigationState(route=$route, fabMenuOpen=$fabMenuOpen, " +
            "activeFabRoute=$activeFabRoute, backStack=$backStack, enabled=$enabled, visible=$visible)"

    companion object {
        fun initial(): PrimaryNavigationState = PrimaryNavigationState()

        fun restored(restoration: PrimaryNavigationRestoration): PrimaryNavigationState =
            PrimaryNavigationState(
                route = restoration.route,
                activeFabRoute = restoration.activeFabRoute,
                backStack = restoration.backStack,
            )
    }
}

sealed interface PrimaryNavigationIntent {
    data class SelectDock(val item: GlobalDockItem) : PrimaryNavigationIntent
    data object ToggleFab : PrimaryNavigationIntent
    data object CloseFab : PrimaryNavigationIntent
    data class OpenFabRoute(val route: FabRoute) : PrimaryNavigationIntent
    data object Back : PrimaryNavigationIntent
    data class Restore(val restoration: PrimaryNavigationRestoration) : PrimaryNavigationIntent
}

/** Adapter from the M3-owned edge-back reducer to this navigation reducer. */
object PrimaryNavigationBackContract {
    fun reduce(
        state: PrimaryNavigationState,
        edgeBackDecision: EdgeBackDecision,
    ): PrimaryNavigationReduction = when (edgeBackDecision) {
        EdgeBackDecision.COMMIT -> reducePrimaryNavigation(state, PrimaryNavigationIntent.Back)
        EdgeBackDecision.NONE -> PrimaryNavigationReduction(state, consumed = false)
        EdgeBackDecision.REBOUND,
        EdgeBackDecision.CANCELLED -> PrimaryNavigationReduction(state, consumed = true)
        EdgeBackDecision.IGNORED -> PrimaryNavigationReduction(state, consumed = false)
    }
}

@Immutable
data class PrimaryNavigationReduction(
    val state: PrimaryNavigationState,
    val consumed: Boolean,
)

/** Pure reducer for the global dock, FAB routes, restoration, and global back. */
fun reducePrimaryNavigation(
    state: PrimaryNavigationState,
    intent: PrimaryNavigationIntent,
): PrimaryNavigationReduction = when (intent) {
    is PrimaryNavigationIntent.SelectDock -> navigate(
        state = state,
        next = GlobalDockContract.routeFor(intent.item, state.route),
        activeFabRoute = null,
    )
    PrimaryNavigationIntent.ToggleFab -> PrimaryNavigationReduction(
        state = state.copy(fabMenuOpen = !state.fabMenuOpen),
        consumed = true,
    )
    PrimaryNavigationIntent.CloseFab -> if (state.fabMenuOpen) {
        PrimaryNavigationReduction(state.copy(fabMenuOpen = false), consumed = true)
    } else {
        PrimaryNavigationReduction(state, consumed = false)
    }
    is PrimaryNavigationIntent.OpenFabRoute -> navigate(
        state = state,
        next = intent.route.toPrimaryNavigationRoute(state.route),
        activeFabRoute = intent.route,
    )
    PrimaryNavigationIntent.Back -> reduceBack(state)
    is PrimaryNavigationIntent.Restore -> PrimaryNavigationReduction(
        state = PrimaryNavigationState.restored(intent.restoration).copy(
            enabled = state.enabled,
            visible = state.visible,
        ),
        consumed = true,
    )
}

private fun navigate(
    state: PrimaryNavigationState,
    next: PrimaryNavigationRoute,
    activeFabRoute: FabRoute?,
): PrimaryNavigationReduction {
    val routeChanged = state.route != next
    if (!routeChanged && state.activeFabRoute == activeFabRoute && !state.fabMenuOpen) {
        return PrimaryNavigationReduction(state, consumed = true)
    }
    val nextBackStack = if (routeChanged) {
        (state.backStack + state.route).takeLast(MAX_BACK_STACK)
    } else {
        state.backStack
    }
    return PrimaryNavigationReduction(
        state = state.copy(
            route = next,
            fabMenuOpen = false,
            activeFabRoute = activeFabRoute,
            backStack = nextBackStack,
        ),
        consumed = true,
    )
}

private fun reduceBack(state: PrimaryNavigationState): PrimaryNavigationReduction {
    if (state.fabMenuOpen) {
        return PrimaryNavigationReduction(state.copy(fabMenuOpen = false), consumed = true)
    }
    if (state.backStack.isNotEmpty()) {
        val previous = state.backStack.last()
        return PrimaryNavigationReduction(
            state = state.copy(
                route = previous,
                activeFabRoute = previous.toFabRouteOrNull(),
                backStack = state.backStack.dropLast(1),
            ),
            consumed = true,
        )
    }
    if (state.route != PrimaryNavigationRoute.Home) {
        return PrimaryNavigationReduction(
            state = state.copy(
                route = PrimaryNavigationRoute.Home,
                activeFabRoute = null,
            ),
            consumed = true,
        )
    }
    return PrimaryNavigationReduction(state, consumed = false)
}
