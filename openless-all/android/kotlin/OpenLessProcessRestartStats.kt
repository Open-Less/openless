package com.openless.app

import android.content.Context
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Daily restart counter per OS process stored in SharedPreferences. */
class OpenLessProcessRestartStats(context: Context, private val processKey: String) {
    private val preferences = context.applicationContext.getSharedPreferences(STORE, Context.MODE_PRIVATE)

    fun recordStart() {
        val key = todayKey()
        preferences.edit().putInt(key, preferences.getInt(key, 0) + 1).apply()
        prune()
    }

    fun today(): Int = preferences.getInt(todayKey(), 0)

    fun resetToday() {
        preferences.edit().remove(todayKey()).apply()
    }

    private fun prune() {
        val keep = todayKey()
        val prefix = "$processKey|"
        val edit = preferences.edit()
        var changed = false
        for (key in preferences.all.keys) {
            if (!key.startsWith(prefix)) continue
            if (key != keep) {
                edit.remove(key)
                changed = true
            }
        }
        if (changed) edit.apply()
    }

    private fun todayKey(): String = "$processKey|${FORMAT.format(Date())}"

    companion object {
        const val MAIN = "main"
        const val ACCESSIBILITY = "accessibility"
        private const val STORE = "openless_process_restart_stats"
        private val FORMAT = SimpleDateFormat("yyyy-MM-dd", Locale.US)
    }
}
