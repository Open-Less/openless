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
        findViewsWithText(views, title, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        views.single { it.contentDescription == title }.performClick()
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
            val children = (0 until rail.childCount).map(rail::getChildAt)
            assertTrue(children.none { it is SeekBar || it is TextView })
            assertEquals(listOf("voice", "dock", "hide"), children.filter { it.isClickable }.map { it.tag })
            var hidden = false
            shell.controls.hide = { hidden = true }; rail.click("收起键盘"); assertTrue(hidden)
            prefs.edit().putInt(ImeFloatingPolicy.OPACITY, 75).apply()
            for (view in listOf(body, rail, shell.controls.voice)) assertEquals(.75f, view.alpha, .001f)
            rail.click("恢复到底部停靠"); layout(shell)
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
            ui.rail.click("语音键盘"); layout(shell)
            assertEquals(View.INVISIBLE, body.visibility); assertTrue(shell.touchBounds().height() < old.height())
            val mic = ui.voice.getChildAt(1) as ImeVoiceButton
            val bar = ui.voice.getChildAt(2) as ViewGroup
            assertEquals(listOf("modes", "polish", "translation", "erase", "enter"), (0 until bar.childCount).map { bar.getChildAt(it).tag })
            ui.render("开始",false,false,true,false,null); ui.voice.click("润色"); mic.performClick()
            ui.render("实时预览",true,false,false,true,.4f)
            assertEquals("实时预览", (ui.voice.getChildAt(0) as TextView).text)
            assertFalse(ui.rail.getChildAt(0).isEnabled); ui.voice.click("翻译"); mic.performClick()
            ui.render("完成",false,false,true,false,null); ui.voice.click("翻译"); mic.performClick()
            ui.voice.click("退格"); ui.voice.click("回车")
            assertEquals(listOf("POLISH", "TRANSLATE", "NORMAL", "delete", "enter"), events)
            ui.voice.click("打字键盘"); layout(shell); assertEquals(View.VISIBLE, body.visibility); assertEquals(old, shell.touchBounds())
        }
    }
}
