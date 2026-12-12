package com.openless.app

import android.content.Context
import org.json.JSONObject

/** One global IME output policy; old per-engine keys are migration inputs only. */
internal object ImeScriptPreference {
    private const val KEY = "ime_traditional_output"
    fun read(context: Context): Boolean {
        val prefs=context.getSharedPreferences("openless_ime_ui",0)
        if(prefs.contains(KEY)) return prefs.getBoolean(KEY,false)
        val pro=runCatching { JSONObject(prefs.getString("ime_actor_pro","{}") ?: "{}") }.getOrElse { JSONObject() }
        val value=when {
            prefs.contains("stroke_traditional_output") -> prefs.getBoolean("stroke_traditional_output",false)
            pro.has("traditional") -> pro.optBoolean("traditional",false)
            else -> OpenLessAndroidPreferences.chineseScriptPreference(context)=="traditional"
        }
        write(context,value)
        return value
    }
    fun write(context: Context, traditional: Boolean) {
        val prefs=context.getSharedPreferences("openless_ime_ui",0)
        val pro=runCatching { JSONObject(prefs.getString("ime_actor_pro","{}") ?: "{}") }.getOrElse { JSONObject() }
        pro.remove("traditional")
        prefs.edit().putBoolean(KEY,traditional).remove("stroke_traditional_output").putString("ime_actor_pro",pro.toString()).apply()
    }
}
