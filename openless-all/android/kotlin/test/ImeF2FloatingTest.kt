package com.openless.app

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.SeekBar
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeF2FloatingTest {
    private fun layout(shell: ImeFlexShell) {
        fun exact(n: Int) = View.MeasureSpec.makeMeasureSpec(n, View.MeasureSpec.EXACTLY)
        shell.measure(exact(320), exact(400)); shell.layout(0, 0, 320, 400)
    }
    private fun ViewGroup.click(title: String) {
        val views = ArrayList<View>()
        findViewsWithText(views, title, View.FIND_VIEWS_WITH_TEXT)
        views.filterIsInstance<TextView>().single { it.text.toString() == title }.performClick()
    }
    @Test fun railExtendsTouchableBodyAndDockRestoresOpaqueContent() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putString("ime_keyboard_form", "Floating").putInt(ImeFloatingPolicy.OPACITY, 32).commit()
            val body = View(c); val shell = ImeFlexShell(c,body); c.setContentView(shell)
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle(); layout(shell)
            val rail = shell.controls.rail
            assertEquals(rail.bottom, shell.touchBounds().top); assertEquals(rail.bottom, body.top)
            assertTrue(rail.height > 0); assertNotNull(ImeVisibleGeometry.inWindow(rail))
            assertEquals(.45f, body.alpha, .001f)
            val seek = rail.getChildAt(2) as SeekBar
            seek.progress = 30; assertEquals(.75f, body.alpha, .001f)
            val key = android.view.KeyEvent.KEYCODE_DPAD_RIGHT
            seek.onKeyDown(key, android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, key))
            assertEquals(seek.progress + 45, prefs.getInt(ImeFloatingPolicy.OPACITY, 0))
            rail.click("停靠 ↓"); layout(shell)
            assertFalse(shell.floating); assertEquals(View.GONE, rail.visibility); assertEquals(1f, body.alpha, .001f)
        }
    }
    @Test fun compactVoiceRoutesPreviewActionsAndRestoresTheSameTypingView() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); c.getSharedPreferences("openless_ime_ui",0).edit().clear().putString("ime_keyboard_form","Floating").commit()
            val body = View(c); val shell = ImeFlexShell(c, body); c.setContentView(shell); layout(shell)
            val old = shell.touchBounds(); val ui = shell.controls
            val events = mutableListOf<String>()
            ui.dictate = { events.add(it.name) }; ui.delete = { events.add("delete") }; ui.enter = { events.add("enter") }
            ui.rail.click("语音"); layout(shell)
            assertEquals(View.INVISIBLE, body.visibility); assertTrue(shell.touchBounds().height() < old.height())
            val mic = (ui.voice.getChildAt(1) as ViewGroup).getChildAt(1) as ImeVoiceButton
            ui.render("开始",false,false,true,false,null); ui.voice.click("润色"); mic.performClick()
            ui.render("实时预览",true,false,false,true,.4f)
            assertEquals("实时预览", (ui.voice.getChildAt(0) as TextView).text)
            assertFalse(ui.rail.getChildAt(0).isEnabled); ui.voice.click("翻译"); mic.performClick()
            ui.render("完成",false,false,true,false,null); ui.voice.click("翻译"); mic.performClick()
            ui.voice.click("⌫"); ui.voice.click("↵")
            assertEquals(listOf("POLISH", "TRANSLATE", "NORMAL", "delete", "enter"), events)
            ui.rail.click("打字"); layout(shell); assertEquals(View.VISIBLE, body.visibility); assertEquals(old, shell.touchBounds())
        }
    }
}
