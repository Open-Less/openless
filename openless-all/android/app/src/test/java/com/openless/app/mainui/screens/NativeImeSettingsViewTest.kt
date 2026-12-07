package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.*
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import org.robolectric.Shadows.shadowOf
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class, qualifiers = "w400dp-h800dp-mdpi")
class NativeImeSettingsViewTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun prefs(a: Activity) = a.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private fun pro(a: Activity) = JSONObject(prefs(a).getString("ime_actor_pro", "{}")!!)
    private fun row(v: View, prefix: String) = all(v).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith(prefix) }
    private fun switch(v: View, key: String) = all(v).filterIsInstance<NativeSwitch>().single { it.tag == key }
    private fun sheet() = ShadowDialog.getLatestDialog() as NativeSheetDialog
    private fun fixture(run: (Activity) -> Unit) {
        val previous = Locale.getDefault()
        try {
            Locale.setDefault(Locale.US)
            Robolectric.buildActivity(Activity::class.java).setup().use { owner -> run(owner.get()) }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun standaloneHostDeclaresEveryPr1544JniEntryPoint() {
        val string = String::class.java
        for ((name, parameters) in listOf(
            "nativeRemoteMicrophoneCall" to arrayOf(string), "nativeImeActorCreate" to arrayOf(string),
            "nativeImeActorDestroy" to arrayOf(string), "nativeImeActorDispatchJson" to arrayOf(string, string),
            "nativeImeActorLiveCall" to arrayOf(string, string, string)
        )) {
            val method = OpenLessNative::class.java.getDeclaredMethod(name, *parameters)
            assertTrue(java.lang.reflect.Modifier.isNative(method.modifiers))
            assertTrue(java.lang.reflect.Modifier.isStatic(method.modifiers))
            assertEquals(string, method.returnType)
        }
    }
    @Test fun mainRoutesMountRealControlsWithoutEnablingExperimentsOrLaunchingServices() = fixture { a ->
        for (page in listOf(Page.KEYBOARD, Page.TYPING)) {
            val view = NativePrototypeSettingsView(a, MainUiTheme.light(), page, {}, {})
            a.setContentView(view)
            assertEquals(1, all(view).filterIsInstance<NativeImeSettingsView>().size)
        }
        assertFalse(prefs(a).contains("ime_actor_enabled"))
        assertNull(shadowOf(a).nextStartedActivity)
        assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
    }
    @Test fun mainSettingsSearchFindsNewKeyboardAndTypingCapabilities() = fixture { a ->
        val opened = mutableListOf<Page>()
        val home = NativeSettingsHomeView(a, MainUiTheme.light()) { opened += it.page }
        for ((query, expected) in listOf("万象" to Page.TYPING, "clipboard" to Page.TYPING, "配对" to Page.TYPING,
            "笔锋" to Page.KEYBOARD, "气泡" to Page.KEYBOARD, "toolbar" to Page.KEYBOARD)) {
            home.filter(query)
            val matches = all(home).filterIsInstance<MainSettingsRow>().filter { it.visibility == View.VISIBLE }
            assertEquals(1, matches.size); matches.single().performClick(); assertEquals(expected, opened.last())
        }
    }
    @Test fun allSevenShuangpinAndBothWubiChoicesPersistIntoTheRealProConfiguration() = fixture { a ->
        prefs(a).edit().putString("ime_actor_pro", "{\"traditional\":true,\"snippets\":[]}").apply()
        val view = NativeImeSettingsView(a, MainUiTheme.dark(), true); a.setContentView(view)
        val schemes = listOf("full", "flypy", "natural", "microsoft", "sogou", "abc", "pyjj", "ziguang", "wubi86", "wubi98")
        for ((index, expected) in schemes.withIndex()) {
            row(view, "Chinese scheme").performClick()
            val picker = sheet()
            assertEquals(10, picker.listView.adapter.count)
            picker.listView.performItemClick(picker.listView.adapter.getView(index, null, picker.listView), index, index.toLong())
            assertEquals(expected, pro(a).getString("scheme"))
            assertTrue(pro(a).getBoolean("traditional"))
            assertTrue(pro(a).has("snippets"))
        }
        assertFalse(prefs(a).getBoolean("ime_actor_enabled", false))
    }
    @Test fun tenFuzzyBitsAndClipboardControlsAreIndependentAndUseLiveConfiguration() = fixture { a ->
        val view = NativeImeSettingsView(a, MainUiTheme.light(), true); a.setContentView(view)
        for (bit in 0..9) switch(view, "ime_fuzzy_$bit").performClick()
        assertEquals(1023, pro(a).getInt("fuzzy"))
        switch(view, "ime_fuzzy_4").performClick()
        assertEquals(1023 xor 16, pro(a).getInt("fuzzy"))
        switch(view, "clipboard_auto").performClick()
        assertTrue(pro(a).getBoolean("clipboard_auto"))
        assertFalse(pro(a).optBoolean("clipboard"))
        switch(view, "clipboard").performClick()
        assertTrue(pro(a).getBoolean("clipboard"))
        assertEquals(1023 xor 16, pro(a).getInt("fuzzy"))
    }
    @Test fun cancelledPickersDoNotWriteAndDelayedPickerPreservesNewerProFields() = fixture { a ->
        val view = NativeImeSettingsView(a, MainUiTheme.light(), true); a.setContentView(view)
        row(view, "Chinese scheme").performClick(); sheet().getButton(DialogInterface.BUTTON_NEGATIVE).performClick()
        assertFalse(prefs(a).contains("ime_actor_pro"))
        row(view, "Chinese scheme").performClick()
        prefs(a).edit().putString("ime_actor_pro", "{\"templates\":true}").apply()
        val picker = sheet(); picker.listView.performItemClick(picker.listView.adapter.getView(1, null, picker.listView), 1, 1)
        assertTrue(pro(a).getBoolean("templates")); assertEquals("flypy", pro(a).getString("scheme"))
    }
    @Test fun presentationAndTimingChoicesUseTheKeysConsumedByTheKeyboard() = fixture { a ->
        val view = NativeImeSettingsView(a, MainUiTheme.light(), false); a.setContentView(view)
        fun pick(title: String, index: Int) {
            row(view, title).performClick(); val picker = sheet()
            picker.listView.performItemClick(picker.listView.adapter.getView(index, null, picker.listView), index, index.toLong())
        }
        pick("Keyboard form", 4); assertEquals("Split", prefs(a).getString("ime_keyboard_form", null))
        pick("Primary letter gesture", 2); assertEquals(ImeLetterGestureMode.OverlayHandwriting, ImeLetterGestureMode.read(prefs(a)))
        assertTrue(pro(a).getBoolean("handwriting"))
        pick("Primary letter gesture", 3); assertEquals(ImeLetterGestureMode.SwipeCursor, ImeLetterGestureMode.read(prefs(a)))
        pick("Long-press delay", 0); assertEquals(250, prefs(a).getInt("ime_hold_delay", 0))
        pick("Swipe-up distance", 4); assertEquals(64, prefs(a).getInt("ime_swipe_distance", 0))
        pick("Candidate size", 2); assertEquals(2, prefs(a).getInt("ime_candidate_size", 0))
        switch(view, "ime_key_sound").performClick(); assertTrue(prefs(a).getBoolean("ime_key_sound", false))
    }
    @Test fun migrationFenceRejectsWritesAndRevertsToggleWithoutEnablingAnything() = fixture { a ->
        OpenLessMigrationState.attach(a)
        val lease = OpenLessMigrationState.acquire("")
        try {
            val view = NativeImeSettingsView(a, MainUiTheme.light(), true); a.setContentView(view)
            switch(view, "ime_actor_enabled").performClick()
            assertFalse(switch(view, "ime_actor_enabled").isChecked)
            assertFalse(prefs(a).contains("ime_actor_enabled"))
            switch(view, "ime_fuzzy_0").performClick()
            assertFalse(switch(view, "ime_fuzzy_0").isChecked)
            assertFalse(prefs(a).contains("ime_actor_pro"))
        } finally { OpenLessMigrationState.finish(lease, false) }
    }
    @Test fun optionalAssetsAreNotReportedReadyAndPairingIsExplicitNavigation() = fixture { a ->
        val view = NativeImeSettingsView(a, MainUiTheme.light(), true); a.setContentView(view)
        assertTrue(row(view, "Optional Wanxiang").contentDescription.toString().contains("Not packaged"))
        assertFalse(row(view, "Optional Wanxiang").isClickable)
        row(view, "Pair LAN remote microphone").performClick()
        assertEquals(RemoteMicrophoneActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
        row(view, "Local contact dictionary").performClick()
        assertEquals(ImeContactsActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
    }
    @Test fun leavingPageDismissesOwnedPickersAndPhraseManagementUsesBoundedProductionEditor() = fixture { a ->
        val view = NativeImeSettingsView(a, MainUiTheme.light(), true); a.setContentView(view)
        row(view, "Manage phrases").performClick()
        val editor = sheet(); assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, editor.presentation)
        assertTrue(all(editor.window!!.decorView).filterIsInstance<TextView>().any { it.text.toString().contains("64") })
        a.setContentView(View(a)); assertFalse(editor.isShowing)
        assertFalse(prefs(a).contains("ime_actor_pro"))
    }
}
