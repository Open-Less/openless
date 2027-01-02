package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.GridLayout
import android.widget.TextView
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeKeyboardPickerTest {
    @Test fun sixCenteredSquareCardsRouteEveryChoiceAndHighlightOnlyActiveMode() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            for (dark in listOf(false, true)) for (width in listOf(320, 480, 1080)) {
                val choices = mutableListOf<String>()
                val picker = ImeKeyboardPicker(activity, ImePalette.resolve(dark), "wubi") { choices += it }
                activity.setContentView(picker)
                picker.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(500, View.MeasureSpec.EXACTLY))
                picker.layout(0, 0, width, 500)
                val grid = picker.getChildAt(0) as GridLayout
                assertEquals(3, grid.columnCount); assertEquals(2, grid.rowCount); assertEquals(6, grid.childCount)
                val cards = (0 until grid.childCount).map { grid.getChildAt(it) as TextView }
                assertEquals(listOf("拼音九键", "拼音二十六键", "手写", "五笔键盘", "双拼键盘", "笔画键盘"), cards.map { it.text.toString() })
                assertEquals(listOf("五笔键盘"), cards.filter { it.isSelected }.map { it.text.toString() })
                assertEquals(width.toFloat(), (cards.first().left + cards[2].right).toFloat(), 1f)
                assertEquals(500f, (cards.first().top + cards.last().bottom).toFloat(), 1f)
                assertTrue(cards.first().width <= (IME_TILE_DP * activity.resources.displayMetrics.density).toInt())
                cards.forEach { card ->
                    assertTrue(card.width > 0); assertEquals(card.width, card.height)
                    assertTrue(card.left >= 0); assertTrue(card.right <= grid.width)
                    assertTrue(card.isFocusable); assertTrue(card.performClick())
                }
                assertEquals(ImeKeyboardChoices.all.map { it.id }, choices)
            }
        }
    }

    @Test fun pickerConfigResetsIncompatibleSchemeFlagsWithoutEnablingLearningOrCloud() {
        val context = RuntimeEnvironment.getApplication()
        val prefs = context.getSharedPreferences("picker-config", 0)
        for ((id, scheme, t9) in listOf(
            Triple("wubi", "wubi86", false), Triple("double", "flypy", false),
            Triple("pinyin9", "full", true), Triple("pinyin26", "full", false),
            Triple("english", "full", false),
            Triple("handwriting", "full", false),
        )) {
            prefs.edit().clear().putString("ime_actor_pro", "{\"scheme\":\"wubi98\",\"t9\":true,\"penalty\":900}").commit()
            ImeKeyboardModeConfig.activate(prefs, id)
            val config = JSONObject(prefs.getString("ime_actor_pro", "{}")!!)
            assertEquals(scheme, config.getString("scheme")); assertEquals(t9, config.getBoolean("t9"))
            assertEquals(900, config.getInt("penalty"))
            assertFalse(prefs.getBoolean("ime_actor_learning", false))
            assertFalse(config.optBoolean("translation_cloud")); assertFalse(config.optBoolean("ai_panel"))
            assertFalse("Keyboard selection must not enable experiments", prefs.getBoolean("ime_actor_enabled", false))
            assertEquals(if (id == "pinyin14") "pinyin26" else id, prefs.getString("ime_keyboard_choice", null))
        }
        prefs.edit().putString("ime_actor_pro", "broken json").commit()
        ImeKeyboardModeConfig.activate(prefs, "pinyin26")
        assertEquals("full", ImeKeyboardModeConfig.read(prefs).getString("scheme"))
    }

    @Test fun baselineSchemesRemainUsableWithoutWakingPreviouslyDisabledExperimentalExtras() {
        val prefs = RuntimeEnvironment.getApplication().getSharedPreferences("keyboard-session", 0)
        prefs.edit().clear().putString("ime_actor_pro", "{\"ai_panel\":true,\"clipboard_auto\":true,\"translation_cloud\":true,\"clipboard\":true,\"handwriting\":true}").commit()
        for (id in listOf("pinyin26", "pinyin9", "handwriting", "wubi", "double", "english")) {
            ImeKeyboardModeConfig.activate(prefs, id)
            val config=ImeKeyboardModeConfig.sessionConfig(prefs)
            assertEquals(id == "handwriting", config.getBoolean("handwriting"))
            assertEquals(id == "pinyin9", config.getBoolean("t9"))
            for (key in listOf("ai_panel", "clipboard_auto", "translation", "translation_cloud", "clipboard")) assertFalse(config.getBoolean(key))
            assertFalse(prefs.getBoolean("ime_actor_enabled", false))
        }
        assertTrue(ImeKeyboardModeConfig.sessionConfig(prefs, "polish").getBoolean("ai_panel"))
        assertTrue(ImeKeyboardModeConfig.sessionConfig(prefs, "handwriting").getBoolean("handwriting"))
        prefs.edit().putBoolean("ime_actor_enabled", true).commit()
        assertTrue(ImeKeyboardModeConfig.sessionConfig(prefs).getBoolean("clipboard"))
        assertTrue(ImeKeyboardModeConfig.sessionConfig(prefs).getBoolean("handwriting"))
    }

    @Test fun selectionCoalescesWhileDrainingButQuarantineBlocksFurtherSwitches() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val decoder = RimePinyinController(service, request = { _, _, _ -> JSONObject() }, initialize = {}, ready = { true }, engineGeneration = { 0L })
        service.javaClass.getDeclaredField("rimePinyinController\$delegate").apply { isAccessible = true }.set(service, lazyOf(decoder))
        service.onCreateInputView()
        val pending = service.javaClass.getDeclaredField("pendingKeyboardChoice").apply { isAccessible = true }
        val owner = service.javaClass.getDeclaredField("liveWriterOwner").apply { isAccessible = true }.get(service) as ImeWriterOwner
        pending.set(service, { error("superseded switch must not run") })
        var latest = pending.get(service)
        for (choice in listOf("handwriting", "wubi", "double", "stroke", "pinyin26")) {
            service.selectKeyboardChoice(choice)
            assertNotSame(latest, pending.get(service))
            latest = pending.get(service)
            assertNotNull(latest)
        }
        service.selectKeyboardChoice("not-a-keyboard")
        assertSame(latest, pending.get(service))
        (latest as Function0<*>).invoke()
        assertEquals("pinyin26", service.getSharedPreferences("openless_ime_ui", 0).getString("ime_last_chinese_keyboard", null))
        owner.quarantine()
        service.selectKeyboardChoice("stroke")
        assertSame(latest, pending.get(service))
        service.javaClass.getDeclaredMethod("stopLiveIme", Boolean::class.javaPrimitiveType)
            .apply { isAccessible = true }.invoke(service, false)
        assertNull(pending.get(service))
        decoder.shutdown()
    }

    @Test fun removedToolsStayAbsentEvenWithLegacyPersistedToolbarPreferences() {
        val context = RuntimeEnvironment.getApplication()
        val prefs = context.getSharedPreferences("picker-toolbar", 0)
        prefs.edit().clear().putString("ime_toolbar_order", "traditional,voice,modes").putString("ime_toolbar_hidden", "").commit()
        assertFalse("voice" in ImeToolbarConfig.tools)
        assertFalse("traditional" in ImeToolbarConfig.tools)
        assertFalse("traditional" in ImeToolbarConfig.order(prefs))
        assertFalse("traditional" in ImeToolbarConfig.visible(prefs))
        assertFalse("voice" in ImeToolbarConfig.order(prefs))
        assertFalse("traditional" in ImeToolbarConfig.labels)
    }

    @Test fun serviceMigratesVoicePageAndRoutesRealKeyboardChoicesWithoutAnEditor() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val decoder = RimePinyinController(service, request = { _, _, _ -> JSONObject() }, initialize = {}, ready = { true }, engineGeneration = { 0L })
        service.javaClass.getDeclaredField("rimePinyinController\$delegate").apply { isAccessible = true }.set(service, lazyOf(decoder))
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().clear().putString("input_mode", "voice").commit()
        service.javaClass.getDeclaredMethod("restoreInputMode").apply { isAccessible = true }.invoke(service)
        assertEquals(OpenLessImeService.InputMode.ENGLISH, service.inputMode)
        val root = service.onCreateInputView()
        assertNull(root.findViewWithTag<View>("ime-toolbar-voice"))
        service.swipeInputMode(-1); service.swipeInputMode(-1); service.swipeInputMode(-1)
        assertEquals(OpenLessImeService.InputMode.STROKE, service.inputMode)
        service.routeToolbarAction("modes")
        val panelField = service.javaClass.getDeclaredField("typingPanel").apply { isAccessible = true }
        val panel = panelField.get(service) as ImeTypingPanel
        assertTrue(panel.findViewWithTag<View>("ime-keyboard-choice-stroke").isSelected)
        for (choice in ImeKeyboardChoices.all) {
            service.selectKeyboardChoice(choice.id)
            // A switch may need the decoder's commitRaw publication before it can run.
            RimeTaskQueue.run { Unit }
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(choice.id, if (choice.id == "stroke") OpenLessImeService.InputMode.STROKE else OpenLessImeService.InputMode.ENGLISH, service.inputMode)
            // Without a supported editor/native actor, experimental modes truthfully fall back.
            assertEquals(when (choice.id) { "stroke" -> "stroke"; "english" -> "english"; else -> "pinyin26" }, service.selectedKeyboardChoice())
        }
        service.selectKeyboardChoice("english")
        service.routeToolbarAction("traditional")
        assertFalse(ImeScriptPreference.read(service))
        decoder.shutdown()
    }

    @Test fun recordingDoesNotReintroduceVoiceSlot() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get(); val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(activity, palette, View(activity), null, {}, {}, {}, {})
            var taps = 0
            val panel = ImeTypingPanel(activity, palette, header, {}, {}, { false }, {}, onToolbarVoice = { taps++ })
            activity.setContentView(panel)
            assertNull(header.findViewWithTag<View>("ime-toolbar-voice"))
            panel.renderVoice("录音中", true, false)
            assertNull(header.findViewWithTag<View>("ime-toolbar-voice"))
            assertEquals(0, taps)
            assertTrue(header.isShown)
            assertNull(panel.findViewWithTag<View>("ime-keyboard-picker"))
        }
    }

    @Test fun panelDispatchesAllEightCardsAndLogoClosesThePicker() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get(); val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(activity, palette, View(activity), null, {}, {}, {}, {})
            val choices = mutableListOf<String>()
            val panel = ImeTypingPanel(activity, palette, header, {}, {}, { false }, {}, onKeyboardChoice = { choices += it }, selectedKeyboard = { "english" })
            activity.setContentView(panel)
            ImeKeyboardChoices.all.forEach { choice ->
                panel.openTool("modes")
                assertNull(panel.findViewWithTag<View>("ime-keyboard-choice-english"))
                assertTrue(panel.findViewWithTag<View>("ime-keyboard-choice-pinyin26").isSelected)
                panel.findViewWithTag<View>("ime-keyboard-choice-${choice.id}").performClick()
                assertNull(panel.findViewWithTag<View>("ime-keyboard-picker"))
            }
            assertEquals(ImeKeyboardChoices.all.map { it.id }, choices)
            panel.openTool("modes")
            panel.findViewWithTag<View>("ime-toolbar-more").performClick()
            assertNull(panel.findViewWithTag<View>("ime-keyboard-picker"))
        }
    }
}
