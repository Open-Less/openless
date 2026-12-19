package com.openless.app

import android.content.SharedPreferences
import org.json.JSONObject

/** Explicit picker actions configure the existing actor, without enabling learning/cloud features. */
internal object ImeKeyboardModeConfig {
    fun read(prefs: SharedPreferences): JSONObject =
        runCatching { JSONObject(prefs.getString("ime_actor_pro", "{}") ?: "{}") }.getOrElse { JSONObject() }

    /** Decode schemes are unconditional; old experimental extras keep their opt-in boundary. */
    fun sessionConfig(prefs: SharedPreferences, feature: String? = null): JSONObject = read(prefs).apply {
        val experiments = prefs.getBoolean("ime_actor_enabled", false)
        if (!experiments) for (key in listOf("ai_panel", "clipboard_auto", "translation_cloud", "clipboard", "emoji", "templates", "snippet_prefix")) put(key, false)
        // Retired quick phrases must not survive through an old saved actor config.
        put("snippets", org.json.JSONArray())
        put("snippet_prefix", false)
        put("tool_editor", feature == "translation" || feature == "polish")
        put("translation", feature == "translation")
        put("handwriting", prefs.getString("ime_keyboard_choice", null) == "handwriting" || feature == "handwriting" ||
            ImeLetterGestureMode.read(prefs) == ImeLetterGestureMode.OverlayHandwriting ||
            experiments && optBoolean("handwriting"))
        if (feature == "polish") put("ai_panel", true)
        // Explicitly opening the translation tool uses the configured provider,
        // not the tiny offline phrase fallback intended for experimental typing.
        if (feature == "translation") put("translation_cloud", true)
    }

    fun activate(prefs: SharedPreferences, choice: String) {
        require(choice == "english" || ImeKeyboardChoices.all.any { it.id == choice && choice != "stroke" })
        val config = read(prefs).apply {
            put("scheme", when (choice) { "wubi" -> "wubi86"; "double" -> "flypy"; else -> "full" })
            put("t9", choice == "pinyin9")
        }
        // Keyboard selection is not consent to experimental features, learning or cloud.
        prefs.edit().putString("ime_actor_pro", config.toString())
            .putString("ime_keyboard_choice", if (choice == "pinyin14") "pinyin26" else choice).apply()
    }
}
