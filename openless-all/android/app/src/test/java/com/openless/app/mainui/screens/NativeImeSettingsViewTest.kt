package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.view.View
import android.view.ViewGroup
import com.openless.app.*
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute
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
    private fun mount(a: Activity, page: Page) = NativeImeSettingsView(a, MainUiTheme.light(), page).also(a::setContentView)
    private fun pick(v: View, title: String, index: Int) {
        row(v, title).performClick(); val picker = sheet()
        picker.listView.performItemClick(picker.listView.adapter.getView(index, null, picker.listView), index, index.toLong())
    }
    @Test fun handwritingOptionsAreIndependentAndPreserveRawInk() = fixture { a ->
        val view = mount(a, Page.IME_FEEDBACK)
        val data = TimedInk(listOf(listOf(.1f to .1f), listOf(.1f to .2f), listOf(.7f to .2f)), setOf(1))
        fun options() = ImeInkOptions.read(prefs(a))
        assertEquals(1, options().groups(data).size)
        switch(view, ImeInkOptions.STACK).performClick()
        assertEquals(listOf(1, 2), options().groups(data).map { it.size })
        switch(view, ImeInkOptions.HORIZONTAL).performClick()
        assertEquals(listOf(1, 1, 1), options().groups(data).map { it.size })
        switch(view, ImeInkOptions.STACK).performClick()
        assertEquals(listOf(2, 1), options().groups(data).map { it.size })
        assertEquals(data, options().groups(data).flatten())
        assertFalse(options().pinyin)
        switch(view, ImeInkOptions.PINYIN).performClick()
        assertTrue(options().pinyin)
        assertEquals("爨(cuàn)字", ImeInkReader.label("爨字", mapOf("爨" to "cuàn")))
    }

    @Test fun languageLayersControlInferenceIndependently() = fixture { a ->
        val view = mount(a, Page.IME_SCHEMES)
        val calls = mutableListOf<String>()
        fun predict() = ImeModelLayers.read(prefs(a)).predict("今天") {
            calls.add(it)
            if (it == "今天") listOf("天气") else listOf("很好")
        }
        assertEquals(listOf("天气"), predict())
        switch(view, ImeModelLayers.LIGHT).performClick()
        assertTrue(predict().isEmpty())
        assertEquals(listOf("今天"), calls)
        switch(view, ImeModelLayers.GENERATE).performClick()
        assertEquals(listOf("天气很好"), predict())
        assertEquals("今天天气", calls.last())
        switch(view, ImeModelLayers.LIGHT).performClick()
        assertEquals(listOf("天气", "天气很好"), predict())
    }

    @Test fun localTermsAreOptInAndHotListReplacementDoesNotChangeCustomTerms() = fixture { a ->
        val view = mount(a, Page.IME_SCHEMES)
        fun lookup(code: String) = ImeLocalTerms.merge(prefs(a), code, listOf("首选"))
        for (pack in ImeLocalTerms.packs) {
            val (code, term) = pack.words.entries.first()
            assertFalse(term in lookup(code))
            switch(view, pack.key).performClick()
            assertEquals(listOf("首选", term), lookup(code))
            switch(view, pack.key).performClick()
            assertFalse(term in lookup(code))
        }
        fun replace(title: String, content: String) {
            row(view, title).performClick()
            val dialog = sheet()
            all(dialog.window!!.decorView).filterIsInstance<android.widget.EditText>().single().setText(content)
            dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        }
        replace("Import local terms", "ceshi 测试\nceshi 测试")
        replace("Update hot words", "ceshi 策试")
        assertEquals(setOf("首选", "测试", "策试"), lookup("ce'shi").toSet())
        replace("Update hot words", "invalid")
        assertTrue("策试" in lookup("ceshi"))
        replace("Update hot words", "")
        assertEquals(listOf("首选", "测试"), lookup("ceshi"))
    }

    @Test fun floatingOpacityIsAnIndependentPersistentAppearanceControl() = fixture { a ->
        val key = "ime_floating_opacity"
        prefs(a).edit().putInt(key, 74).apply()
        fun slider() = mount(a, Page.IME_APPEARANCE).findViewWithTag<android.widget.SeekBar>(key)
        val control = slider()
        assertEquals(45, control.min); assertEquals(100, control.max); assertEquals(74, control.progress)
        val right = android.view.KeyEvent.KEYCODE_DPAD_RIGHT
        assertTrue(control.onKeyDown(right, android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, right)))
        assertTrue(control.progress > 74)
        assertEquals(control.progress, prefs(a).getInt(key, -1))
        assertEquals(control.progress, slider().progress)
    }
    @Test fun everyKeyboardSwitchRespondsToTouchPersistsAndSurvivesRecreation() = fixture { a ->
        // Exercise dependent controls in their enabled state; the default-off path is tested separately.
        prefs(a).edit().putBoolean(ImeHardwarePreferences.ENABLED, true).apply()
        for (page in listOf(Page.IME_SCHEMES, Page.IME_APPEARANCE, Page.IME_FEEDBACK, Page.IME_SMART, Page.IME_EXPERIMENTS, Page.IME_FUZZY)) {
            val view = mount(a, page)
            val controls = all(view).filterIsInstance<NativeSwitch>()
            assertTrue(controls.isNotEmpty())
            for (control in controls) {
                val before = control.isChecked
                touchControl(control)
                assertEquals("${page}/${control.tag}", !before, control.isChecked)
                val recreated = NativeImeSettingsView(a, MainUiTheme.light(), page)
                assertEquals(!before, switch(recreated, control.tag as String).isChecked)
                touchControl(control)
                assertEquals(before, switch(NativeImeSettingsView(a, MainUiTheme.light(), page), control.tag as String).isChecked)
            }
        }
    }

    @Test fun hardwareOptionsAreOptInAndRetainedWhenDisabled() = fixture { a ->
        with(ImeHardwarePreferences) {
            val keys = listOf(SHIFT, CTRL_SPACE, VOICE, NUMPAD)
            val view = mount(a, Page.IME_APPEARANCE)
            val master = switch(view, ENABLED)
            assertFalse(master.isChecked)
            for (key in keys) {
                val child = switch(view, key)
                assertFalse(child.isEnabled)
                touchControl(child)
                assertFalse(child.isChecked)
                assertFalse(prefs(a).contains(key))
            }
            touchControl(master)
            for (key in keys) {
                assertTrue(switch(view, key).isEnabled)
                touchControl(switch(view, key))
                assertTrue(active(prefs(a), key))
            }
            touchControl(master)
            assertFalse(prefs(a).getBoolean(ENABLED, true))
            assertTrue(keys.none { active(prefs(a), it) })
            val restored = mount(a, Page.IME_APPEARANCE)
            assertTrue(keys.all { !switch(restored, it).isEnabled && switch(restored, it).isChecked })
            touchControl(switch(restored, ENABLED))
            assertTrue(keys.all { switch(restored, it).isEnabled && switch(restored, it).isChecked })
        }
    }
    @Test fun existingVoiceChoiceDoesNotOptIntoKeyboardHandlingOrChangeOtherSettings() = fixture { a ->
        prefs(a).edit().putBoolean("ime_hardware_voice", true).putBoolean("ime_number_row", true).apply()
        val view = mount(a, Page.IME_APPEARANCE)
        val voice = switch(view, "ime_hardware_voice")
        assertTrue(voice.isChecked)
        assertFalse(voice.isEnabled)
        assertFalse(ImeHardwarePreferences.active(prefs(a), ImeHardwarePreferences.VOICE))
        assertFalse(prefs(a).contains(ImeHardwarePreferences.ENABLED))
        touchControl(switch(view, ImeHardwarePreferences.ENABLED))
        touchControl(voice)
        assertFalse(prefs(a).getBoolean("ime_hardware_voice", true))
        assertTrue(prefs(a).getBoolean("ime_number_row", false))
        assertFalse(prefs(a).contains("ime_actor_pro"))
    }
    @Test fun t9LabelNeverShowsWubiUnsupportedWarningInAnyLocale() = fixture { a ->
        for ((locale, expected) in listOf(Locale.US to "T9", Locale.SIMPLIFIED_CHINESE to "九宫格 T9", Locale.JAPANESE to "T9 配列")) {
            Locale.setDefault(locale)
            val view = mount(a, Page.IME_SCHEMES)
            val labels = all(view).filterIsInstance<android.widget.TextView>().map { it.text.toString() }
            assertTrue(labels.contains(expected))
            assertFalse(labels.any { it.contains("五笔不支持") || it.contains("not supported by Wubi") || it.contains("五筆では利用不可") })
        }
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
    @Test fun mainSettingsSearchStillFindsKeyboardCapabilities() = fixture { a ->
        val opened = mutableListOf<Page>()
        val home = NativeSettingsHomeView(a, MainUiTheme.light()) { opened += it.page }
        for ((query, expected) in listOf("万象" to Page.KEYBOARD, "clipboard" to Page.KEYBOARD, "配对" to Page.KEYBOARD,
            "笔锋" to Page.KEYBOARD, "气泡" to Page.KEYBOARD, "toolbar" to Page.KEYBOARD)) {
            home.filter(query)
            val matches = all(home).filterIsInstance<MainSettingsRow>().filter { it.visibility == View.VISIBLE }
            assertEquals(1, matches.size); matches.single().performClick(); assertEquals(expected, opened.last())
        }
    }
    @Test fun bothL2PagesHaveOnlyThreeCoreEntriesAndNoLanguageSwitch() = fixture { a ->
        val targets = listOf(Page.IME_SCHEMES, Page.IME_APPEARANCE, Page.IME_FEEDBACK)
        for (page in listOf(Page.KEYBOARD, Page.TYPING)) {
            val opened = mutableListOf<Page>()
            val view = NativePrototypeSettingsView(a, MainUiTheme.light(), page, { opened += it }, {})
            a.setContentView(view)
            val entries = all(view).filterIsInstance<MainSettingsRow>()
            assertEquals(3, entries.size)
            assertTrue(row(view, "Appearance and layout").contentDescription.toString().contains("External keyboard off"))
            assertTrue(all(view).none { it is NativeSwitch })
            entries.forEach { assertTrue(it.isClickable); it.performClick() }
            assertEquals(targets, opened)
            targets.forEach { target ->
                val route = NativeSettingsRoute(page).child(target)
                assertEquals(page, route.parent!!.page)
                assertNull(route.parent!!.parent)
            }
        }
        assertFalse(prefs(a).contains("ime_actor_enabled"))
        assertNull(shadowOf(a).nextStartedActivity)
    }
    @Test fun englishOptionsAreReachableAndPersistIndependently() = fixture { a ->
        val suggestions = "english_suggestions_enabled"
        val capitalize = "ime_english_auto_capitalize"
        fun openSchemes(directory: Page): View {
            var target: Page? = null
            val root = NativePrototypeSettingsView(a, MainUiTheme.light(), directory, { target = it }, {})
            row(root, "Input schemes and dictionaries").performClick()
            return NativePrototypeSettingsView(a, MainUiTheme.light(), requireNotNull(target), {}, {}).also(a::setContentView)
        }
        val view = openSchemes(Page.KEYBOARD)
        assertTrue(switch(view, suggestions).isChecked)
        assertFalse(switch(view, capitalize).isChecked)
        touchControl(switch(view, suggestions))
        assertFalse(prefs(a).getBoolean(suggestions, true))
        assertFalse(prefs(a).contains(capitalize))
        touchControl(switch(view, capitalize))
        val restored = openSchemes(Page.TYPING)
        assertFalse(switch(restored, suggestions).isChecked)
        assertTrue(switch(restored, capitalize).isChecked)
        assertFalse(prefs(a).contains("ime_actor_pro"))
    }
    @Test fun fuzzyIsAnIndependentNestedPageWithTenControls() = fixture { a ->
        var opened: Page? = null
        val view = NativeImeSettingsView(a, MainUiTheme.dark(), Page.IME_SCHEMES, { opened = it })
        a.setContentView(view)
        assertTrue(all(view).none { it.tag == "ime_fuzzy_0" })
        row(view, "Fuzzy Pinyin").performClick(); assertEquals(Page.IME_FUZZY, opened)
        val fuzzy = mount(a, Page.IME_FUZZY)
        for (bit in 0..9) switch(fuzzy, "ime_fuzzy_$bit").performClick()
        assertEquals(1023, pro(a).getInt("fuzzy"))
        switch(fuzzy, "ime_fuzzy_4").performClick(); assertEquals(1007, pro(a).getInt("fuzzy"))
        val route = NativeSettingsRoute(Page.TYPING).child(Page.IME_SCHEMES).child(Page.IME_FUZZY)
        assertEquals(Page.IME_SCHEMES, route.parent!!.page)
        assertEquals(Page.TYPING, route.parent!!.parent!!.page)
    }
    @Test fun allSevenShuangpinAndBothWubiPersistWithoutLosingOtherFields() = fixture { a ->
        prefs(a).edit().putString("ime_actor_pro", "{\"traditional\":true,\"snippets\":[]}").apply()
        val view = mount(a, Page.IME_SCHEMES)
        val schemes = listOf("full", "flypy", "natural", "microsoft", "sogou", "abc", "pyjj", "ziguang", "wubi86", "wubi98")
        schemes.forEachIndexed { index, expected ->
            pick(view, "Chinese scheme", index)
            assertEquals(expected, pro(a).getString("scheme"))
            assertTrue(pro(a).getBoolean("traditional")); assertTrue(pro(a).has("snippets"))
        }
        assertFalse(prefs(a).getBoolean("ime_actor_enabled", false))
    }
    @Test fun cancelledAndDelayedPickersRespectLatestConfiguration() = fixture { a ->
        val view = mount(a, Page.IME_SCHEMES)
        row(view, "Chinese scheme").performClick(); sheet().getButton(DialogInterface.BUTTON_NEGATIVE).performClick()
        assertFalse(prefs(a).contains("ime_actor_pro"))
        row(view, "Chinese scheme").performClick()
        prefs(a).edit().putString("ime_actor_pro", "{\"templates\":true}").apply()
        val picker = sheet(); picker.listView.performItemClick(picker.listView.adapter.getView(1, null, picker.listView), 1, 1)
        assertTrue(pro(a).getBoolean("templates")); assertEquals("flypy", pro(a).getString("scheme"))
    }
    @Test fun appearanceAndFeedbackAreSeparateAndUseProductionPreferenceTypes() = fixture { a ->
        val appearance = mount(a, Page.IME_APPEARANCE)
        pick(appearance, "Keyboard form", 4); assertEquals("Split", prefs(a).getString("ime_keyboard_form", null))
        pick(appearance, "Candidate size", 2); assertEquals(2, prefs(a).getInt("ime_candidate_size", 0))
        assertTrue(all(appearance).none { it.tag == "ime_key_sound" })
        val feedback = mount(a, Page.IME_FEEDBACK)
        pick(feedback, "Primary letter gesture", 2)
        assertEquals(ImeLetterGestureMode.OverlayHandwriting, ImeLetterGestureMode.read(prefs(a)))
        assertTrue(pro(a).getBoolean("handwriting"))
        pick(feedback, "Primary letter gesture", 0)
        assertEquals(ImeLetterGestureMode.NormalTap, ImeLetterGestureMode.read(prefs(a)))
        for (key in listOf("ime_letter_cursor", "ime_swipe_symbols", "ime_long_press_symbols")) {
            assertTrue(switch(feedback, key).isChecked)
            switch(feedback, key).performClick(); assertFalse(prefs(a).getBoolean(key, true))
            switch(feedback, key).performClick(); assertTrue(prefs(a).getBoolean(key, false))
        }
        pick(feedback, "Long-press delay", 0); assertEquals(250, prefs(a).getInt("ime_hold_delay", 0))
        pick(feedback, "Swipe-up distance", 4); assertEquals(64, prefs(a).getInt("ime_swipe_distance", 0))
        pick(feedback, "Vibration duration", 2); assertEquals(20L, prefs(a).getLong("key_haptic_duration_ms", 0))
        switch(feedback, "ime_key_sound").performClick(); assertTrue(prefs(a).getBoolean("ime_key_sound", false))
    }
    @Test fun laboratoryRank32AndDynamicHitModesPersistWithoutEnablingMaster() = fixture { a ->
        val view = mount(a, Page.IME_EXPERIMENTS)
        switch(view, "ime_rank32_enabled").performClick()
        assertTrue(prefs(a).getBoolean("ime_rank32_enabled", false))
        listOf("OFF", "SHADOW", "GAP_ONLY", "BOUNDED").forEachIndexed { index, value ->
            pick(view, "Dynamic hit regions", index)
            assertEquals(value, prefs(a).getString("ime_dynamic_hit_mode", null))
        }
        assertFalse(prefs(a).getBoolean("ime_actor_enabled", false))
    }
    @Test fun clipboardConsentIsIndependentAndNeverEnablesExperimentalMaster() = fixture { a ->
        val view = mount(a, Page.IME_SMART)
        switch(view, "clipboard_auto").performClick(); assertTrue(pro(a).getBoolean("clipboard_auto"))
        assertFalse(pro(a).optBoolean("clipboard"))
        switch(view, "clipboard").performClick(); assertTrue(pro(a).getBoolean("clipboard"))
        assertFalse(prefs(a).getBoolean("ime_actor_enabled", false))
    }
    @Test fun migrationFenceRejectsWritesOnEveryDepth() = fixture { a ->
        OpenLessMigrationState.attach(a)
        val lease = OpenLessMigrationState.acquire("")
        try {
            val experiments = mount(a, Page.IME_EXPERIMENTS)
            touchControl(switch(experiments, "ime_actor_enabled"))
            assertFalse(switch(experiments, "ime_actor_enabled").isChecked)
            assertFalse(prefs(a).contains("ime_actor_enabled"))
            val appearance = mount(a, Page.IME_APPEARANCE)
            touchControl(switch(appearance, ImeHardwarePreferences.ENABLED))
            assertFalse(switch(appearance, ImeHardwarePreferences.ENABLED).isChecked)
            assertFalse(switch(appearance, ImeHardwarePreferences.SHIFT).isEnabled)
            val fuzzy = mount(a, Page.IME_FUZZY)
            touchControl(switch(fuzzy, "ime_fuzzy_0"))
            assertFalse(switch(fuzzy, "ime_fuzzy_0").isChecked)
            assertFalse(prefs(a).contains("ime_actor_pro"))
        } finally { OpenLessMigrationState.finish(lease, false) }
    }
    @Test fun optionalAssetsAndExplicitPairingRemainHonest() = fixture { a ->
        val schemes = mount(a, Page.IME_SCHEMES)
        assertNotNull(all(schemes).single { it.tag == "wanxiang_model_card" })
        val labels = all(schemes).filterIsInstance<android.widget.TextView>().joinToString("\n") { it.text }
        assertTrue(labels.contains("Basic offline input works without downloading it"))
        assertTrue(labels.contains(WanxiangModelStore.URL))
        assertNotNull(all(schemes).single { it.tag == "wanxiang_download" })
        row(schemes, "Local contact dictionary").performClick()
        assertEquals(ImeContactsActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
        val experiments = mount(a, Page.IME_EXPERIMENTS)
        row(experiments, "Pair LAN remote microphone").performClick()
        assertEquals(RemoteMicrophoneActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
    }
    @Test fun toolbarVisibilityAndOrderingRespondToRealTouch() = fixture { a ->
        val view = mount(a, Page.IME_APPEARANCE)
        row(view, "Customize toolbar").performClick()
        val ids = ImeToolbarConfig.order(prefs(a))
        val original = ImeToolbarConfig.visible(prefs(a))
        val draft = original.toMutableSet()
        for (id in ids) {
            val index = ImeToolbarConfig.order(prefs(a)).indexOf(id)
            val control = all(sheet().window!!.decorView).filterIsInstance<NativeSwitch>()[index]
            assertNotNull(sheet().window!!.decorView.findViewWithTag<android.view.View>("ime-toolbar-icon-$id"))
            val before = id in draft
            val enabled = control.isEnabled
            touchControl(control)
            if (enabled) { if (before) draft.remove(id) else draft.add(id) }
            assertEquals(id in draft, all(sheet().window!!.decorView).filterIsInstance<NativeSwitch>()[index].isChecked)
            assertEquals(original, ImeToolbarConfig.visible(prefs(a)))
            assertTrue(draft.size <= ImeToolbarConfig.MAX_VISIBLE)
        }
        val moveDown = all(sheet().window!!.decorView).filterIsInstance<android.widget.Button>().first {
            it.contentDescription?.toString()?.endsWith("move down") == true && it.isEnabled
        }
        touchControl(moveDown)
        assertEquals(ids, ImeToolbarConfig.order(prefs(a)))
        sheet().getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        assertEquals(ids[0], ImeToolbarConfig.order(prefs(a))[1])
        assertEquals(draft, ImeToolbarConfig.visible(prefs(a)).toSet())
    }

    @Test fun retiredPhrasesHaveNoSettingsEntryOrRecallToggle() = fixture { a ->
        val view = mount(a, Page.IME_SMART)
        val labels=all(view).filterIsInstance<android.widget.TextView>().map { it.text.toString() }
        assertFalse(labels.any { it.contains("phrases", ignoreCase=true) && !it.contains("offline", ignoreCase=true) })
        assertFalse(labels.any { it.contains("常用语") })
        assertFalse(prefs(a).contains("ime_actor_pro"))
    }
}
