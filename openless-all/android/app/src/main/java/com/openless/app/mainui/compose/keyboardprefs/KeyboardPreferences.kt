package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import android.content.SharedPreferences
import com.openless.app.ImeHardwarePreferences
import com.openless.app.OpenLessMigrationState

internal enum class KeyboardOption(val key: String, val default: Boolean = false, val shortcut: Boolean = false) {
    Suggestions("english_suggestions_enabled", default = true),
    Capitalize("ime_english_auto_capitalize"),
    DoubleSpace("ime_double_space"),
    SpaceLetters("ime_auto_space_letters"),
    SpaceDigits("ime_auto_space_digits"),
    Hardware(ImeHardwarePreferences.ENABLED),
    Shift(ImeHardwarePreferences.SHIFT, shortcut = true),
    CtrlSpace(ImeHardwarePreferences.CTRL_SPACE, shortcut = true),
    Voice(ImeHardwarePreferences.VOICE, shortcut = true),
    NumberPad(ImeHardwarePreferences.NUMPAD, shortcut = true),
}

internal class KeyboardPreferences(context: Context) {
    private val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)

    init { OpenLessMigrationState.attach(context) }

    fun snapshot() = KeyboardOption.entries.associateWith { prefs.getBoolean(it.key, it.default) }

    fun observe(update: () -> Unit): () -> Unit {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == null || KeyboardOption.entries.any { it.key == key }) update()
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        update()
        return { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }

    fun set(option: KeyboardOption, checked: Boolean): Boolean {
        var saved = false
        OpenLessMigrationState.settings {
            // A delayed activation must not change saved shortcuts after the master turns off.
            if (!option.shortcut || ImeHardwarePreferences.enabled(prefs)) {
                prefs.edit().putBoolean(option.key, checked).apply()
                saved = true
            }
        }
        return saved
    }
}
