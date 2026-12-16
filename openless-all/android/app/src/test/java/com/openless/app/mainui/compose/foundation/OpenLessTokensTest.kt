package com.openless.app.mainui.compose.foundation

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessAccessibilityPreferences
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OpenLessTokensTest {
    @Test
    fun lightAndDarkModesKeepSemanticRolesButUseDistinctSurfaces() {
        val light = OpenLessTokens.light()
        val dark = OpenLessTokens.dark()

        assertNotEquals(light.colors.canvas, dark.colors.canvas)
        assertNotEquals(light.colors.surface, dark.colors.surface)
        assertEquals(light.colors.text, light.typography.heading.color)
        assertEquals(dark.colors.text, dark.typography.heading.color)
        assertEquals(light.colors.onAccent, light.typography.action.color)
    }

    @Test
    fun interactionAndLayoutInvariantsRemainAccessible() {
        val tokens = OpenLessTokens.light()

        assertTrue(tokens.spacing.touchTarget.value >= 48f)
        assertTrue(tokens.spacing.rowMinHeight.value >= tokens.spacing.touchTarget.value)
        assertTrue(tokens.typography.body.fontSize.value > 0f)
        assertEquals(true, OpenLessComponentState().enabled)
        assertEquals(false, OpenLessComponentState(busy = true).selected)
    }

    @Test
    fun projectionUsesDesignSystemColorsGeometryAndTypography() {
        val designLight = OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = false))
        val designDark = OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = true))
        val light = OpenLessTokens.from(designLight)
        val dark = OpenLessTokens.from(designDark)

        assertNotEquals(light.colors.canvas, dark.colors.canvas)
        assertNotEquals(light.colors.surface, dark.colors.surface)
        assertEquals(designDark.colors.canvas, dark.colors.canvas)
        assertEquals(16.dp, dark.spacing.page)
        assertEquals(24.dp, dark.spacing.section)
        assertEquals(16.dp, dark.spacing.card)
        assertEquals(80.dp, dark.spacing.dockClearance)
        assertEquals(48.dp, dark.spacing.touchTarget)
        assertEquals(designDark.shapes.card, dark.shapes.card)
        assertEquals(RoundedCornerShape(26.dp), dark.shapes.card)
        assertEquals(RoundedCornerShape(32.dp), dark.shapes.sheet)
        assertEquals(designDark.shapes.sheet, dark.shapes.sheet)
        assertEquals(light.colors.text, light.typography.heading.color)
        assertEquals(dark.colors.text, dark.typography.heading.color)
        assertEquals(light.colors.onAccent, light.typography.action.color)
        assertEquals(dark.colors.onAccent, dark.typography.action.color)
    }

    @Test
    fun motionPolicyProjectsDesignSystemAccessibilityCapabilities() {
        val standardTokens = OpenLessMochiAdapter.tokens(
            OpenLessAppearance(
                accessibility = OpenLessAccessibilityPreferences(
                    reduceMotion = true,
                    reduceTransparency = false,
                ),
            ),
        )
        val reducedTransparencyTokens = OpenLessMochiAdapter.tokens(
            OpenLessAppearance(
                accessibility = OpenLessAccessibilityPreferences(
                    reduceMotion = true,
                    reduceTransparency = true,
                ),
            ),
        )

        val standard = OpenLessTokens.from(standardTokens)
        val reducedTransparency = OpenLessTokens.from(reducedTransparencyTokens)

        assertTrue(standard.motion.reducedMotion)
        assertEquals(false, standard.motion.reducedTransparency)
        assertEquals(true, reducedTransparency.motion.reducedTransparency)
        for (available in listOf(true, false)) for (reduce in listOf(true, false)) {
            val preferences = OpenLessAccessibilityPreferences(reduceTransparency = reduce)
            val design = OpenLessMochiAdapter.tokens(OpenLessAppearance(accessibility = preferences), available)
            assertEquals(reduce, OpenLessTokens.from(design).motion.reducedTransparency)
            assertEquals(available && !reduce, design.glass.enabled)
        }
    }
}
