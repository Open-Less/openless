package com.openless.app.mainui.core

import org.junit.Assert.*
import org.junit.Test

class NativeOverlayPolicyTest {
    private fun decide(mode: String? = "background", visible: Boolean = false,
                       handoff: Boolean = false, migrating: Boolean = false,
                       permission: Boolean = true, present: Boolean = false,
                       hostReady: Boolean = true) = NativeOverlayPolicy.action(
        hostReady, mode, visible, handoff, migrating, permission, present)

    @Test fun repositoryReadinessNeverImpliesOperationalOverlay() {
        for (complete in listOf(false, true)) for (overlay in listOf(false, true)) {
            assertEquals(complete && overlay, NativeOverlayPolicy.hostAllowsOverlay(complete, overlay))
        }
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(mode = "always", hostReady = false))
    }
    @Test fun localAcceptanceStillRequiresNativeCapabilityAndPermission() {
        assertTrue(NativeOverlayPolicy.hostAllowsOverlay(false, true, localAcceptance = true))
        assertFalse(NativeOverlayPolicy.hostAllowsOverlay(false, false, localAcceptance = true))
        assertEquals(NativeOverlayPolicy.Action.HIDE, decide(mode = "always", permission = false, present = true))
        assertEquals(NativeOverlayPolicy.Action.HIDE, decide(mode = "always", hostReady = false, present = true))
    }
    @Test fun backgroundRestoresWindowOnlyOutsideVisibleMain() {
        assertEquals(NativeOverlayPolicy.Action.SHOW, decide())
        assertEquals(NativeOverlayPolicy.Action.HIDE, decide(visible = true, present = true))
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(visible = true))
    }
    @Test fun alwaysKeepsItsDistinctUserSelectedBehavior() {
        assertEquals(NativeOverlayPolicy.Action.SHOW, decide(mode = "always", visible = true))
        assertEquals(NativeOverlayPolicy.Action.SHOW, decide(mode = "always", migrating = true))
    }
    @Test fun neverNeverCreatesAWindowOrStartsAServiceMerelyToHide() {
        for (visible in listOf(false, true)) {
            assertEquals(NativeOverlayPolicy.Action.NONE, decide(mode = "never", visible = visible))
            assertEquals(NativeOverlayPolicy.Action.HIDE, decide(mode = "never", visible = visible, present = true))
        }
    }
    @Test fun rotationHandoffDoesNotMomentarilyShowBackgroundOverlay() {
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(handoff = true))
        assertEquals(NativeOverlayPolicy.Action.HIDE, decide(handoff = true, present = true))
    }
    @Test fun migrationActivityDoesNotTriggerBackgroundOverlay() {
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(migrating = true))
    }
    @Test fun permissionDenialDoesNotLaunchAnythingOrGrantPermission() {
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(permission = false))
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(mode = "always", permission = false))
    }
    @Test fun missingModePreservesLegacyDefaultAndInvalidModeFailsClosed() {
        assertEquals(NativeOverlayPolicy.Action.SHOW, decide(mode = null))
        assertEquals(NativeOverlayPolicy.Action.NONE, decide(mode = "unexpected"))
        assertEquals(NativeOverlayPolicy.Action.HIDE, decide(mode = "unexpected", present = true))
    }
}
