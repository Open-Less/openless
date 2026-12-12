package com.openless.app.mainui.compose.accessibility

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccessibilityPolicyTest {
    @Test
    fun fontScaleIsNormalizedToNamedBoundsAndRejectsNonFiniteInput() {
        val bounds = FontScaleBounds()
        assertEquals(0.85f, normalizeFontScale(0.2f, bounds), 0.0001f)
        assertEquals(3f, normalizeFontScale(3f, bounds), 0.0001f)
        assertEquals(2f, normalizeFontScale(3f, FontScaleBounds(maximum = 2f)), 0.0001f)
        assertEquals(1f, normalizeFontScale(Float.NaN, bounds), 0.0001f)
        assertEquals(1f, normalizeFontScale(Float.POSITIVE_INFINITY, bounds), 0.0001f)
    }

    @Test
    fun policyMapsRtlTransparencyForcedColorsHighContrastAndMotionExplicitly() {
        val policy = resolveAccessibilityPolicy(
            AccessibilityPreferences(
                fontScale = 1.5f,
                rtl = true,
                reduceTransparency = true,
                forcedColors = true,
                highContrast = true,
                reduceMotion = true,
            ),
        )

        assertEquals(1.5f, policy.fontScale, 0.0001f)
        assertEquals(AccessibilityLayoutDirection.RTL, policy.layoutDirection)
        assertEquals(AccessibilityTransparency.REDUCED, policy.transparency)
        assertEquals(AccessibilityColorMode.FORCED, policy.colors)
        assertTrue(policy.usesSolidSurfaces)
        assertTrue(policy.usesForcedColors)
        assertTrue(policy.highContrast)
        assertTrue(policy.reduceMotion)
        assertEquals(-12f, policy.logicalHorizontalDelta(12f), 0.0001f)
    }

    @Test
    fun talkBackSemanticsExposeStableContentAndStateDescriptions() {
        val selected = OpenLessAccessibilitySemantics.action(
            label = "History",
            role = AccessibilityRole.TAB,
            selected = true,
            stateDescription = "Sélectionné",
        )
        val busy = OpenLessAccessibilitySemantics.action(
            label = "Save",
            busy = true,
            stateDescription = "En cours",
        )
        val disabled = OpenLessAccessibilitySemantics.action(
            label = "Delete",
            enabled = false,
            stateDescription = "Indisponible",
        )

        assertEquals("History", selected.contentDescription)
        assertEquals("Sélectionné", selected.stateDescription)
        assertEquals("En cours", busy.stateDescription)
        assertFalse(busy.enabled)
        assertEquals("Indisponible", disabled.stateDescription)

        val omitted = OpenLessAccessibilitySemantics.action(
            label = "History",
            selected = true,
        )
        val omittedBusy = OpenLessAccessibilitySemantics.action(label = "Save", busy = true)
        val omittedDisabled = OpenLessAccessibilitySemantics.action(label = "Delete", enabled = false)
        assertNull(omitted.stateDescription)
        assertNull(omittedBusy.stateDescription)
        assertNull(omittedDisabled.stateDescription)
    }

    @Test
    fun touchKeyboardAndSwitchAccessShareTheSameEnabledAndBusyGate() {
        val policy = ActivationPolicy()
        assertTrue(OpenLessAccessibilitySemantics.allowsActivation(ActivationInput.TOUCH, true, policy = policy))
        assertTrue(OpenLessAccessibilitySemantics.allowsActivation(ActivationInput.KEYBOARD, true, policy = policy))
        assertTrue(OpenLessAccessibilitySemantics.allowsActivation(ActivationInput.SWITCH_ACCESS, true, policy = policy))
        assertFalse(OpenLessAccessibilitySemantics.allowsActivation(ActivationInput.TOUCH, false, policy = policy))
        assertFalse(OpenLessAccessibilitySemantics.allowsActivation(ActivationInput.KEYBOARD, true, busy = true, policy = policy))
        assertTrue(OpenLessAccessibilitySemantics.isKeyboardActivation(KeyboardActivationKey.ENTER))
        assertTrue(OpenLessAccessibilitySemantics.isKeyboardActivation(KeyboardActivationKey.SPACE))
    }
}
