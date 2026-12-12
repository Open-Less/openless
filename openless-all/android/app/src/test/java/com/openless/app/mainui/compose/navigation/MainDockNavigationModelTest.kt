package com.openless.app.mainui.compose.navigation

import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.StyleSection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class MainDockNavigationModelTest {
    private val labels = DockLabels(
        overview = "Overview", history = "History", vocabulary = "Words", settings = "Settings",
        style = "Style", myStyles = "My styles", marketplace = "Market", translation = "Translate",
    )

    @Test
    fun initialRouteDerivesCollapsedPlanAndSingleSelection() {
        val state = MainDockUiState.initial(labels)
        assertEquals(MainDestination.OVERVIEW, state.route.destination)
        assertFalse(state.expanded)
        assertEquals(1, state.selectedEntries.size)
        assertEquals(MainDestination.OVERVIEW, state.selectedEntries.single().destination)
        assertEquals(
            listOf(MainDestination.OVERVIEW, MainDestination.HISTORY,
                MainDestination.VOCABULARY, MainDestination.SETTINGS),
            state.plan.primary.map { it.destination },
        )
        assertEquals(listOf(MainDestination.STYLE), state.plan.styles.map { it.destination })
    }

    @Test
    fun styleRouteDerivesExpandedPlanAndSingleSectionSelection() {
        val state = MainDockUiState.initial(labels).copy(
            route = MainRoute(MainDestination.STYLE, StyleSection.MARKETPLACE),
        )
        assertTrue(state.expanded)
        assertEquals(listOf(MainDestination.VOCABULARY), state.plan.primary.map { it.destination })
        assertEquals(StyleSection.values().toList(), state.plan.styles.map { it.section })
        assertEquals(1, state.selectedEntries.size)
        assertEquals(StyleSection.MARKETPLACE, state.selectedEntries.single().section)
    }

    @Test
    fun navigationUsesTypedDomainIdentifiersAndDuplicateIsNoOp() {
        val initial = MainDockUiState.initial(labels)
        val history = reduceMainDock(initial, MainDockIntent.Navigate(MainDestination.HISTORY)).state
        assertEquals(MainDestination.HISTORY, history.route.destination)
        assertEquals(listOf(initial.route.routeKey()), history.backStack)

        val duplicate = reduceMainDock(history, MainDockIntent.Navigate(MainDestination.HISTORY))
        assertSame(history, duplicate.state)
        assertTrue(duplicate.consumed)

        val market = reduceMainDock(
            history,
            MainDockIntent.SelectStyleSection(StyleSection.MARKETPLACE),
        ).state
        assertEquals(MainDestination.STYLE, market.route.destination)
        assertEquals(StyleSection.MARKETPLACE, market.route.section)
    }

    @Test
    fun invalidRouteFallsBackWithoutCreatingASecondRouteNamespace() {
        assertEquals(MainRoute.INITIAL, MainRoute.fromRouteKey(null))
        assertEquals(MainRoute.INITIAL, MainRoute.fromRouteKey("not-a-route"))
        assertEquals(
            MainRoute(MainDestination.HISTORY, StyleSection.MY_STYLES),
            MainRoute.fromRouteKey("HISTORY:unknown"),
        )
    }

    @Test
    fun backPopsInOrderThenFallsBackToOverviewAndLeavesRootUnconsumed() {
        val initial = MainDockUiState.initial(labels)
        val history = reduceMainDock(initial, MainDockIntent.Navigate(MainDestination.HISTORY)).state
        val settings = reduceMainDock(history, MainDockIntent.Navigate(MainDestination.SETTINGS)).state

        val popHistory = reduceMainDock(settings, MainDockIntent.Back)
        assertTrue(popHistory.consumed)
        assertEquals(MainDestination.HISTORY, popHistory.state.route.destination)
        assertEquals(listOf(initial.route.routeKey()), popHistory.state.backStack)

        val popOverview = reduceMainDock(popHistory.state, MainDockIntent.Back)
        assertEquals(MainDestination.OVERVIEW, popOverview.state.route.destination)
        assertTrue(popOverview.consumed)
        assertFalse(reduceMainDock(popOverview.state, MainDockIntent.Back).consumed)
    }

    @Test
    fun backStackIsCappedAtThirtyTwoEntries() {
        var state = MainDockUiState.initial(labels)
        repeat(40) { index ->
            state = reduceMainDock(
                state,
                MainDockIntent.Navigate(
                    when (index % 4) {
                        0 -> MainDestination.HISTORY
                        1 -> MainDestination.SETTINGS
                        2 -> MainDestination.VOCABULARY
                        else -> MainDestination.OVERVIEW
                    },
                ),
            ).state
        }
        assertEquals(32, state.backStack.size)
    }

    @Test
    fun constructionDefensivelyCopiesBackStackAndReducerReturnsAnIndependentSnapshot() {
        val source = mutableListOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES")
        val state = MainDockUiState(
            route = MainRoute(MainDestination.SETTINGS),
            labels = labels,
            backStack = source,
        )

        source.clear()
        assertEquals(listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), state.backStack)

        val reduced = reduceMainDock(state, MainDockIntent.Back).state
        assertEquals(MainDestination.HISTORY, reduced.route.destination)
        assertEquals(listOf("OVERVIEW:MY_STYLES"), reduced.backStack)
        assertNotSame(state.backStack, reduced.backStack)
        assertEquals(listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), state.backStack)
    }

    @Test
    fun constructionCapsExternalBackStackAndBackStillPopsTheRetainedTail() {
        val source = MutableList(33) { "OVERVIEW:MY_STYLES" }.apply {
            set(31, "HISTORY:MY_STYLES")
            set(32, "SETTINGS:MY_STYLES")
        }
        val state = MainDockUiState(
            route = MainRoute(MainDestination.VOCABULARY),
            labels = labels,
            backStack = source,
        )

        assertEquals(32, state.backStack.size)
        val reduced = reduceMainDock(state, MainDockIntent.Back).state
        assertEquals(MainDestination.SETTINGS, reduced.route.destination)
        assertEquals(31, reduced.backStack.size)
        assertEquals("HISTORY:MY_STYLES", reduced.backStack.last())
    }

    @Test
    fun copyRetainsEnabledAndVisibilityContractWhileSnapshottingHistory() {
        val initial = MainDockUiState.initial(labels).copy(enabled = false, visible = false)
        val source = mutableListOf("OVERVIEW:MY_STYLES")
        val copied = initial.copy(backStack = source)

        source.clear()
        assertFalse(copied.enabled)
        assertFalse(copied.visible)
        assertEquals(listOf("OVERVIEW:MY_STYLES"), copied.backStack)
    }

    @Test
    fun everyRenderedEntryHasExactlyOneSelectionAcrossAllRoutes() {
        for (destination in MainDestination.values()) {
            for (section in StyleSection.values()) {
                val state = MainDockUiState.initial(labels).copy(route = MainRoute(destination, section))
                assertEquals(1, state.selectedEntries.size)
            }
        }
    }
}
