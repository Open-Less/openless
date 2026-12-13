package com.openless.app.mainui.compose.secondary.market

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
import org.junit.Test

class StyleMarketStateTest {
    @Test
    fun routeContractKeepsDockHiddenAndBottomSearchAtFortyEightDp() {
        assertTrue(!StyleMarketRouteContract.DOCK_IS_VISIBLE)
        assertEquals(48, StyleMarketRouteContract.SEARCH_CLEARANCE_DP)
        assertTrue(StyleMarketRouteContract.USES_CONTAINER_TRANSFORM)
    }

    @Test
    fun installUpdatesOnlyTheMatchingCardAndPreservesQueryAndOrder() {
        val page = StyleMarketPage(
            total = 2,
            values = listOf(
                StyleMarketItem("one", "One", "First", 10),
                StyleMarketItem("two", "Two", "Second", 20),
            ),
        )
        var state = StyleMarketState(
            content = StyleMarketContent.Ready(page),
            query = "needle",
        )
        state = reduceStyleMarket(state, StyleMarketIntent.Install("two")).state
        val generation = state.installGeneration
        val result = reduceStyleMarket(
            state,
            StyleMarketIntent.InstallSucceeded(
                generation,
                StyleMarketItem("two", "Two", "Second", 21, installed = true),
            ),
        )
        val ready = result.state.content as StyleMarketContent.Ready
        assertEquals("needle", result.state.query)
        assertEquals(listOf("one", "two"), ready.page.items.map(StyleMarketItem::id))
        assertEquals(10, ready.page.items.first().downloads)
        assertTrue(ready.page.items[1].installed)
        assertNull(result.state.pendingInstallStyleId)
    }

    @Test
    fun staleInstallCompletionCannotReplaceARefreshedList() {
        val page = StyleMarketPage(1, listOf(StyleMarketItem("one", "One", "First", 10)))
        var state = StyleMarketState(content = StyleMarketContent.Ready(page))
        state = reduceStyleMarket(state, StyleMarketIntent.Install("one")).state
        val installGeneration = state.installGeneration
        state = reduceStyleMarket(state, StyleMarketIntent.Refresh).state
        val result = reduceStyleMarket(
            state,
            StyleMarketIntent.InstallSucceeded(
                installGeneration,
                StyleMarketItem("one", "One", "First", 11, installed = true),
            ),
        )
        assertEquals(state, result.state)
        assertNull(result.effect)
    }

    @Test
    fun refreshFencesInstallBeforePageCompletionAndLeavesNoPendingInstall() {
        val page = StyleMarketPage(1, listOf(StyleMarketItem("one", "One", "First", 10)))
        var state = StyleMarketState(content = StyleMarketContent.Ready(page))
        state = reduceStyleMarket(state, StyleMarketIntent.Install("one")).state
        val staleGeneration = state.installGeneration
        state = reduceStyleMarket(state, StyleMarketIntent.Refresh).state

        assertNull(state.pendingInstallStyleId)
        val completion = reduceStyleMarket(
            state,
            StyleMarketIntent.InstallSucceeded(
                staleGeneration,
                StyleMarketItem("one", "One", "First", 11, installed = true),
            ),
        )
        assertEquals(state, completion.state)
        assertNull(completion.effect)
    }

    @Test
    fun refreshFencesInstallAfterTheNewPageHasArrived() {
        val original = StyleMarketPage(1, listOf(StyleMarketItem("one", "One", "First", 10)))
        val refreshed = StyleMarketPage(1, listOf(StyleMarketItem("one", "One", "Fresh", 12)))
        var state = StyleMarketState(content = StyleMarketContent.Ready(original))
        state = reduceStyleMarket(state, StyleMarketIntent.Install("one")).state
        val staleGeneration = state.installGeneration
        val refresh = reduceStyleMarket(state, StyleMarketIntent.Refresh)
        state = reduceStyleMarket(
            refresh.state,
            StyleMarketIntent.LoadSucceeded(refresh.state.requestGeneration, refreshed),
        ).state

        val completion = reduceStyleMarket(
            state,
            StyleMarketIntent.InstallSucceeded(
                staleGeneration,
                StyleMarketItem("one", "One", "Stale install", 99, installed = true),
            ),
        )
        assertEquals(state, completion.state)
        assertEquals(refreshed, (completion.state.content as StyleMarketContent.Ready).page)
    }

    @Test
    fun screenExposesTypedSemanticsAndDoesNotOwnPlatformCapabilities() {
        assertEquals("openless.market.secondary.search", StyleMarketSemantics.SEARCH)
        assertEquals("openless.market.secondary.detail.install", StyleMarketSemantics.DETAIL_INSTALL)
        assertEquals(3f, StyleMarketSemantics.DETAIL_MODAL_BARRIER_Z_INDEX)
    }

    @Test
    fun pageRejectsDuplicateIdsUsedAsLazyColumnKeys() {
        assertThrows(IllegalArgumentException::class.java) {
            StyleMarketPage(
                total = 2,
                values = listOf(
                    StyleMarketItem("same", "One", "First", 1),
                    StyleMarketItem("same", "Two", "Second", 2),
                ),
            )
        }
    }
}
