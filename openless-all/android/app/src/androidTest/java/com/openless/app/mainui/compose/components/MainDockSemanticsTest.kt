package com.openless.app.mainui.compose.components

import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertDoesNotExist
import androidx.compose.ui.test.assertExists
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.openless.app.mainui.components.DockLabels
import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.StyleSection
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import com.openless.app.mainui.compose.navigation.MainDockIntent
import com.openless.app.mainui.compose.navigation.MainDockUiState
import com.openless.app.mainui.compose.navigation.MainRoute
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class MainDockSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    private val labels = DockLabels(
        "Overview", "History", "Words", "Settings", "Style", "My styles", "Market", "Translate",
    )

    @Test
    fun collapsedDockExposesStableTagsSelectionAndTypedIntent() {
        val intents = mutableListOf<MainDockIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                MainDock(MainDockUiState.initial(labels), intents::add)
            }
        }

        onNodeWithTag(MainDockSemantics.ROOT).assertExists()
        onNodeWithTag(MainDockSemantics.destination(MainDestination.OVERVIEW))
            .assertHasClickAction()
            .assertIsEnabled()
            .assertIsSelected()
            .assertContentDescriptionEquals("Overview")
            .performClick()
        onNodeWithTag(MainDockSemantics.destination(MainDestination.HISTORY)).performClick()

        assertEquals(listOf(MainDockIntent.Navigate(MainDestination.HISTORY)), intents)
    }

    @Test
    fun expandedDockRendersOnlyExpandedEntriesAndOneSelectedSection() {
        composeTestRule.setContent {
            OpenLessTheme {
                MainDock(
                    MainDockUiState.initial(labels).copy(
                        route = MainRoute(MainDestination.STYLE, StyleSection.MY_STYLES),
                    ),
                    onIntent = {},
                )
            }
        }

        onNodeWithTag(MainDockSemantics.destination(MainDestination.VOCABULARY)).assertExists()
        onNodeWithTag(MainDockSemantics.destination(MainDestination.STYLE)).assertDoesNotExist()
        onNodeWithTag(MainDockSemantics.style(StyleSection.MY_STYLES)).assertIsSelected()
        onNodeWithTag(MainDockSemantics.style(StyleSection.MARKETPLACE)).assertExists()
    }

    @Test
    fun hiddenDockHasNoActionableDescendants() {
        composeTestRule.setContent {
            OpenLessTheme {
                MainDock(MainDockUiState.initial(labels).copy(visible = false), onIntent = {})
            }
        }

        onNodeWithTag(MainDockSemantics.ROOT).assertExists()
        onNodeWithTag(MainDockSemantics.destination(MainDestination.OVERVIEW)).assertDoesNotExist()
        onNodeWithTag(MainDockSemantics.destination(MainDestination.HISTORY)).assertDoesNotExist()
    }

    @Test
    fun disabledDockKeepsContentDescriptionAndRoleButCannotActivate() {
        composeTestRule.setContent {
            OpenLessTheme {
                MainDock(MainDockUiState.initial(labels).copy(enabled = false), onIntent = {})
            }
        }

        onNodeWithTag(MainDockSemantics.destination(MainDestination.HISTORY))
            .assertIsNotEnabled()
            .assertContentDescriptionEquals("History")
    }
}
