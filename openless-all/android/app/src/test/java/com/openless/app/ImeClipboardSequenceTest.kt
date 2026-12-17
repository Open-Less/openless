package com.openless.app

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w1080dp-h1920dp-mdpi")
class ImeClipboardSequenceTest {
    private fun setField(target: Any, name: String, value: Any?) {
        var type: Class<*>? = target.javaClass
        while (type != null) {
            runCatching { type.getDeclaredField(name) }.getOrNull()?.let {
                it.isAccessible = true
                it.set(target, value)
                return
            }
            type = type.superclass
        }
        error("field $name not found")
    }

    @Test fun probeLifecycleRunsOnCreateAndListenerIsRegistered() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).create().get()
        val active = OpenLessImeService::class.java.declaredFields
            .firstOrNull { it.name == "activeInstance" }!!
            .apply { isAccessible = true }
            .get(service)
        println("activeInstance=" + active)
        assertNotNull("onCreate should run on buildService().get()", active)
    }

    @Test fun threeConsecutiveCopiesAllSurviveOpeningClipboardPanel() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).create().get()
        service.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).edit()
            .putBoolean("ime_actor_enabled", false).commit()
        OpenLessClipboardHistory.clearNonFavorites(service)
        val ime = InputMethodService::class.java
        for (name in listOf("mIsInputViewShown", "mDecorViewVisible")) {
            ime.getDeclaredField(name).apply { isAccessible = true }.setBoolean(service, true)
        }
        ime.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }
            .set(service, BaseInputConnection(View(service), true))
        ime.getDeclaredField("mInputEditorInfo").apply { isAccessible = true }
            .set(service, EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT })
        val manager = service.getSystemService(ClipboardManager::class.java)!!
        val copies = listOf("第一条", "第二条", "第三条")
        copies.forEach { manager.setPrimaryClip(ClipData.newPlainText("copy", it)) }
        println("history after copies=" + OpenLessClipboardHistory.load(service).map { it.text })
        // Open the clipboard panel through the same path the keyboard uses.
        val build = OpenLessImeService::class.java.getDeclaredMethod("buildClipboardView").apply { isAccessible = true }
        val panel = build.invoke(service) as View
        println("panel rows=" + (0..5).map { panel.findViewWithTag<View>("ime-clip-item-$it")?.let { v -> (v as android.widget.TextView).text } })
        val shown = (0..2).map { panel.findViewWithTag<View>("ime-clip-item-$it") as? android.widget.TextView }
        assertEquals(copies.reversed(), shown.map { it?.text })
        assertTrue(OpenLessClipboardHistory.load(service).map { it.text }.containsAll(copies))
        OpenLessClipboardHistory.clearNonFavorites(service)
    }
}
