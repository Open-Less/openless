package com.openless.app.mainui.compose.screens.style

import androidx.compose.ui.test.assertDoesNotExist
import androidx.compose.ui.test.assertExists
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class StyleScreenSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun unsupportedMarketplaceIsVisibleAndDoesNotPretendToBeAList() {
        val ready = StyleContentState.Ready(
            StylePage.bounded(
                total = 1,
                items = listOf(StyleItem("one", "Forged", "", true)),
            ),
        )
        composeTestRule.setContent {
            OpenLessTheme {
                StyleScreen(StyleUiState(StyleRoute.MARKETPLACE, ready), onIntent = {})
            }
        }

        onNodeWithTag(StyleSemantics.UNAVAILABLE)
            .assertExists()
            .assertTextContains("Marketplace is not connected")
        onNodeWithTag(StyleSemantics.LIST).assertDoesNotExist()
    }

    @Test
    fun myStylesListAndRouteSelectionUseTypedIntents() {
        val intents = mutableListOf<StyleIntent>()
        val state = StyleUiState(
            route = StyleRoute.MY_STYLES,
            content = StyleContentState.Ready(
                StylePage.bounded(
                    total = 2,
                    items = listOf(
                        StyleItem("one", "Local", "Stored locally", true),
                        StyleItem("two", "Remote", "", false),
                    ),
                ),
            ),
        )
        composeTestRule.setContent {
            OpenLessTheme { StyleScreen(state, intents::add) }
        }

        onNodeWithTag(StyleSemantics.LIST).assertExists()
        onNodeWithTag(StyleSemantics.item(0))
            .assertExists()
            .assertTextContains("Local")
        onNodeWithTag(StyleSemantics.route(StyleRoute.MARKETPLACE)).performClick()

        assertEquals(
            listOf(StyleIntent.SelectRoute(StyleRoute.MARKETPLACE)),
            intents,
        )
    }
}
