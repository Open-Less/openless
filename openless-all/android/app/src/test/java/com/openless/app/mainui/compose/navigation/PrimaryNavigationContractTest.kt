package com.openless.app.mainui.compose.navigation

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.StyleSection
import com.openless.app.mainui.compose.motion.EdgeBackDecision
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertTrue
import org.junit.Test

class PrimaryNavigationContractTest {
    @Test
    fun globalDockHasExactlyFourStableItemsAndLeavesHistoryAsASharedFabRoute() {
        assertEquals(
            listOf("dock.home", "dock.vocabulary", "dock.styles", "dock.settings"),
            GlobalDockContract.items.map(GlobalDockItem::stableId),
        )
        assertEquals(
            listOf(
                MainDestination.OVERVIEW,
                MainDestination.VOCABULARY,
                MainDestination.STYLE,
                MainDestination.SETTINGS,
            ),
            GlobalDockContract.items.map(GlobalDockItem::destination),
        )
        assertEquals(
            listOf("fab.current_page", "fab.market", "fab.translation", "fab.history"),
            FabRoute.values().map(FabRoute::stableId),
        )
        assertEquals(
            PrimaryNavigationRoute.History(),
            FabRoute.HISTORY.toPrimaryNavigationRoute(),
        )
    }

    @Test
    fun globalNavigationAccessibilityLabelsRemainCallerProvidedAndLocalized() {
        val localized = GlobalNavigationAccessibilityLabels(
            dock = "导航",
            openFab = "打开导航操作",
            closeFab = "关闭导航操作",
            fabMenu = "导航操作",
        )

        assertEquals("导航", localized.dock)
        assertEquals("打开导航操作", localized.openFab)
        assertEquals("关闭导航操作", localized.closeFab)
        assertEquals("导航操作", localized.fabMenu)
    }

    @Test
    fun reducerNavigatesTypedDockAndFabRoutesWithoutStringCommands() {
        val home = PrimaryNavigationState.initial()
        val vocabulary = reducePrimaryNavigation(
            home,
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.VOCABULARY),
        ).state
        assertEquals(PrimaryNavigationRoute.Vocabulary, vocabulary.route)
        assertEquals(listOf(PrimaryNavigationRoute.Home), vocabulary.backStack)

