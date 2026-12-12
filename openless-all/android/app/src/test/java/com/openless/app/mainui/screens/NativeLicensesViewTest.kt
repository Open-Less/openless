package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.*
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class NativeLicensesViewTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    @Test fun catalogContainsActualAndroidRuntimeAndNativeDependenciesNotIosOrTestTools() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val catalog = owner.get().assets.open("android-licenses.json").bufferedReader().use { JSONObject(it.readText()) }
            val entries = catalog.getJSONArray("entries")
            val projects = (0 until entries.length()).map { entries.getJSONObject(it) }
            val byName = projects.associateBy { it.getString("name") }
            for (name in listOf("androidx.core:core", "androidx.activity:activity", "dev.rikka.shizuku:api", "org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm", "rusqlite", "reqwest", "tokio", "jni", "argon2", "chacha20poly1305", "librime", "sherpa-onnx", "ONNX Runtime", "rime-wubi86", "rime-wubi98", "FrequencyWords English lexicon")) {
                assertTrue("Missing $name", byName.containsKey(name))
            }
            assertEquals("MIT", byName.getValue("dev.rikka.shizuku:api").getString("license"))
            assertEquals("MIT", byName.getValue("ONNX Runtime").getString("license"))
            assertEquals("1.28.2", byName.getValue("ONNX Runtime").getString("version"))
            assertEquals("CC-BY-SA-4.0", byName.getValue("FrequencyWords English lexicon").getString("license"))
            assertTrue(byName.getValue("com.google.android.gms:play-services-code-scanner").getString("license").contains("proprietary"))
            assertEquals("sdk", byName.getValue("com.google.android.gms:play-services-code-scanner").getString("section"))
            for (name in byName.keys) assertFalse(name.contains("Dictus") || name.contains("ios-keyboard") || name.contains("robolectric") || name.contains("junit") || name == "SymSpell" || name == "tauri")
            val notices = catalog.getJSONObject("notices")
            for (entry in projects) {
                assertTrue(entry.getString("license").isNotBlank())
                assertTrue(entry.getString("source").isNotBlank())
                val ids = entry.getJSONArray("notices")
                for (i in 0 until ids.length()) assertTrue(notices.getString(ids.getString(i)).isNotBlank())
            }
        }
    }
    @Test fun threeLanguagesShowAndroidSectionsAndRowsOpenOfflineOriginalNotices() {
        val previous = Locale.getDefault()
        try {
            for ((locale, title) in listOf(Locale.US to "Android open-source dependencies", Locale.SIMPLIFIED_CHINESE to "Android 开源依赖", Locale.JAPANESE to "Android のオープンソース依存関係")) {
                Locale.setDefault(locale)
                Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                    val view = NativeLicensesView(owner.get(), MainUiTheme.light())
                    owner.get().setContentView(view)
                    assertTrue(all(view).filterIsInstance<TextView>().any { it.text.toString() == title })
                    val row = all(view).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith("librime,") }
                    touchControl(row)
                    val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
                    val body = all(sheet.window!!.decorView).filterIsInstance<TextView>().joinToString("\n") { it.text }
                    assertTrue(body.contains("BSD-3-Clause")); assertTrue(body.contains("RIME Developers"))
                    sheet.getButton(DialogInterface.BUTTON_NEGATIVE).performClick()
                    org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(250))
                    assertFalse(sheet.isShowing)
                }
            }
        } finally { Locale.setDefault(previous) }
    }
}
