package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.LayoutDirection
import com.openless.app.mainui.compose.designsystem.mochi.PosterPageControl
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class PosterControlsSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    private fun mountControl(
        direction: LayoutDirection,
        initialPageOffsetFraction: Float = 0f,
        onSelect: (Int) -> Unit,
    ) {
        composeTestRule.setContent {
            OpenLessTheme {
                val tokens = OpenLessTheme.tokens
                CompositionLocalProvider(LocalLayoutDirection provides direction) {
                    val pager = rememberPagerState(
                        initialPage = 1,
                        initialPageOffsetFraction = initialPageOffsetFraction,
                    ) { 3 }
                    PosterPageControl(
                        state = pager,
                        modifier = Modifier.testTag(CONTROL_TAG),
                        targetHeight = tokens.spacing.touchTarget,
                        active = tokens.colors.contentPrimary,
                        inactive = tokens.colors.contentTertiary,
                        track = tokens.colors.surfaceMuted,
                        onSelect = onSelect,
                    )
                }
            }
        }
        composeTestRule.waitForIdle()
    }

    @Test
    fun directTapInsideActiveCapsuleKeepsCurrentPageInLtr() {
        val selections = mutableListOf<Int>()
        mountControl(LayoutDirection.Ltr) { selections += it }

        composeTestRule.onNodeWithTag(CONTROL_TAG).performTouchInput {
            val capsuleTap = width * (9.5f / 70f)
            click(center + Offset(capsuleTap, 0f))
        }

        composeTestRule.runOnIdle { assertEquals(listOf(1), selections) }
    }

    @Test
    fun directTapInsideActiveCapsuleKeepsCurrentPageInRtl() {
        val selections = mutableListOf<Int>()
        mountControl(LayoutDirection.Rtl) { selections += it }

        composeTestRule.onNodeWithTag(CONTROL_TAG).performTouchInput {
            val capsuleTap = width * (9.5f / 70f)
            // The next logical page's dot sits to the physical left in RTL.
            click(center - Offset(capsuleTap, 0f))
        }

        composeTestRule.runOnIdle { assertEquals(listOf(1), selections) }
    }

    @Test
    fun rtlScrubToPhysicalLeftCommitsLogicalNextPageOnce() {
        val selections = mutableListOf<Int>()
        mountControl(LayoutDirection.Rtl) { selections += it }
        val control = composeTestRule.onNodeWithTag(CONTROL_TAG)

        control.performTouchInput { down(center) }
        composeTestRule.mainClock.advanceTimeBy(360L)
        composeTestRule.waitForIdle()
        control.performTouchInput {
            moveTo(Offset(width * 0.24f, center.y), delayMillis = 360L)
            up()
        }

        composeTestRule.runOnIdle { assertEquals(listOf(2), selections) }
    }

    @Test
    fun rtlCancelledScrubDoesNotCommit() {
        val selections = mutableListOf<Int>()
        mountControl(LayoutDirection.Rtl) { selections += it }
        val control = composeTestRule.onNodeWithTag(CONTROL_TAG)

        control.performTouchInput { down(center) }
        composeTestRule.mainClock.advanceTimeBy(360L)
        composeTestRule.waitForIdle()
        control.performTouchInput {
            moveTo(Offset(width * 0.24f, center.y), delayMillis = 360L)
            cancel()
        }

        composeTestRule.runOnIdle { assertEquals(emptyList<Int>(), selections) }
    }

    @Test
    fun fractionalPositionUsesVisibleActiveCapsuleWidthForDirectTap() {
        val selections = mutableListOf<Int>()
        mountControl(LayoutDirection.Ltr, initialPageOffsetFraction = 0.4f) { selections += it }

        composeTestRule.onNodeWithTag(CONTROL_TAG).performTouchInput {
            val capsuleTap = width * (9.5f / 70f)
            click(center + Offset(capsuleTap, 0f))
        }

        composeTestRule.runOnIdle { assertEquals(listOf(2), selections) }
    }

    private companion object {
        const val CONTROL_TAG = "poster.page.control"
    }
}
