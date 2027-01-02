package com.openless.app

import android.app.Activity
import android.app.Application
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.InputDevice
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.InputDeviceBuilder

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, manifest = Config.NONE)
class ImePhysicalKeyboardTest {
    private val ime = Robolectric.buildService(OpenLessImeService::class.java).get()
    private val prefs = ime.getSharedPreferences("openless_ime_ui", 0)
    private val info = EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT; packageName = "test.editor" }
    private val editor = object : BaseInputConnection(View(ime), true) {
        override fun getTextBeforeCursor(length: Int, flags: Int) = "Hello. "
    }
    private fun field(name: String) = OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }
    init {
        fun set(name: String, value: Any) = InputMethodService::class.java.getDeclaredField(name).apply {
            isAccessible = true; set(ime, value)
        }
        set("mStartedInputConnection", editor); set("mInputEditorInfo", info)
        set("mIsInputViewShown", true); set("mDecorViewVisible", true)
    }
    private fun enable(key: String = ImeHardwarePreferences.ENABLED, value: Boolean = true) {
        prefs.edit().putBoolean(key, value).commit()
    }
    private fun key(code: Int, up: Boolean = false, meta: Int = 0, flags: Int = 0, repeat: Int = 0,
        deviceId: Int = 42, time: Long = 1L): Boolean {
        val source = InputDevice.SOURCE_KEYBOARD
        val device = InputDeviceBuilder.newBuilder().setId(deviceId).setSources(source).setExternal(true).setName("Keyboard").build()
        val event = KeyEvent(time, time + 1, if (up) KeyEvent.ACTION_UP else KeyEvent.ACTION_DOWN,
            code, repeat, meta, deviceId, 0, flags, source)
        shadowOf(event).setDevice(device)
        return if (up) ime.onKeyUp(code, event) else ime.onKeyDown(code, event)
    }

    @Test fun defaultOffAndHostChordsNeverCollapseOrConsume() {
        for (code in listOf(KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_DEL, KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_F4)) {
            assertFalse(key(code)); assertFalse(key(code, up = true))
        }
        enable()
        assertFalse(key(KeyEvent.KEYCODE_SPACE, flags = KeyEvent.FLAG_SOFT_KEYBOARD))
        assertFalse(key(KeyEvent.KEYCODE_SPACE, meta = KeyEvent.META_CTRL_ON))
        assertFalse(key(KeyEvent.KEYCODE_F4))
        for (code in listOf(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_V, KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_3)) {
            for (modifier in listOf(KeyEvent.META_CTRL_ON, KeyEvent.META_META_ON, KeyEvent.META_ALT_ON)) {
                assertFalse(key(code, meta = modifier)); assertFalse(key(code, up = true, meta = modifier))
            }
        }
        assertFalse(field("physicalInput").getBoolean(ime))
    }

    @Test fun sensitiveAndPrivateEditorsDoNotAcquireKeysOrVoice() {
        enable(); enable(ImeHardwarePreferences.CTRL_SPACE); enable(ImeHardwarePreferences.VOICE)
        for (password in listOf(false, true)) {
            info.inputType = InputType.TYPE_CLASS_TEXT or if (password) InputType.TYPE_TEXT_VARIATION_PASSWORD else 0
            info.imeOptions = if (password) 0 else EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            assertFalse(key(KeyEvent.KEYCODE_SPACE)); assertFalse(key(KeyEvent.KEYCODE_DEL))
            assertFalse(key(KeyEvent.KEYCODE_SPACE, meta = KeyEvent.META_CTRL_ON))
            assertFalse(key(KeyEvent.KEYCODE_F4))
            assertFalse(field("physicalInput").getBoolean(ime))
        }
    }

    @Test fun shiftIsAHostPairAndOnlyAnUninterruptedEnabledTapChangesLanguage() {
        enable()
        ime.onCreateInputView()
        val shift = KeyEvent.KEYCODE_SHIFT_LEFT
        fun language() = field("latinInputMode").get(ime).toString()
        // Exercise both shortcuts in the Pinyin → English direction: the JVM
        // test host cannot load the Android Rime .so to open a new session.
        fun fromPinyin() {
            val mode = field("latinInputMode")
            mode.set(ime, mode.type.enumConstants.single { it.toString() == "PINYIN" })
        }
        fromPinyin()
        fun down() = assertFalse(key(shift))
        fun up() = assertFalse(key(shift, up = true))
        down(); up(); assertEquals("PINYIN", language())
        enable(ImeHardwarePreferences.SHIFT)
        down(); key(KeyEvent.KEYCODE_C, meta = KeyEvent.META_CTRL_ON); up()
        down(); assertFalse(key(shift, up = true, flags = KeyEvent.FLAG_CANCELED))
        down(); assertFalse(key(shift, up = true, deviceId = 43)); up()
        down(); enable(ImeHardwarePreferences.SHIFT, false); up()
        enable(ImeHardwarePreferences.SHIFT)
        down(); ime.onWindowHidden(); up()
        assertEquals("PINYIN", language())
        down(); up(); assertEquals("ENGLISH", language())
        fromPinyin()
        val space = KeyEvent.KEYCODE_SPACE
        assertFalse(key(space, meta = KeyEvent.META_CTRL_ON))
        enable(ImeHardwarePreferences.CTRL_SPACE)
        assertTrue(key(space, meta = KeyEvent.META_CTRL_ON, time = 3))
        assertTrue(key(space, meta = KeyEvent.META_CTRL_ON, time = 3, repeat = 1))
        assertEquals("ENGLISH", language())
        enable(value = false)
        assertTrue(key(space, up = true, time = 3))
        assertFalse(key(space, up = true, time = 3))
        assertFalse(key(space, meta = KeyEvent.META_CTRL_ON, time = 4))
    }

    @Test fun draftReceivesBothEdgesAndNewTargetCannotInheritRepeats() {
        enable()
        val seen = mutableListOf<Int>()
        field("draftEdit").set(ime, EditText(ime))
        field("draftConnection").set(ime, object : BaseInputConnection(View(ime), true) {
            override fun sendKeyEvent(event: KeyEvent): Boolean { seen += event.action; return true }
        })
        val code = KeyEvent.KEYCODE_DEL
        assertTrue(key(code)); assertFalse(key(code, up = true, deviceId = 43))
        enable(value = false)
        assertTrue(key(code, repeat = 1)); assertTrue(key(code, up = true))
        assertEquals(listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP), seen)
        assertFalse(key(code, time = 2))
        enable()
        assertTrue(key(code, time = 3))
        ime.onWindowHidden()
        field("draftEdit").set(ime, null); field("draftConnection").set(ime, null)
        assertTrue(key(code, repeat = 1, time = 3)); assertTrue(key(code, up = true, time = 3))
        assertEquals(listOf(0, 1, 0, 1), seen)
        assertFalse(key(code, up = true, time = 3))
    }

    @Test fun topRowAndOptInNumpadSelectTheShownPageAndEscapeDismissesOnlyTheLayer() {
        enable()
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            field("typingPanel").set(ime, panel)
            val controller = OpenLessImeService::class.java.getDeclaredMethod("getRimePinyinController").apply { isAccessible = true }.invoke(ime)
            RimePinyinController::class.java.getDeclaredField("encoding").apply { isAccessible = true }.set(controller, "ni")
            val bar = panel.hardwareBar
            c.setContentView(bar)
            bar.show(true)
            val selected = mutableListOf<Int>()
            bar.submit("ni", List(13) { i -> ImeTypingPanel.Candidate("词$i", { selected += i }) }, 1)
            bar.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY))
            bar.layout(0, 0, 1080, 320)
            fun press(code: Int) { assertTrue(key(code)); assertTrue(key(code, up = true)) }
            assertFalse(key(KeyEvent.KEYCODE_NUMPAD_2))
            press(KeyEvent.KEYCODE_2); press(KeyEvent.KEYCODE_PAGE_DOWN)
            enable(ImeHardwarePreferences.NUMPAD)
            press(KeyEvent.KEYCODE_NUMPAD_2); press(KeyEvent.KEYCODE_PAGE_UP); press(KeyEvent.KEYCODE_NUMPAD_1)
            assertEquals(listOf(1, 6, 0), selected)
            panel.showHardwareEmoji(); assertTrue(bar.hasAccessory)
            press(KeyEvent.KEYCODE_ESCAPE); assertFalse(bar.hasAccessory)
            assertEquals(listOf(1, 6, 0), selected)
        }
    }

    @Test fun automaticSentenceCapitalIsOptInAndDoesNotReplaceExplicitShift() {
        val state = field("shiftState")
        val auto = field("autoShift")
        val update = OpenLessImeService::class.java.getDeclaredMethod("updateAutoShift", Boolean::class.javaPrimitiveType).apply { isAccessible = true }
        fun refresh() { update.invoke(ime, false) }
        refresh(); assertEquals("OFF", state.get(ime).toString())
        enable("ime_english_auto_capitalize"); refresh()
        assertTrue(auto.getBoolean(ime)); assertEquals("SHIFT_ONCE", state.get(ime).toString())
        enable("ime_english_auto_capitalize", false); refresh()
        assertEquals("OFF", state.get(ime).toString())
        for (name in listOf("SHIFT_ONCE", "CAPS_LOCK")) {
            state.set(ime, state.type.enumConstants.single { it.toString() == name }); refresh()
            assertEquals(name, state.get(ime).toString())
        }
    }
}
