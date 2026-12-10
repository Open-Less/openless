package com.openless.app.mainui.compose.foundation

import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class OpenLessFoundationSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun actionExposesStateInAndIntentOutSemantics() {
        val intents = mutableListOf<OpenLessFoundationIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessFoundationPreview(
                    state = OpenLessFoundationState(
                        title = "Foundation",
                        actionLabel = "Continue"
                    ),
                    onIntent = intents::add
                )
            }
        }

        composeTestRule.onNodeWithText("Foundation").assertTextEquals("Foundation")
        composeTestRule.onNodeWithText("Continue")
            .assertHasClickAction()
            .assertIsEnabled()
            .performClick()
        assertEquals(listOf(OpenLessFoundationIntent.ActionClick), intents)
    }

    @Test
    fun disabledActionRemainsInaccessibleToActivation() {
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessFoundationPreview(
                    state = OpenLessFoundationState(
                        title = "Foundation",
                        actionLabel = "Continue",
                        action = OpenLessComponentState(enabled = false)
                    ),
                    onIntent = {}
                )
            }
        }

        composeTestRule.onNodeWithText("Continue")
            .assertHasClickAction()
            .assertIsNotEnabled()
    }
}
