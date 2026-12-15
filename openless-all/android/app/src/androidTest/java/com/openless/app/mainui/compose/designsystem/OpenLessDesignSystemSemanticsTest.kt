package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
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

    @Test
    fun slotKeepsItsNameAndSelectionWithOneTouchOwner() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton(
                    label = "Choose language",
                    state = OpenLessComponentState(selected = true, stateDescription = "Current"),
                    onClick = { clicks++ },
                    content = { BasicText("English") },
                )
            }
        }
        composeTestRule.onNodeWithText("English").assertIsSelected().assertHasClickAction()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Current"))
        composeTestRule.onNodeWithContentDescription("Choose language").performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(1, clicks) }
    }

    @Test
    fun busyActionKeepsProgressAndRejectsTouch() {
        var clicks = 0
        composeTestRule.setContent {
            OpenLessTheme {
                OpenLessSemanticButton("Saving", state = OpenLessComponentState(busy = true), onClick = { clicks++ })
            }
        }
        composeTestRule.onNodeWithText("Saving").assertIsNotEnabled().assertHasClickAction()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ProgressBarRangeInfo, ProgressBarRangeInfo.Indeterminate))
            .performTouchInput { click() }
        composeTestRule.runOnIdle { assertEquals(0, clicks) }
    }
}
