package com.openless.app

import android.app.Activity
import android.app.Application
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.view.ViewGroup
import android.view.MotionEvent
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class)
class ImeNavigationAcceptanceTest {
    private fun all(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()

    @Test fun toolsExposeDockedOverlayAndDragsPreviewUntilRelease() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var changes = 0
            val header = ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel = ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{}, onDimensionsChanged={changes++})
            c.setContentView(panel)
            header.findViewWithTag<View>("ime-toolbar-more").performClick()
            val tools = panel.findViewWithTag<View>("ime-tools-panel")
            all(tools).single { it.contentDescription == "键盘大小与位置" }.performClick()
            assertNotNull(panel.findViewWithTag<View>("ime-position-editor"))
            val prefs = c.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            // Geometry (a278size): top edge resizes the panel, move button
            // owns whole-keyboard lift, and the bottom edge moves only the
            // bottom edge at a constant panel+raise sum (absolute top fixed).
            // The handles share one editor, so expectations are cumulative:
            // height drag 300->340, bottom drag 340->380 (340+40, below the
            // 420 ceiling; the ceiling itself is exercised below).
            for ((id, key, expected) in listOf(Triple("height", "keyboard_height_dp", 340), Triple("move", "keyboard_raise_dp", 40), Triple("raise", "keyboard_height_dp", 300))) {
                val handle = panel.findViewWithTag<View>("ime-position-$id")
                val moved = 200f - 40 * c.resources.displayMetrics.density
                val editor = requireNotNull(panel.positionEditor)
                fun send(action: Int, y: Float) = MotionEvent.obtain(0, 1, action, 20f, y, 0).let { handle.dispatchTouchEvent(it); it.recycle() }
                for (end in listOf(MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_UP)) {
                    val baseline = changes
                    send(MotionEvent.ACTION_DOWN, 200f)
                    repeat(12) { send(MotionEvent.ACTION_MOVE, moved) }
                    assertFalse(prefs.contains(key)); assertEquals(baseline + 1, changes)
                    assertEquals(expected, if (id == "move") editor.raiseDp else editor.panelDp)
                    send(end, moved)
                    assertEquals(1f, panel.scaleY, 0f); assertEquals(0f, panel.translationY, 0f)
                }
                assertFalse(prefs.contains(key))
                assertEquals(expected, if (id == "move") editor.raiseDp else editor.panelDp)
                if (id == "raise") {
                    // Bottom edge (constant sum): after the up-drag above the
                    // panel sits at 300 (340-40) and the raise at 80 (40+40).
                    // A huge up-drag joint-clamps at raise=120/panel=260;
                    // a downward drag then walks it back inside the bounds.
                    // The absolute top never moves (panel+raise constant).
                    assertEquals(80, editor.raiseDp)
                    val totalDp = editor.panelDp + editor.raiseDp
                    send(MotionEvent.ACTION_DOWN, 200f)
                    send(MotionEvent.ACTION_MOVE, 200f - 200 * c.resources.displayMetrics.density)
                    assertEquals(260, editor.panelDp)
                    assertEquals(120, editor.raiseDp)
                    assertEquals(totalDp, editor.panelDp + editor.raiseDp)
                    send(MotionEvent.ACTION_UP, 200f - 200 * c.resources.displayMetrics.density)
                    assertEquals(260, editor.panelDp)
                    assertEquals(120, editor.raiseDp)
                    send(MotionEvent.ACTION_DOWN, 200f)
                    send(MotionEvent.ACTION_MOVE, 200f + 40 * c.resources.displayMetrics.density)
                    assertEquals(300, editor.panelDp)
                    assertEquals(80, editor.raiseDp)
                    assertEquals(totalDp, editor.panelDp + editor.raiseDp)
                    send(MotionEvent.ACTION_UP, 200f + 40 * c.resources.displayMetrics.density)
                    assertEquals(300, editor.panelDp)
                    assertEquals(80, editor.raiseDp)
                    assertFalse(prefs.contains("keyboard_height_dp"))
                    assertFalse(prefs.contains("keyboard_raise_dp"))
                }
            }
            assertEquals(1 + 3 * 3 + 2, changes) // open, three preview/rollback/retry cycles, two extra drags
            assertNull(panel.findViewWithTag<View>("ime-position-ime_floating_x"))
            // Cancel restores the persisted snapshot (absent keys stay absent).
            panel.findViewWithTag<View>("ime-position-cancel").performClick()
            assertNull(panel.findViewWithTag<View>("ime-position-editor"))
            assertFalse(prefs.contains("keyboard_height_dp"))
            assertFalse(prefs.contains("keyboard_raise_dp"))
            assertEquals(13, changes)
            // Reopen via the toolbar route, drag via the move button and the
            // bottom edge, then confirm: only clamped height/raise are saved.
            header.findViewWithTag<View>("ime-toolbar-more").performClick()
            val reopenedTools = panel.findViewWithTag<View>("ime-tools-panel")
            all(reopenedTools).single { it.contentDescription == "键盘大小与位置" }.performClick()
            assertNotNull(panel.findViewWithTag<View>("ime-position-editor"))
            val reopened = requireNotNull(panel.positionEditor)
            fun sendTo(handle: View, action: Int, y: Float) = MotionEvent.obtain(0, 1, action, 20f, y, 0).let { handle.dispatchTouchEvent(it); it.recycle() }
            val moveHandle = panel.findViewWithTag<View>("ime-position-move")
            sendTo(moveHandle, MotionEvent.ACTION_DOWN, 200f)
            sendTo(moveHandle, MotionEvent.ACTION_MOVE, 200f - 40 * c.resources.displayMetrics.density)
            assertEquals(40, reopened.raiseDp)
            sendTo(moveHandle, MotionEvent.ACTION_UP, 200f - 40 * c.resources.displayMetrics.density)
            val bottomHandle = panel.findViewWithTag<View>("ime-position-raise")
            // Bottom edge up 40dp at constant sum 340 (300+40): panel 260, raise 80.
            sendTo(bottomHandle, MotionEvent.ACTION_DOWN, 200f)
            sendTo(bottomHandle, MotionEvent.ACTION_MOVE, 200f - 40 * c.resources.displayMetrics.density)
            assertEquals(260, reopened.panelDp)
            assertEquals(80, reopened.raiseDp)
            sendTo(bottomHandle, MotionEvent.ACTION_UP, 200f - 40 * c.resources.displayMetrics.density)
            assertFalse(prefs.contains("keyboard_height_dp"))
            assertFalse(prefs.contains("keyboard_raise_dp"))
            panel.findViewWithTag<View>("ime-position-confirm").performClick()
            assertNull(panel.findViewWithTag<View>("ime-position-editor"))
            assertEquals(260, prefs.getInt("keyboard_height_dp", -1))
            assertEquals(80, prefs.getInt("keyboard_raise_dp", -1))
            assertEquals(13 + 1 + 2 + 1, changes) // reopen, move and resize previews, confirm
        }
    }

    @Test fun emojiHasBothBackRoutesEvenFromSymbolsAndWithCandidates() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            lateinit var panel: ImeTypingPanel
            panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{ action ->
                assertEquals(ImeKeyAction.ToggleNumbers, action)
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            },{},{false},{})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.SYMBOLS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{})),"ni")
            repeat(2) { route ->
                panel.openTool("kaomoji")
                val emoji=panel.findViewWithTag<View>("ime-kaomoji-panel")
                assertNotNull(emoji)
                val more=header.findViewWithTag<View>("ime-toolbar-more")
                assertEquals("收起面板",more.contentDescription)
                assertTrue(more.isShown)
                assertEquals(View.GONE, header.findViewWithTag<View>("ime-toolbar-hide").visibility)
                // No full-width symbol shortcut row may cover the header.
                assertEquals(View.GONE,panel.findViewWithTag<View>("ime-symbol-shortcuts").visibility)
                val back=all(emoji).single { it.contentDescription == "返回" }
                assertTrue(back.isShown)
                if(route==0) more.performClick() else back.performClick()
                assertNull(panel.findViewWithTag<View>("ime-kaomoji-panel"))
                assertEquals("OpenLess 工具",more.contentDescription)
            }
        }
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun squareBrandRendersDarkMarkAndBlueDashNotWhiteWordmarkInBothThemes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            for(dark in listOf(false,true)) {
                val whiteWordmark=Bitmap.createBitmap(300,60,Bitmap.Config.ARGB_8888).apply { eraseColor(Color.WHITE) }
                val header=ImeKeyboardHeader(c,ImePalette.resolve(dark),View(c),whiteWordmark,{},{},{},{})
                c.setContentView(header)
                header.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(150,View.MeasureSpec.EXACTLY))
                header.layout(0,0,1080,150)
                val logo=header.findViewWithTag<View>("ime-toolbar-more")
                assertEquals(logo.width,logo.height)
                val rendered=Bitmap.createBitmap(logo.width,logo.height,Bitmap.Config.ARGB_8888)
                logo.draw(Canvas(rendered))
                val pixels=IntArray(logo.width*logo.height)
                rendered.getPixels(pixels,0,logo.width,0,0,logo.width,logo.height)
                assertTrue("dark OpenLess ring",pixels.count { Color.alpha(it)>200 && Color.red(it)<100 && Color.green(it)<110 && Color.blue(it)<130 }>100)
                assertTrue("blue OpenLess dash",pixels.count { Color.alpha(it)>200 && Color.blue(it)>180 && Color.blue(it)>Color.red(it)+50 }>20)
                header.setPanelExpanded(true)
                assertEquals("收起面板",logo.contentDescription)
            }
        }
    }
}
