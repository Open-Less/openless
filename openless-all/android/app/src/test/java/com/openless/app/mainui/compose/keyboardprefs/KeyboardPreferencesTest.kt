package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import com.openless.app.ImeHardwarePreferences
import com.openless.app.OpenLessMigrationState
import com.openless.app.mainui.screens.GatewayTestApplication
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class KeyboardPreferencesTest {
    private val context = RuntimeEnvironment.getApplication()
    private val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val store = KeyboardPreferences(context)

    @Test fun originalKeysAndDefaultsAreSharedWithTheIme() {
        prefs.edit().clear().commit()
        assertEquals(mapOf(
            "english_suggestions_enabled" to true,
            "ime_english_auto_capitalize" to false,
            "ime_double_space" to false,
            "ime_auto_space_letters" to false,
            "ime_auto_space_digits" to false,
            "ime_hardware_enabled" to false,
            "ime_hardware_shift" to false,
            "ime_hardware_ctrl_space" to false,
            "ime_hardware_voice" to false,
            "ime_hardware_numpad" to false,
        ), store.snapshot().mapKeys { it.key.key })
        assertTrue(prefs.all.isEmpty())
        KeyboardOption.entries.filterNot { it.shortcut }.forEach {
            assertTrue(store.set(it, !it.default))
            assertEquals(!it.default, prefs.getBoolean(it.key, it.default))
        }
    }

    @Test fun disablingHardwareStopsRoutingButKeepsChoicesAndRejectsLateTaps() {
        assertTrue(store.set(KeyboardOption.Hardware, true))
        val shortcuts = KeyboardOption.entries.filter { it.shortcut }
        assertEquals(4, shortcuts.size)
        shortcuts.forEach {
            assertTrue(store.set(it, true))
            assertTrue(ImeHardwarePreferences.active(prefs, it.key))
        }
        assertTrue(store.set(KeyboardOption.Hardware, false))
        shortcuts.forEach {
            assertFalse(store.set(it, false))
            assertFalse(ImeHardwarePreferences.active(prefs, it.key))
            assertTrue(store.snapshot().getValue(it))
        }
        assertTrue(store.set(KeyboardOption.Hardware, true))
        shortcuts.forEach { assertTrue(ImeHardwarePreferences.active(prefs, it.key)) }
    }

    @Test fun migrationRejectsWritesWithoutOptimisticState() {
        val before = store.snapshot()
        val lease = OpenLessMigrationState.acquire("")
        try {
            before.forEach { (option, value) -> assertFalse(store.set(option, !value)) }
            assertEquals(before, store.snapshot())
        } finally {
            OpenLessMigrationState.finish(lease, false)
        }
        assertTrue(store.set(KeyboardOption.Capitalize, true))
    }

    @Test fun observesExistingEditorsOnlyWhileAttached() {
        prefs.edit().putBoolean("english_suggestions_enabled", true).commit()
        var observed = false
        val stop = store.observe { observed = store.snapshot().getValue(KeyboardOption.Suggestions) }
        assertTrue(observed)
        prefs.edit().putBoolean("english_suggestions_enabled", false).commit()
        assertFalse(observed)
        stop()
        prefs.edit().putBoolean("english_suggestions_enabled", true).commit()
        assertFalse(observed)
    }
}
