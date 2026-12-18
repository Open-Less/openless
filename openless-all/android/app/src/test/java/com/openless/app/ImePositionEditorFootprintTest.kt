package com.openless.app

import android.app.Application
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * 大小与位置 must be an in-place overlay: entering it, previewing inside it and
 * leaving it may never change the IME window footprint. Deriving the docked
 * headroom from the editor's presence used to grow the window on open and shrink
 * it on close, which is what read on device as the keyboard jumping up from the
 * bottom and then flashing back down.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w400dp-h900dp")
class ImePositionEditorFootprintTest {
    private fun field(o: Any, name: String): Any? = o.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(o)

    /** Window footprint + the key body rectangle, all in IME-window coordinates. */
    private data class Geometry(val window: Int, val shell: Int, val body: Rect)

    private fun layout(root: View): Int {
        root.measure(
            View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY),
        )
        root.layout(0, 0, 400, root.measuredHeight)
        shadowOf(Looper.getMainLooper()).idle()
        return root.measuredHeight
    }

    private fun geometry(service: OpenLessImeService, root: View): Geometry {
        val shell = field(service, "flexShell") as ImeFlexShell
        val panel = field(service, "typingPanel") as ImeTypingPanel
        val window = layout(root)
        return Geometry(window, shell.height, Rect(shell.touchBounds()))
    }

    private fun touch(target: View, action: Int, y: Float) {
        MotionEvent.obtain(0L, 1L, action, 10f, y, 0).also { target.dispatchTouchEvent(it); it.recycle() }
    }

    @Test
    fun enteringAndLeavingTheSizeSheetKeepsOneWindowFootprint() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        service.getSharedPreferences("openless_ime_ui", 0).edit().clear().apply()
        val root = service.onCreateInputView()
        val panel = field(service, "typingPanel") as ImeTypingPanel
        val density = service.resources.displayMetrics.density
        val range = (OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP - OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP) * density

        val closed = geometry(service, root)
        assertNull(panel.findViewWithTag<View>("ime-position-editor"))
        // The whole adjustment range is already reserved above the key body, so
        // the sheet's scaled preview never has to re-ask the window for room.
        assertTrue(closed.shell - closed.body.height() >= range.toInt())

        panel.openTool("resize")
        val opened = geometry(service, root)
        assertNotNull(panel.findViewWithTag<View>("ime-position-editor"))
        assertEquals(closed, opened)

        panel.findViewWithTag<View>("ime-position-confirm").performClick()
        val restored = geometry(service, root)
        assertNull(panel.findViewWithTag<View>("ime-position-editor"))
        assertEquals(closed, restored)
    }

    @Test
    fun heightDragPreviewsInsideTheReservedHeadroomWithoutResizingTheWindow() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().clear().putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP).apply()
        val root = service.onCreateInputView()
        val panel = field(service, "typingPanel") as ImeTypingPanel
        val shell = field(service, "flexShell") as ImeFlexShell
        val density = service.resources.displayMetrics.density
        panel.openTool("resize")
        val opened = geometry(service, root)
        val host = shell.getChildAt(0) as View
        val handle = panel.findViewWithTag<View>("ime-position-height")

        val delta = (OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP - OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP) * density
        touch(handle, MotionEvent.ACTION_DOWN, 500f)
        touch(handle, MotionEvent.ACTION_MOVE, 500f - delta)
        // Only the scale changes: the window and the body keep their footprint.
        // (No measure pass here - it would be the very thing under test.)
        assertEquals(opened.shell, shell.height)
        assertEquals(opened.body, shell.touchBounds())
        assertTrue(host.scaleY > 1f)
        // Even at the maximum height the scaled preview still starts at the
        // window top instead of being clipped out of the reserved headroom.
        val pivot = host.height - OpenLessImeService.raiseHeightPx(service)
        val visualTop = opened.body.top + pivot - pivot * host.scaleY
        assertTrue("preview clipped at $visualTop", visualTop >= -1f)
        assertTrue("headroom over-reserved at $visualTop", visualTop <= 2f)
        touch(handle, MotionEvent.ACTION_CANCEL, 500f - delta)
        assertEquals(opened, geometry(service, root))
    }
}
