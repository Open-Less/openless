package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import com.openless.app.ImeFloatingPolicy
import com.openless.app.ImeLetterGestureMode
import com.openless.app.OpenLessMigrationState
import com.openless.app.mainui.screens.GatewayTestApplication
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class KeyboardAppearanceTest {
    private val prefs = RuntimeEnvironment.getApplication().getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private fun config() = JSONObject(prefs.getString("ime_actor_pro", "{}")!!)

    @Test fun preservesImeTypesAndOpacityBounds() {
        assertTrue(prefs.saveAppearance("key_haptic_duration_ms", 35))
        assertEquals(35L, prefs.getLong("key_haptic_duration_ms", 0L))
        assertTrue(prefs.saveAppearance("keyboard_height_dp", 340))
        assertEquals(340, prefs.getInt("keyboard_height_dp", 0))
        assertTrue(prefs.saveAppearance("ime_number_row", true))
        assertTrue(prefs.getBoolean("ime_number_row", false))
        for ((input, expected) in listOf(20 to 45, 73 to 73, 150 to 100)) {
            assertTrue(prefs.saveAppearance(ImeFloatingPolicy.OPACITY, input))
            assertEquals(expected, prefs.getInt(ImeFloatingPolicy.OPACITY, 0))
        }
    }

    @Test fun overlayMergesLatestProfessionalSettingsWithoutChangingCursor() {
        prefs.edit().putString("ime_actor_pro", """{"scheme":"flypy"}""").putBoolean("ime_letter_cursor", false).apply()
        assertTrue(prefs.saveAppearance("ime_letter_gesture_mode", "OverlayHandwriting"))
        assertEquals(ImeLetterGestureMode.OverlayHandwriting, ImeLetterGestureMode.read(prefs))
        assertTrue(config().getBoolean("handwriting"))
        assertFalse(prefs.getBoolean("ime_letter_cursor", true))
        assertTrue(prefs.saveAppearance("ime_letter_gesture_mode", "NormalTap"))
        assertTrue(config().getBoolean("handwriting"))
        assertTrue(prefs.saveAppearance("handwriting", false))
        assertFalse(config().getBoolean("handwriting"))
        assertEquals("flypy", config().getString("scheme"))
        assertFalse(prefs.contains("handwriting"))
    }

    @Test fun restoreBlocksBothPartsOfOverlayAndOrdinaryWrites() {
        OpenLessMigrationState.attach(RuntimeEnvironment.getApplication())
        val before = prefs.all
        val lease = OpenLessMigrationState.acquire("")
        try {
            assertFalse(prefs.saveAppearance("ime_letter_gesture_mode", "OverlayHandwriting"))
            assertFalse(prefs.saveAppearance("keyboard_raise_dp", 60))
            assertFalse(prefs.saveAppearance("handwriting", true))
            assertEquals(before, prefs.all)
        } finally {
            OpenLessMigrationState.finish(lease, false)
        }
    }
}
