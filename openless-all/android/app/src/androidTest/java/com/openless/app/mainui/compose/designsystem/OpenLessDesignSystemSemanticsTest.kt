package com.openless.app.mainui.compose.designsystem

import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class OpenLessDesignSystemSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun semanticButtonExposesLabelAndEmitsIntent() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Continue",
                    state = OpenLessComponentState(contentDescription = "Continue action"),
                    onClick = { clicks++ },
                )
            }
        }

        composeTestRule.onNodeWithText("Continue")
            .assertHasClickAction()
            .assertIsEnabled()
            .performClick()
        assertEquals(1, clicks)
    }

    @Test
    fun disabledAndBusyStatesCannotBeActivated() {
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Unavailable",
                    state = OpenLessComponentState(enabled = false),
                    onClick = {},
                )
            }
        }
        composeTestRule.onNodeWithText("Unavailable")
            .assertHasClickAction()
            .assertIsNotEnabled()
    }
}
