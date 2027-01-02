package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeSurfaceLayoutTest {
    @Test fun normalKeyboardKeepsPreferredHeight() {
        assertEquals(ImeSurfaceSize(300, 0), ImeSurfaceLayout.resolve(300, 0, 900, 220))
    }
    @Test fun draftAndKeysFitNormally() {
        assertEquals(ImeSurfaceSize(300, 140), ImeSurfaceLayout.resolve(300, 140, 900, 220))
    }
    @Test fun longDraftReservesUsableKeysAndScrolls() {
        assertEquals(ImeSurfaceSize(220, 140), ImeSurfaceLayout.resolve(300, 500, 360, 220))
    }
    @Test fun tinyWindowsDoNotProduceNegativeDimensions() {
        assertEquals(ImeSurfaceSize(100, 0), ImeSurfaceLayout.resolve(300, 140, 100, 220))
        assertEquals(ImeSurfaceSize(0, 0), ImeSurfaceLayout.resolve(300, 140, -1, 220))
    }
    @Test fun invalidPreferencesAreClampedWithoutInventingSpace() {
        assertEquals(ImeSurfaceSize(0, 0), ImeSurfaceLayout.resolve(-10, -20, 400, -1))
        assertEquals(ImeSurfaceSize(200, 0), ImeSurfaceLayout.resolve(200, 0, 400, 800))
    }
    @Test fun dimensionsAreBoundedAcrossConstrainedWindows() {
        for (available in listOf(-1, 0, 40, 100, 220, 320, 480, 900)) {
            for (keys in listOf(-10, 0, 220, 300, 420, 540)) {
                for (draft in listOf(-10, 0, 80, 140, 600)) {
                    val result = ImeSurfaceLayout.resolve(keys, draft, available, 220)
                    assertTrue(result.keyboard >= 0 && result.draft >= 0)
                    assertTrue(result.total <= available.coerceAtLeast(0))
                    assertTrue(result.keyboard <= keys.coerceAtLeast(0))
                    assertTrue(result.draft <= draft.coerceAtLeast(0))
                }
            }
        }
    }

    // Rotation (task-21): portrait keeps the stored panel size verbatim.
    @Test fun portraitDockedHeightIsTheStoredPreference() {
        assertEquals(420, ImeSurfaceLayout.dockedKeyboardHeight(420, 800, false, 220, 48))
        assertEquals(300, ImeSurfaceLayout.dockedKeyboardHeight(300, 800, false, 220, 48))
    }

    // Landscape touch footprint (task-39): 780px on a 1080px-tall screen was
    // 72%; cap into the 55%-60% band while portrait stays untouched.
    @Test fun landscapeDockedHeightTargetsFiftyFiveToSixtyPercent() {
        val capped = ImeSurfaceLayout.dockedKeyboardHeight(780, 1080, true, 220, 48)
        assertEquals(615, capped)
        assertTrue(capped >= 1080 * 0.55 && capped <= 1080 * 0.60)
        // Already-small preferences stay within the same band.
        assertEquals(600, ImeSurfaceLayout.dockedKeyboardHeight(600, 1080, true, 220, 48))
    }

    @Test fun landscapeDockedHeightFitsTheShortScreen() {
        val capped = ImeSurfaceLayout.dockedKeyboardHeight(420, 400, true, 220, 48)
        assertEquals(228, capped)
        assertTrue(capped < 420)
    }

    @Test fun landscapeDockedHeightNeverDropsBelowTheUsableMinimum() {
        assertEquals(220, ImeSurfaceLayout.dockedKeyboardHeight(180, 400, true, 220, 48))
        // Tiny screens: the ratio target wins over the minimum-key floor.
        assertEquals(114, ImeSurfaceLayout.dockedKeyboardHeight(420, 200, true, 220, 48))
    }

    @Test fun dockedHeightToleratesNegativeInputs() {
        assertEquals(0, ImeSurfaceLayout.dockedKeyboardHeight(-10, -5, true, -1, -1))
        assertEquals(0, ImeSurfaceLayout.dockedKeyboardHeight(0, 0, false, 220, 48))
    }

    // A stored portrait lift must clamp into the landscape frame for display
    // only; the stored value itself is untouched by this helper.
    @Test fun floatingPositionClampsIntoTheNewFrame() {
        val (fraction, lift) = ImeSurfaceLayout.floatingPosition(0.9f, 300, 800, 360, 640, 300)
        assertEquals(0.9f, fraction, 0.0001f)
        assertEquals(60, lift)
        val centered = ImeSurfaceLayout.floatingPosition(0.9f, 300, 640, 360, 640, 300)
        assertEquals(0.5f, centered.first, 0.0001f)
    }
}
