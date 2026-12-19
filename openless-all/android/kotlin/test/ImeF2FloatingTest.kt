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
            assertEquals(listOf("voice", null, "dock"), children.map { it.tag })
            assertFalse(children[1].isClickable); assertTrue(children[1].width > 0)
            assertEquals(rail.width, children.last().right)
            prefs.edit().putInt(ImeFloatingPolicy.OPACITY, 75).apply()
            for (view in listOf(body, rail, shell.controls.voice)) assertEquals(.75f, view.alpha, .001f)
            rail.click("恢复到底部停靠"); layout(shell)
            assertFalse(shell.floating); assertEquals(View.GONE, rail.visibility); assertEquals(1f, body.alpha, .001f)
        }
    }
    @Test fun voiceMicDragMovesAndPersistsWithoutRecordingThenTapRecords() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putString("ime_keyboard_form", "Floating").commit()
            val shell = ImeFlexShell(c, View(c))
            c.setContentView(shell)
            layout(shell)
            val ui = shell.controls
            var recordings = 0
            ui.dictate = { recordings++ }
            ui.rail.click("语音键盘")
            ui.render("", false, false, true, false, null)
            layout(shell)
            val mic = (ui.voice.getChildAt(2) as ViewGroup).getChildAt(1)
            assertEquals((70 * c.resources.displayMetrics.density).toInt(), mic.width)
            fun send(action: Int, dx: Float, dy: Float) {
                val r = android.graphics.Rect()
                mic.getDrawingRect(r)
                shell.offsetDescendantRectToMyCoords(mic, r)
                val e = android.view.MotionEvent.obtain(0, 20, action, r.exactCenterX() + dx, r.exactCenterY() + dy, 0)
                try { assertTrue(shell.dispatchTouchEvent(e)) } finally { e.recycle() }
            }
            val before = shell.touchBounds()
            send(0, 0f, 0f)
            send(2, 32f, -60f)
            send(1, 32f, -60f)
            layout(shell)
            assertEquals(0, recordings)
            assertTrue(shell.touchBounds().left > before.left)
            assertEquals(before.top - 60, shell.touchBounds().top)
            assertTrue(prefs.getInt("ime_floating_y", 0) > 0)
            send(0, 0f, 0f)
            send(1, 1f, 1f)
            assertEquals(1, recordings)
        }
    }

    @Test fun voiceUsesTransparentSurface() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        for (dark in listOf(false, true)) {
            val controls = ImeFloatingControls(context, ImePalette.resolve(dark), {}, {})
            val color = (controls.voice.background as android.graphics.drawable.ColorDrawable).color
            assertEquals(android.graphics.Color.TRANSPARENT, color)
        }
    }

    @Test fun compactVoiceRoutesPreviewActionsAndRestoresTheSameTypingView() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); c.getSharedPreferences("openless_ime_ui",0).edit().clear().putString("ime_keyboard_form","Floating").commit()
            val body = View(c); val shell = ImeFlexShell(c, body); c.setContentView(shell); layout(shell)
            val old = shell.touchBounds(); val ui = shell.controls
            val events = mutableListOf<String>()
            val requests = mutableListOf<org.json.JSONObject>()
            ui.dictate = { events.add(it.target.name); requests.add(org.json.JSONObject().also(it::writeTo)) }
            ui.delete = { events.add("delete") }; ui.enter = { events.add("enter") }; ui.phrases = { events.add("phrases") }
            ui.options = { target -> java.util.concurrent.CompletableFuture.completedFuture(listOf(
                if (target == ImeVoiceSlide.Target.POLISH) ImeFloatingChoice("work", "商务") else ImeFloatingChoice("日本語", "日语")
            )) }
            ui.rail.click("语音键盘"); layout(shell)
            assertEquals(View.INVISIBLE, body.visibility); assertTrue(shell.touchBounds().height() < old.height())
            assertEquals(View.GONE, ui.rail.visibility)
            assertEquals(0, ui.rail.height)
            val bar = ui.voice.getChildAt(2) as ViewGroup
            val mic = bar.getChildAt(1) as ImeVoiceButton
            assertTrue(mic.width > 0)
            assertEquals(mic.width, mic.height)
            assertEquals(android.graphics.drawable.GradientDrawable.OVAL,
                (mic.background as android.graphics.drawable.GradientDrawable).shape)
            fun side(i: Int) = (bar.getChildAt(i) as ViewGroup).let { group ->
                (0 until group.childCount).map(group::getChildAt).filter { it.visibility == View.VISIBLE }.map { it.contentDescription }
            }
            fun pick(title: String, name: String) {
                ui.voice.click(title); org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
                assertEquals(View.VISIBLE, ui.voice.getChildAt(1).visibility)
                ui.voice.click(name); assertEquals(View.GONE, ui.voice.getChildAt(1).visibility)
            }
            ui.render("开始",false,false,true,false,null)
            assertEquals(listOf("常用语", "打字键盘"), side(0)); assertEquals(listOf("退格", "回车"), side(2))
            mic.performClick()
            ui.render("实时预览",true,false,false,true,.4f)
            assertEquals("实时预览", ui.voice.contentDescription)
            assertFalse(ui.rail.getChildAt(0).isEnabled)
            // 录音保持三操作：左列常用语/打字键盘保留可见（禁用态 alpha=.4、点击 no-op）
            // 加可点的风格包选择键，右列退格/回车收起、翻译选择键接管。
            assertEquals(listOf("常用语", "打字键盘", "风格包"), side(0)); assertEquals(listOf("翻译"), side(2))
            val leftDisabled = (bar.getChildAt(0) as ViewGroup)
            for (i in 0..1) { assertFalse(leftDisabled.getChildAt(i).isEnabled); assertEquals(.4f, leftDisabled.getChildAt(i).alpha, .001f) }
            val leftEvents = events.toList()
            (bar.getChildAt(0) as ViewGroup).getChildAt(0).performClick(); (bar.getChildAt(0) as ViewGroup).getChildAt(1).performClick()
            assertEquals(leftEvents, events)
            pick("风格包", "商务"); pick("翻译", "日语")
            ui.render("继续录音",true,false,false,true,.5f)
            assertEquals(listOf("常用语", "打字键盘", "商务"), side(0)); assertEquals(listOf("日语"), side(2))
            mic.performClick(); assertEquals("work", requests.last().getString("styleId"))
            assertEquals("日本語", requests.last().getString("imeTranslationTarget"))
            ui.render("处理中",false,true,false,true,null)
            assertEquals(listOf("常用语", "打字键盘", "商务"), side(0)); assertEquals(listOf("日语"), side(2))
            ui.render("完成",false,false,true,false,null)
            ui.render("再次录音",true,false,false,true,null); ui.voice.click("翻译"); mic.performClick()
            assertFalse(requests.last().has("imeTranslationTarget")); assertFalse(requests.last().has("styleId"))
            ui.render("完成",false,false,true,false,null)
            ui.render("录音",true,false,false,true,null); mic.performClick()
            assertTrue(requests.last().getBoolean("imeFloatingPolish"))
            ui.render("完成",false,false,true,false,null)
            ui.voice.click("退格"); ui.voice.click("回车")
            assertEquals(listOf("POLISH", "TRANSLATE", "TRANSLATE", "POLISH", "delete", "enter"), events)
            ui.voice.click("常用语"); layout(shell); assertEquals("phrases", events.last()); assertEquals(View.VISIBLE, body.visibility)
            ui.rail.click("语音键盘"); layout(shell)
            ui.voice.click("打字键盘"); layout(shell); assertEquals(View.VISIBLE, body.visibility); assertEquals(old, shell.touchBounds())
        }
    }
}
