package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImePhraseSettingsTest {
    private fun views(root:View):List<View> = listOf(root)+(if(root is ViewGroup)(0 until root.childCount).flatMap{views(root.getChildAt(it))}else emptyList())
    @Test fun wubiSelectorsPersistOnlyExperimentalSchemeAndKeepDefaultGateOff(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val prefs=activity.get().getSharedPreferences("wubi-selector-test",0)
            prefs.edit().clear().putString("rime_schema","legacy-private").commit()
            val content=LinearLayout(activity.get()); ImeProSettings.add(activity.get(),content,prefs)
            val spinner=views(content).filterIsInstance<android.widget.Spinner>().single()
            for((position,scheme) in listOf(5 to "wubi86",6 to "wubi98",7 to "abc",8 to "pyjj",9 to "ziguang",0 to "full")){
                spinner.setSelection(position); spinner.onItemSelectedListener!!.onItemSelected(spinner,null,position,position.toLong())
                assertEquals(scheme,JSONObject(prefs.getString("ime_actor_pro","{}")!!).getString("scheme"))
                assertFalse(prefs.getBoolean("ime_actor_enabled",false)); assertEquals("legacy-private",prefs.getString("rime_schema",null))
            }
        } finally { activity.pause().stop().destroy() }
    }
    @Test fun phraseManagerAndRecallSwitchAreRemovedFromImeSettings(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val content=LinearLayout(activity.get())
            ImeProSettings.add(activity.get(),content,activity.get().getSharedPreferences("retired-phrases",0))
            assertTrue(views(content).filterIsInstance<TextView>().none { it.text.contains("常用语") })
        } finally { activity.pause().stop().destroy() }
    }
    @Test fun legacyPhraseDataNeverReactivatesThroughAnExperimentalSession(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val prefs=activity.get().getSharedPreferences("retired-phrase-config",0)
            prefs.edit().clear().putBoolean("ime_actor_enabled",true)
                .putString("ime_actor_pro","""{"snippet_prefix":true,"snippets":[{"trigger":"a","template":"old"}]}""").commit()
            val config=ImeKeyboardModeConfig.sessionConfig(prefs)
            assertFalse(config.getBoolean("snippet_prefix")); assertEquals(0,config.getJSONArray("snippets").length())
            // Stored data is not destructively migrated; it simply has no IME surface.
            assertEquals(1,ImeKeyboardModeConfig.read(prefs).getJSONArray("snippets").length())
        } finally { activity.pause().stop().destroy() }
    }
}
