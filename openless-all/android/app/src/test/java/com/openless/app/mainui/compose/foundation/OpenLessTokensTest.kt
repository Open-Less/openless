package com.openless.app.mainui.compose.foundation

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
}
