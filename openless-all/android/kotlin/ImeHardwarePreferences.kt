package com.openless.app

import android.content.SharedPreferences

/** Android key routing only. These options never alter the shared decoder's scores. */
internal object ImeHardwarePreferences {
    const val ENABLED = "ime_hardware_enabled"
    const val SHIFT = "ime_hardware_shift"
    const val CTRL_SPACE = "ime_hardware_ctrl_space"
    const val VOICE = "ime_hardware_voice"
    const val NUMPAD = "ime_hardware_numpad"

    // Read on dispatch rather than caching a session snapshot: disabling a shortcut
    // must take effect even if the keyboard is still attached to the same editor.
    fun enabled(prefs: SharedPreferences): Boolean = prefs.getBoolean(ENABLED, false)

    fun active(prefs: SharedPreferences, key: String): Boolean =
        enabled(prefs) && prefs.getBoolean(key, false)
}
