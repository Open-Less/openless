package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.LayoutDirection
import com.openless.app.mainui.compose.designsystem.mochi.PosterPageControl
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class PosterControlsSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun illustrationRolesFollowTheVisibleKeyPillAndChipsAcrossAppearances() {
        val page = mutableIntStateOf(0)
        val theme = mutableStateOf(OpenLessMochiAdapter.tokens())
        // Mount the production scene directly: the carousel deliberately clears art semantics.
        composeTestRule.setContent {
            OpenLessTheme(theme.value) { PosterIllustration(page.intValue, wave = null) }
        }
        for (dark in listOf(false, true)) {
            for (preferences in listOf(
                OpenLessAccessibilityPreferences(),
                OpenLessAccessibilityPreferences(reduceTransparency = true, reduceMotion = true),
                OpenLessAccessibilityPreferences(forcedColors = true),
            )) {
                val tokens = OpenLessMochiAdapter.tokens(OpenLessAppearance(dark, preferences))
                val colors = tokens.colors
                val forced = preferences.forcedColors
                composeTestRule.runOnIdle { theme.value = tokens; page.intValue = 0 }
                assertPaint("换行",
                    if (forced) colors.accent else Color(0xFF006EE6),
                    if (forced) colors.onAccent else Color.White,
                    minContrast = 4.5f,
                )
                assertPaint("空格", if (dark) colors.surfaceMuted else colors.surfaceElevated, colors.contentPrimary)
                val pill = composeTestRule.onNodeWithTag("poster.keyboard.style", useUnmergedTree = true)
                    .captureToImage().toPixelMap()
                val edge = tokens.glass.border.compositeOver(tokens.glass.container)
                assertTrue("style pill edge", pill[pill.width / 2, 0].near(edge))
                assertPaint("口语精简", tokens.glass.container, colors.contentPrimary)

                composeTestRule.runOnIdle { page.intValue = 1 }
                assertPaint("EN 实时翻译", colors.accentContainer.compositeOver(colors.surfaceElevated), colors.onAccentContainer)
                val teal = Color(0xFF30B0C7)
                assertPaint("邮件纪要",
                    if (forced) colors.accent else teal.copy(alpha = 0.14f).compositeOver(colors.surfaceElevated),
                    if (forced) colors.onAccent else if (dark) Color(0xFF40CBE0) else Color(0xFF007080),
                    minContrast = if (!forced && !dark) 4.5f else null,
                )

                composeTestRule.runOnIdle { page.intValue = 2 }
                val green = Color(0xFF34C759)
                assertPaint("E2EE 同步",
                    if (forced) colors.accent else green.copy(alpha = 0.14f).compositeOver(colors.surface),
                    if (forced) colors.onAccent else if (dark) colors.success else Color(0xFF106636),
                    minContrast = 4.5f,
                )
                assertPaint("OpenLess", colors.accentContainer.compositeOver(colors.surfaceElevated), colors.onAccentContainer)
            }
        }
    }

    private fun assertPaint(label: String, fill: Color, ink: Color, minContrast: Float? = null) {
        val node = composeTestRule.onNodeWithText(label, useUnmergedTree = true)
        val layouts = mutableListOf<TextLayoutResult>()
        node.performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
        val actualInk = layouts.single().layoutInput.style.color
        assertEquals(label, ink, actualInk)
        // Check the background between glyphs, not a particular font's rasterized outlines.
        val pixels = node.captureToImage().toPixelMap()
        var matching = 0
        val fg = if (minContrast != null) actualInk.luminance() else null
        var lowestContrast = Float.POSITIVE_INFINITY
        for (y in 0 until pixels.height) for (x in 0 until pixels.width) {
            val background = pixels[x, y]
            if (!background.near(fill)) continue
            matching++
            if (fg != null) {
                val bg = background.luminance()
                val contrast = (maxOf(fg, bg) + 0.05f) / (minOf(fg, bg) + 0.05f)
                lowestContrast = minOf(lowestContrast, contrast)
            }
        }
        assertTrue("$label fill", matching > pixels.width * pixels.height / 5)
        if (minContrast != null) assertTrue("$label contrast: $lowestContrast", lowestContrast >= minContrast)
    }

    private fun Color.near(expected: Color): Boolean =
        abs(red - expected.red) < 0.012f && abs(green - expected.green) < 0.012f && abs(blue - expected.blue) < 0.012f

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
