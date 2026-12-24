package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeDockedPositionEditorTest {
    private fun layout(view: View) {
        view.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, 1080, 900)
    }
    private fun drag(view: View, delta: Float) {
        for ((action, y) in listOf(MotionEvent.ACTION_DOWN to 500f, MotionEvent.ACTION_MOVE to 500f + delta, MotionEvent.ACTION_UP to 500f + delta)) {
            MotionEvent.obtain(0, 1, action, 10f, y, 0).also { view.dispatchTouchEvent(it); it.recycle() }
        }
    }
    // Height semantics: the bottom edge (ime-position-raise) now resizes the
    // overall keyboard height just like the top edge, and the raise/lift is
    // owned by the move button (ime-position-move) instead.
    private fun dragMove(editor: View, delta: Float) {
        drag(editor.findViewWithTag<View>("ime-position-move"), delta)
    }
    @Test fun onlyDockedSettingsChangeAndCancelRestoresSnapshotIncludingAbsentKeys() {
        for (stored in listOf(false, true)) Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putInt("ime_floating_width_dp", 310).putInt("ime_floating_height_dp", 360)
                .putInt("ime_floating_x", 72).putInt("ime_floating_y", 88).apply()
            if (stored) prefs.edit().putInt("keyboard_height_dp", 350).putInt("keyboard_raise_dp", 40).apply()
            val before = prefs.all.toMap()
            var previews = 0; var closed = 0
            val editor = ImeDockedPositionEditor(c, prefs, { previews++ }, { closed++ })
            c.setContentView(editor); layout(editor)
            drag(editor.findViewWithTag("ime-position-height"), -10000f)
            assertEquals(420, editor.panelDp)
            dragMove(editor, -10000f)
            assertEquals(120, editor.raiseDp)
            assertEquals(before, prefs.all)
            assertEquals(2, previews)
            // Bottom edge = overall height now: it clamps to the same height
            // bound and must not touch the raise owned by the move button.
            drag(editor.findViewWithTag("ime-position-height"), 10000f)
            assertEquals(220, editor.panelDp)
            drag(editor.findViewWithTag("ime-position-raise"), -10000f)
            assertEquals(420, editor.panelDp)
            assertEquals(120, editor.raiseDp)
            drag(editor.findViewWithTag("ime-position-raise"), 10000f)
            assertEquals(220, editor.panelDp)
            assertEquals(120, editor.raiseDp)
            assertEquals(before, prefs.all)
            assertEquals(5, previews)
            editor.findViewWithTag<View>("ime-position-reset").performClick()
            assertEquals(300, editor.panelDp); assertEquals(0, editor.raiseDp)
            editor.findViewWithTag<View>("ime-position-cancel").performClick()
            assertEquals(before, prefs.all); assertEquals(1, closed)
        }
    }
    @Test fun resetRemainsDraftUntilConfirmAndConfirmPersistsOnlyClampedValues() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val prefs = activity.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putInt("keyboard_height_dp", 380).putInt("keyboard_raise_dp", 80)
                .putInt("keyboard_side_inset_dp", 48).apply()
            val before = prefs.all.toMap()
            var previews = 0
            var closed = false
            val editor = ImeDockedPositionEditor(activity, prefs, { previews++ }, { closed = true })
            activity.setContentView(editor); layout(editor)

            editor.findViewWithTag<View>("ime-position-reset").performClick()
            assertEquals(300, editor.panelDp)
            assertEquals(0, editor.raiseDp)
            assertEquals(0, editor.insetDp)
            assertEquals("reset must remain a preview", before, prefs.all)

            drag(editor.findViewWithTag("ime-position-height"), -10000f)
            dragMove(editor, -10000f)
            assertEquals(420, editor.panelDp)
            assertEquals(120, editor.raiseDp)
            assertEquals("preview changes must not reach IME preferences", before, prefs.all)
            assertTrue(previews >= 3)
            // Bottom edge path (overall height, bounds + confirm) -- see above.
            drag(editor.findViewWithTag("ime-position-raise"), 10000f)
            assertEquals(220, editor.panelDp)
            assertEquals(120, editor.raiseDp)
            assertEquals("preview changes must not reach IME preferences", before, prefs.all)
            drag(editor.findViewWithTag("ime-position-raise"), -10000f)
            assertEquals(420, editor.panelDp)
            assertEquals(120, editor.raiseDp)
            assertEquals("preview changes must not reach IME preferences", before, prefs.all)

            editor.findViewWithTag<View>("ime-position-confirm").performClick()
            assertTrue(closed)
            assertEquals(420, prefs.getInt("keyboard_height_dp", 0))
            assertEquals(120, prefs.getInt("keyboard_raise_dp", 0))
            assertFalse(prefs.contains("keyboard_side_inset_dp"))
        }
    }

    @Test fun actualToolbarResizeRouteOpensEditorWithoutTypingOrPersistingPreview() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().clear().putInt("keyboard_height_dp", 260).apply()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = service.onCreateInputView()
        val panel = OpenLessImeService::class.java.getDeclaredField("typingPanel").apply { isAccessible = true }.get(service) as ImeTypingPanel
        val before = prefs.all.toMap()

        panel.openTool("resize")
        layout(root)
        val editor = panel.findViewWithTag<View>("ime-position-editor")
        assertNotNull(editor)
        assertNotNull(panel.findViewWithTag<View>("ime-position-height"))
        drag(panel.findViewWithTag("ime-position-height"), -60 * service.resources.displayMetrics.density)
        assertEquals(before, prefs.all)
        panel.findViewWithTag<View>("ime-position-cancel").performClick()
        assertEquals(before, prefs.all)
        assertNull(panel.findViewWithTag<View>("ime-position-editor"))
    }

    @Test fun sideDragMovesBothEdgesAndCancelRestoresAbsentInset() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val prefs = activity.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().apply()
            val editor = ImeDockedPositionEditor(activity, prefs, {}, {})
            activity.setContentView(editor); layout(editor)
            val left = editor.findViewWithTag<View>("ime-position-left")
            val right = editor.findViewWithTag<View>("ime-position-right")
            fun touch(action: Int, x: Float) {
                val event = MotionEvent.obtain(0, 1, action, x, 450f, 0)
                try { left.dispatchTouchEvent(event) } finally { event.recycle() }
            }
            val inset = 32 * activity.resources.displayMetrics.density
            touch(MotionEvent.ACTION_DOWN, 0f)
            touch(MotionEvent.ACTION_MOVE, inset)
            assertEquals(inset.toInt(), left.left)
            assertEquals(editor.width - left.left, right.right)
            touch(MotionEvent.ACTION_UP, inset)
            assertEquals(32, editor.insetDp)
            assertFalse(prefs.contains("keyboard_side_inset_dp"))
            editor.findViewWithTag<View>("ime-position-cancel").performClick()
            assertFalse(prefs.contains("keyboard_side_inset_dp"))
            assertEquals(0, left.left)
            assertEquals(editor.width, right.right)
        }
    }
    @Test fun confirmRetainsLiveDimensionsAndLowerLimitsClamp() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putInt("keyboard_raise_dp", 80).apply()
            var closed = false
            val editor = ImeDockedPositionEditor(c, prefs, {}, { closed = true })
            c.setContentView(editor); layout(editor)
            drag(editor.findViewWithTag("ime-position-height"), 10000f)
            dragMove(editor, 10000f)
            assertEquals(220, editor.panelDp)
            assertEquals(0, editor.raiseDp)
            // Bottom edge shrinks overall height to the same lower limit and
            // leaves the move-button raise alone.
            drag(editor.findViewWithTag("ime-position-raise"), 10000f)
            assertEquals(220, editor.panelDp)
            assertEquals(0, editor.raiseDp)
            editor.findViewWithTag<View>("ime-position-confirm").performClick()
            assertTrue(closed); assertEquals(220, OpenLessImeService.panelHeightDp(c)); assertEquals(0, OpenLessImeService.raiseHeightDp(c))
        }
    }
    // Regression: move-button raise bounds + cancel/confirm, and shared
    // height clamping between the top and bottom edges.
    @Test fun moveButtonRaiseClampsAndCancelConfirmRoundTrip() {
        assertEquals(120, ImeDockedPositionEditor.raiseForDrag(0, 500))
        assertEquals(0, ImeDockedPositionEditor.raiseForDrag(80, -500))
        assertEquals(40, ImeDockedPositionEditor.raiseForDrag(0, 40))
        assertEquals(420, ImeDockedPositionEditor.heightForDrag(300, 500))
        assertEquals(220, ImeDockedPositionEditor.heightForDrag(300, -500))
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putInt("keyboard_height_dp", 300).putInt("keyboard_raise_dp", 20).apply()
            var closed = 0
            val editor = ImeDockedPositionEditor(c, prefs, {}, { closed++ })
            c.setContentView(editor); layout(editor)
            dragMove(editor, -10000f)
            assertEquals(120, editor.raiseDp)
            assertEquals(300, editor.panelDp)
            dragMove(editor, 10000f)
            assertEquals(0, editor.raiseDp)
            dragMove(editor, -10000f)
            assertEquals(120, editor.raiseDp)
            // Cancel restores the persisted raise and touches nothing on disk.
            editor.findViewWithTag<View>("ime-position-cancel").performClick()
            assertEquals(1, closed)
            assertEquals(20, editor.raiseDp)
            assertEquals(300, editor.panelDp)
            assertEquals(20, prefs.getInt("keyboard_raise_dp", -1))
            assertEquals(300, prefs.getInt("keyboard_height_dp", -1))
            // Confirm via the bottom edge (overall height) persists height only.
            drag(editor.findViewWithTag("ime-position-raise"), -10000f)
            assertEquals(420, editor.panelDp)
            assertEquals(20, editor.raiseDp)
            editor.findViewWithTag<View>("ime-position-confirm").performClick()
            assertEquals(2, closed)
            assertEquals(420, prefs.getInt("keyboard_height_dp", -1))
            assertEquals(20, prefs.getInt("keyboard_raise_dp", -1))
        }
    }
    @Test fun realServicePreviewsEveryMoveWithoutReplacingGestureOwnerAndFloatingHasNoDockedSpacer() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().clear().apply()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = service.onCreateInputView()
        fun field(name: String) = OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.get(service)
        val panel = field("typingPanel") as ImeTypingPanel
        panel.openTool("resize"); layout(root)
        val before = panel.height
        val handle = panel.findViewWithTag<View>("ime-position-height")
        drag(handle, -40 * service.resources.displayMetrics.density)
        layout(root)
        assertSame(panel, field("typingPanel"))
        assertTrue(panel.height > before)
        assertNotNull(panel.findViewWithTag<View>("ime-position-editor"))
        panel.findViewWithTag<View>("ime-position-cancel").performClick(); layout(root)
        assertEquals(before, panel.height)
        prefs.edit().putInt("keyboard_raise_dp", 80).putString("ime_keyboard_form", "Floating").apply()
        // The service is not attached in this fixture, so make a fresh shell.
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        val shell = wrap.invoke(service, View(service)) as ImeFlexShell
        layout(shell)
        assertEquals(View.GONE, shell.findViewWithTag<View>("ime-keyboard-raise-spacer").visibility)
    }
    @Test fun floatingKeepsItsFormAndDockedEditorKeepsRealKeysVisibleUnderDimOverlay() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_width_dp", 280).apply()
            val p = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            c.setContentView(p); p.setKeyboardForm(ImeKeyboardForm.Floating)
            p.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            p.openTool("resize"); layout(p)
            assertEquals("Floating", prefs.getString("ime_keyboard_form", ""))
            assertNull(p.positionEditor)
            prefs.edit().putString("ime_keyboard_form", "Normal").apply()
            p.setKeyboardForm(ImeKeyboardForm.Normal)
            p.openTool("resize"); layout(p)
            assertEquals(280, prefs.getInt("ime_floating_width_dp", 0))
            val body = p.findViewWithTag<ViewGroup>("ime-keyboard-body")
            val editor = p.findViewWithTag<View>("ime-position-editor")
            assertTrue(editor is ImeDockedPositionEditor)
            assertEquals(View.VISIBLE, body.getChildAt(0).visibility)
            assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, body.getChildAt(0).importantForAccessibility)
            assertTrue(Color.alpha((editor.background as ColorDrawable).color) in 1..254)
            assertEquals(p.width, editor.width); assertEquals(p.height, editor.height)
            editor.findViewWithTag<View>("ime-position-confirm").performClick()
            assertNull(p.findViewWithTag<View>("ime-position-editor"))
        }
    }
}