        val styles = reducePrimaryNavigation(
            vocabulary,
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.STYLES),
        ).state
        assertEquals(PrimaryNavigationRoute.Styles(), styles.route)

        val market = reducePrimaryNavigation(
            styles,
            PrimaryNavigationIntent.OpenFabRoute(FabRoute.MARKET),
        ).state
        assertEquals(PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE), market.route)
        assertEquals(FabRoute.MARKET, market.activeFabRoute)
        assertFalse(market.fabMenuOpen)
        assertEquals(3, market.backStack.size)
    }

    @Test
    fun currentPageRouteClosesMenuWithoutChangingTheCurrentDestination() {
        val styles = reducePrimaryNavigation(
            PrimaryNavigationState.initial(),
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.STYLES),
        ).state
        val selected = reducePrimaryNavigation(
            reducePrimaryNavigation(styles, PrimaryNavigationIntent.ToggleFab).state,
            PrimaryNavigationIntent.OpenFabRoute(FabRoute.CURRENT_PAGE),
        )
        assertEquals(styles.route, selected.state.route)
        assertEquals(FabRoute.CURRENT_PAGE, selected.state.activeFabRoute)
        assertFalse(selected.state.fabMenuOpen)
        assertTrue(selected.consumed)
    }

    @Test
    fun fabExpansionIsTransientAndGlobalBackPopsRoutesBeforeLeavingRoot() {
        val open = reducePrimaryNavigation(
            PrimaryNavigationState.initial(),
            PrimaryNavigationIntent.ToggleFab,
        )
        assertTrue(open.state.fabMenuOpen)

        val closed = reducePrimaryNavigation(open.state, PrimaryNavigationIntent.Back)
        assertTrue(closed.consumed)
        assertFalse(closed.state.fabMenuOpen)
        assertEquals(PrimaryNavigationRoute.Home, closed.state.route)

        val history = reducePrimaryNavigation(
            closed.state,
            PrimaryNavigationIntent.OpenFabRoute(FabRoute.HISTORY),
        ).state
        val backHome = reducePrimaryNavigation(history, PrimaryNavigationIntent.Back)
        assertEquals(PrimaryNavigationRoute.Home, backHome.state.route)
        assertTrue(backHome.consumed)
        assertFalse(reducePrimaryNavigation(backHome.state, PrimaryNavigationIntent.Back).consumed)
    }

    @Test
    fun edgeBackAdapterCommitsOnlyTheM3CommitDecision() {
        val state = reducePrimaryNavigation(
            PrimaryNavigationState.initial(),
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.SETTINGS),
        ).state

        val committed = PrimaryNavigationBackContract.reduce(state, EdgeBackDecision.COMMIT)
        assertTrue(committed.consumed)
        assertEquals(PrimaryNavigationRoute.Home, committed.state.route)

        val rebound = PrimaryNavigationBackContract.reduce(state, EdgeBackDecision.REBOUND)
        assertTrue(rebound.consumed)
        assertEquals(state, rebound.state)
        val cancelled = PrimaryNavigationBackContract.reduce(state, EdgeBackDecision.CANCELLED)
        assertTrue(cancelled.consumed)
        assertEquals(state, cancelled.state)
        assertFalse(
            PrimaryNavigationBackContract.reduce(state, EdgeBackDecision.NONE).consumed,
        )
        val ignored = PrimaryNavigationBackContract.reduce(state, EdgeBackDecision.IGNORED)
        assertFalse(ignored.consumed)
        assertEquals(state, ignored.state)
    }

    @Test
    fun oversizedRestorationRetainsOnlyTheNewestThirtyTwoRoutesInOrder() {
        val routes = (0..40).map {
            if (it % 2 == 0) PrimaryNavigationRoute.Home else PrimaryNavigationRoute.Settings
        }
        val restoration = PrimaryNavigationRestoration(
            route = PrimaryNavigationRoute.Vocabulary,
            backStack = routes,
        )

        val restored = PrimaryNavigationState.restored(restoration)

        assertEquals(32, restoration.backStack.size)
        assertEquals(routes.takeLast(32), restoration.backStack)
        assertEquals(restoration.backStack, restored.backStack)
    }

    @Test
    fun repeatedRouteTransitionsRetainOnlyTheNewestThirtyTwoBackStackEntries() {
        var state = PrimaryNavigationState.initial()
        repeat(40) { index ->
            state = reducePrimaryNavigation(
                state,
                PrimaryNavigationIntent.SelectDock(
                    when (index % 4) {
                        0 -> GlobalDockItem.VOCABULARY
                        1 -> GlobalDockItem.SETTINGS
                        2 -> GlobalDockItem.HOME
                        else -> GlobalDockItem.STYLES
                    },
                ),
            ).state
        }

        assertEquals(32, state.backStack.size)
        // Each transition pushes the route being left. After eight moves we leave Styles.
        val cycle = listOf(
            PrimaryNavigationRoute.Styles(), PrimaryNavigationRoute.Vocabulary,
            PrimaryNavigationRoute.Settings, PrimaryNavigationRoute.Home,
        )
        assertEquals(List(32) { cycle[it % cycle.size] }, state.backStack)
    }

    @Test
    fun restorationRoundTripsTypedRouteStackAndDoesNotRestoreTransientFabExpansion() {
        var state = reducePrimaryNavigation(
            PrimaryNavigationState.initial(),
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.VOCABULARY),
        ).state
        state = reducePrimaryNavigation(
            state,
            PrimaryNavigationIntent.OpenFabRoute(FabRoute.TRANSLATION),
        ).state
        val restoration = state.restoration

        val restored = reducePrimaryNavigation(
            PrimaryNavigationState.initial().copy(enabled = false, visible = false),
            PrimaryNavigationIntent.Restore(restoration),
        ).state

        assertEquals(state.route, restored.route)
        assertEquals(state.backStack, restored.backStack)
        assertEquals(state.activeFabRoute, restored.activeFabRoute)
        assertFalse(restored.fabMenuOpen)
        assertFalse(restored.enabled)
        assertFalse(restored.visible)
        assertNotSame(state.backStack, restored.backStack)
    }

    @Test
    fun routeModelAndComponentsExposeSemanticsMotionGlassAndRequiredDimensions() {
        val root = locateComposeRoot()
        val dockSource = root.resolve("components/dock/GlobalDock.kt").readText()
        val fabSource = root.resolve("components/fab/GlobalNavigationFab.kt").readText()
        val portalSource = root.resolve("assembly/PrimaryAssembly.kt").readText()
        val navigationSource = root.resolve("navigation/PrimaryNavigation.kt").readText()

        assertTrue(dockSource.contains("GlobalDockSemantics.item"))
        assertTrue(dockSource.contains("OpenLessAccessibilitySemantics.action"))
        assertTrue(dockSource.contains("Role.Tab"))
        val design = root.resolve("designsystem/OpenLessPrimaryDock.kt").readText()
        assertTrue(dockSource.contains("OpenLessPrimaryDock(titles, selectedIndex, state.enabled, select)"))
        assertTrue(dockSource.contains("GlobalDockContract.selectedIndex(state.route)"))
        assertTrue(dockSource.contains("state.enabled && index in items.indices && index != selectedIndex"))
        assertTrue(dockSource.contains("PrimaryNavigationIntent.SelectDock(items[index])"))
        assertTrue(dockSource.contains(".focusable(enabled = enabled)"))
        assertTrue(dockSource.contains("if (!event.nativeKeyEvent.isCanceled) activate()"))
        assertTrue(dockSource.contains("if (!focused) armed = null"))
        assertTrue(dockSource.contains(".height(PrimaryDockLayout.height)"))
        assertTrue(dockSource.contains(".width(PrimaryDockLayout.gap)"))
        assertTrue(dockSource.contains(".width(tokens.spacing.fab)"))
        assertTrue(dockSource.contains(".fillMaxWidth()"))
        assertTrue(dockSource.contains("GlobalNavigationAccessibilityLabels"))
        assertFalse(dockSource.contains("Primary navigation"))
        assertFalse(dockSource.contains("tokens.spacing.tabBar"))
        assertTrue(design.contains("val clearance = 104.dp"))
        assertTrue(design.contains("val height = 56.dp"))
        assertTrue(design.contains("val side = 14.dp"))
        assertTrue(design.contains("val gap = 10.dp"))
        assertTrue(design.contains("sampled = tokens.glass.enabled"))
        assertTrue(design.contains("selection = colors.dockSelection"))
        assertTrue(fabSource.contains("tokens.spacing.fab"))
        assertTrue(fabSource.contains("OpenLessFloatingActionButton"))
        assertTrue(portalSource.contains("GlobalFabSemantics.route"))
        assertTrue(portalSource.contains("OpenLessGlassSurface"))
        assertTrue(portalSource.contains("PrimaryNavigationIntent.CloseFab"))
        assertTrue(fabSource.contains("OpenLessAccessibilitySemantics.action"))
        assertTrue(fabSource.contains("GlobalNavigationAccessibilityLabels"))
        assertFalse(fabSource.contains("Open navigation actions"))
        assertFalse(fabSource.contains("Close navigation actions"))
        assertFalse(fabSource.contains("Navigation actions"))
        val portal = root.resolve("assembly/PrimaryAssembly.kt").readText().substringAfter("internal fun FabPortal(")
        assertTrue(portal.contains("send(PrimaryNavigationIntent.OpenFabRoute(route))"))
        assertTrue(fabSource.contains("enabled = state.enabled"))
        assertTrue(fabSource.contains("invisibleToUser"))
        assertTrue(navigationSource.contains("MainDockModel.label"))
        assertTrue(navigationSource.contains("MainDestination.HISTORY"))
        assertTrue(navigationSource.contains("PrimaryNavigationBackContract"))
        assertTrue(navigationSource.contains("FabRoute.CURRENT_PAGE"))
        assertFalse(navigationSource.contains("MainDockModel.kt"))
    }

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
