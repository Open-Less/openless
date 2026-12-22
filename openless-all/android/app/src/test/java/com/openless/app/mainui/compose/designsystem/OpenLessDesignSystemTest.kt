package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.assembly.shellAccessibility
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OpenLessDesignSystemTest {
    @Test
    fun wireframeGeometryIsProductOwnedAndPinned() {
        val tokens = OpenLessMochiAdapter.tokens()
        assertEquals(16f, tokens.spacing.page.value)
        assertEquals(24f, tokens.spacing.section.value)
        assertEquals(16f, tokens.spacing.card.value)
        assertEquals(80f, tokens.spacing.dockClearance.value)
        assertEquals(54f, tokens.spacing.statusBar.value)
        assertEquals(52f, tokens.spacing.navigationBar.value)
        assertEquals(62f, tokens.spacing.tabBar.value)
        assertEquals(56f, tokens.spacing.fab.value)
        assertEquals(48f, tokens.spacing.searchBar.value)
        assertEquals(393, tokens.baselineWidth)
        assertEquals(852, tokens.baselineHeight)
        assertEquals(RoundedCornerShape(26.dp), tokens.shapes.card)
        assertEquals(RoundedCornerShape(32.dp), tokens.shapes.sheet)
        assertEquals(20.sp, tokens.typography.titleSmall.fontSize)
        assertEquals(48.dp, tokens.spacing.touchTarget)
    }

    @Test
    fun semanticStatesAndAccessibilityModesRemainTyped() {
        val normal = OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = true))
        val reduced = OpenLessMochiAdapter.tokens(
            OpenLessAppearance(
                dark = true,
                accessibility = OpenLessAccessibilityPreferences(
                    reduceMotion = true,
                    reduceTransparency = true,
                ),
            ),
        )
        val forced = OpenLessMochiAdapter.tokens(
            OpenLessAppearance(
                accessibility = OpenLessAccessibilityPreferences(forcedColors = true),
            ),
        )

        assertFalse(normal.motion.reduced)
        assertEquals(0, reduced.motion.screenMillis)
        assertTrue(reduced.glass.usesSolidFallback)
        assertEquals(reduced.colors.surface, reduced.colors.glassContainer)
        assertNotEquals(normal.colors.contentPrimary, forced.colors.contentSecondary)
        val forcedDark = OpenLessMochiAdapter.tokens(
            OpenLessAppearance(
                dark = true,
                accessibility = OpenLessAccessibilityPreferences(forcedColors = true),
            ),
        )
        assertEquals(Color.Black, forcedDark.colors.onAccent)
        assertTrue(OpenLessComponentState(selected = true).selected)
        assertFalse(OpenLessComponentState(enabled = false).enabled)
        assertEquals("ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3", OpenLessMochiAdapter.PINNED_SOURCE_REVISION)
    }

    @Test
    fun canvasAndMotionDoNotDependOnSamplingOrTransparency() {
        val sky = OpenLessMochiAdapter.tokens()
        val plain = OpenLessMochiAdapter.tokens(OpenLessAppearance(lightCanvas = OpenLessLightCanvas.PLAIN), true)
        val dark = OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = true), true)
        assertEquals(Color(0xFFEFF4FA), sky.colors.canvas)
        assertFalse(sky.colors.isFlat)
        assertEquals(Color(0xFFECEEF2), plain.colors.canvas)
        assertEquals(Color.Black, dark.colors.canvas)
        assertEquals(Color(0xFF1C1C1E), dark.colors.surface)
        for (tokens in listOf(plain, dark)) {
            assertTrue(tokens.colors.isFlat)
            assertTrue(tokens.glass.enabled)
            assertFalse(tokens.motion.reducedTransparency)
        }
        assertEquals(280, sky.motion.backdropMillis)
        assertEquals(220, sky.motion.skyMillis)
        assertEquals(110, sky.motion.skyExitMillis)
    }

    @Test
    fun shellMotionFollowsEachSampleWithoutFeedingTheLastProjectionBack() {
        val normal = OpenLessMochiAdapter.tokens()
        val forced = OpenLessMochiAdapter.tokens(OpenLessAppearance(
            accessibility = OpenLessAccessibilityPreferences(reduceMotion = true),
        ))
        fun sample(parent: OpenLessTokens, systemReduced: Boolean, expected: Boolean) {
            val preferences = shellAccessibility(parent, systemReduced)
            assertEquals(parent.appearance.accessibility.copy(reduceMotion = expected), preferences)
            val appearance = parent.appearance.copy(accessibility = preferences)
            val body = OpenLessMochiAdapter.tokens(appearance)
            val floating = OpenLessMochiAdapter.tokens(appearance, backdropAvailable = true)
            assertEquals(body.motion, floating.motion)
            assertEquals(expected, body.motion.reduced)
            assertEquals(if (expected) 0 else 280, body.motion.backdropMillis)
            assertEquals(if (expected) 0 else 340, floating.motion.panelMillis)
            assertFalse(body.glass.enabled)
            assertTrue(floating.glass.enabled)
        }

        sample(normal, true, true) // Cold start at zero scale.
        sample(normal, false, false)
        sample(normal, true, true)
        sample(normal, false, false)

        sample(forced, false, true)
        sample(forced, true, true)
        sample(forced, false, true)
        sample(normal, false, false) // Release while enabled.
        sample(forced, true, true)
        sample(normal, true, true) // Release while still at zero.
        sample(normal, false, false)

        val otherFlags = OpenLessAccessibilityPreferences(reduceTransparency = true, forcedColors = true, flatDark = true)
        val parent = OpenLessMochiAdapter.tokens(OpenLessAppearance(accessibility = otherFlags))
        assertEquals(otherFlags.copy(reduceMotion = true), shellAccessibility(parent, true))
        assertEquals(otherFlags, shellAccessibility(parent, false))
    }

    @Test
    fun rendererCapabilityIsNotAnAccessibilityPreference() {
        val flags = listOf(false, true)
        for (available in flags) for (reduce in flags) for (contrast in flags) for (motion in flags) {
            val preferences = OpenLessAccessibilityPreferences(
                reduceTransparency = reduce, forcedColors = contrast, reduceMotion = motion,
            )
            val tokens = OpenLessMochiAdapter.tokens(OpenLessAppearance(accessibility = preferences), available)
            assertEquals(reduce, tokens.motion.reducedTransparency)
            assertEquals(motion, tokens.motion.reduced)
            assertEquals(available && !reduce && !contrast, tokens.glass.enabled)
            if (tokens.glass.usesSolidFallback) {
                assertEquals(tokens.colors.surface, tokens.glass.container)
                assertEquals(0.dp, tokens.glass.blurRadius)
            } else {
                assertTrue(tokens.glass.container.alpha < 1f)
                assertEquals(tokens.colors.glassContainer, tokens.glass.container)
            }
            if (motion) {
                assertEquals(0, tokens.motion.backdropMillis)
                assertEquals(0, tokens.motion.skyMillis)
                assertEquals(0, tokens.motion.skyExitMillis)
            }
            if (contrast) {
                assertTrue(tokens.colors.isFlat)
                assertNotEquals(tokens.colors.disabledContainer, tokens.colors.disabledContent)
                assertNotEquals(tokens.colors.accentContainer, tokens.colors.onAccentContainer)
            }
        }
    }

    @Test
    fun unsupportedGlassIsAnExplicitSolidFallback() {
        val tokens = OpenLessMochiAdapter.tokens()

        assertTrue(tokens.glass.usesSolidFallback)
        assertEquals(tokens.colors.surface, tokens.glass.container)
        assertEquals(0f, tokens.glass.blurRadius.value)
    }
}
