package com.openless.app.mainui.compose.designsystem

import androidx.compose.ui.graphics.Color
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
    fun unsupportedGlassIsAnExplicitSolidFallback() {
        val tokens = OpenLessMochiAdapter.tokens()

        assertTrue(tokens.glass.usesSolidFallback)
        assertEquals(tokens.colors.surface, tokens.glass.container)
        assertEquals(0f, tokens.glass.blurRadius.value)
    }
}
