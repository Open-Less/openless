package com.openless.app

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeDockedSizeEditorTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()

    private fun dp(n: Int) = (n * context.resources.displayMetrics.density).toInt()

    private fun layout(v: View, width: Int = 1080, height: Int = 840) {
        v.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
        v.layout(0, 0, width, height)
    }

    private fun drag(
        owner: View, target: View, fromY: Float, toY: Float, downX: Float = 540f,
    ) {
        fun dispatch(action: Int, y: Float): Boolean {
            val event = MotionEvent.obtain(0, 0, action, downX, y, 0)
            return try { owner.dispatchTouchEvent(event) } finally { event.recycle() }
        }
        dispatch(MotionEvent.ACTION_DOWN, fromY).let { assertTrue("down consumed", it) }
        dispatch(MotionEvent.ACTION_MOVE, toY)
        dispatch(MotionEvent.ACTION_UP, toY)
        target
    }

    // --- Pure overall-height math (bottom edge now resizes the whole keyboard) ---

    @Test fun overallHeightGrowsWhenBottomEdgeDraggedUpAndShrinksWhenPulledDown() {
        val start = OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP
        assertEquals(start + 40, ImeDockedPositionEditor.heightForDrag(start, 40))
        assertEquals(start - 40, ImeDockedPositionEditor.heightForDrag(start, -40))
        assertEquals(start, ImeDockedPositionEditor.heightForDrag(start, 0))
    }

    @Test fun overallHeightClampsToKeyboardBounds() {
        assertEquals(
            OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP,
            ImeDockedPositionEditor.heightForDrag(400, 500),
        )
        assertEquals(
            OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP,
            ImeDockedPositionEditor.heightForDrag(240, -500),
        )
    }

    // --- Translucent scrim (requirement 1) and no outer rectangle (requirement 2) ---

    @Test fun editorBackgroundIsTranslucentNotOpaque() {
        var closed = 0
        val editor = ImeDockedPositionEditor(
            context,
            context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE),
            {},
            { closed++ },
            palette = ImePalette.resolve(false),
        )
        // The editor view itself carries the scrim colour; it must be
        // translucent (alpha < 0xFF) so the keys underneath stay visible.
        assertEquals(ImeDockedPositionEditor.SCRIM_COLOR, (editor.background as? ColorDrawable)?.color)
        assertTrue("scrim must be translucent", Color.alpha(ImeDockedPositionEditor.SCRIM_COLOR) < 0xFF)
        assertTrue("scrim must not be fully transparent", Color.alpha(ImeDockedPositionEditor.SCRIM_COLOR) > 0)
        layout(editor)
        assertEquals(0, closed)
    }

    @Test fun editorDrawLeavesOutsideKeyboardUnpainted() {
        // No outer rectangle: corners just outside the keyboard frame must
        // not carry the accent frame colour.
        val palette = ImePalette.resolve(false)
        val editor = ImeDockedPositionEditor(
            context,
            context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE),
            {}, {},
            palette = palette,
        )
        layout(editor)
        val bitmap = android.graphics.Bitmap.createBitmap(editor.width, editor.height, android.graphics.Bitmap.Config.ARGB_8888)
        editor.draw(android.graphics.Canvas(bitmap))
        fun pixel(x: Int, y: Int) = bitmap.getPixel(x.coerceIn(0, editor.width - 1), y.coerceIn(0, editor.height - 1))
        // Top-left corner pixel: scrim only, never the accent frame stroke.
        assertNotEquals(palette.accent, pixel(1, 1))
        bitmap.recycle()
    }

    // --- Four round icon buttons (requirement 3) ---

    @Test fun fourActionsAreSelfDrawnRoundIconButtons() {
        val editor = ImeDockedPositionEditor(
            context,
            context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE),
            {}, {},
            palette = ImePalette.resolve(false),
        )
        layout(editor)
        val ids = listOf(
            "ime-position-cancel" to "取消",
            "ime-position-reset" to "重置",
            "ime-position-move" to "上下拖动移动键盘",
            "ime-position-confirm" to "确定",
        )
        for ((tag, description) in ids) {
            // Self-drawn icons: plain Views, not font-glyph TextViews.
            val button = editor.findViewWithTag<View>(tag)
            assertNotNull("$tag must exist", button)
            assertEquals("$tag is a self-drawn icon view", ActionIconView::class.java, button.javaClass)
            assertEquals("content description for $tag", description, button.contentDescription)
            // Borderless round fill: no background drawable / outline.
            assertNull("$tag must have no rectangular/oval outline background", button.background)
            // Square at the preferred size on a wide screen: a true circle.
            assertEquals("$tag is square", button.width, button.height)
            assertEquals("$tag uses the preferred button size", dp(ImeDockedPositionEditor.ACTION_BUTTON_DP), button.width)
        }
        // No rectangular panel behind the buttons: the action bar itself has
        // no background drawable at all.
        val bar = editor.findViewWithTag<ViewGroup>("ime-position-actions")!!
        assertNull("action bar must have no rectangle background", bar.background)
    }

    // --- Narrow-screen layout: 320dp wide with 64dp inset per side -----------

    @Test fun pureActionButtonSizeFits320dpAtMaximumInset() {
        // 320dp screen, 64dp inset each side, 8dp edge margin each side:
        // available = 320 - 128 - 16 = 176dp for four buttons + three gaps.
        assertEquals(
            ImeDockedPositionEditor.dpToPxRounded(38, 1f),
            ImeDockedPositionEditor.actionButtonSizePx(176, 1f),
        )
        assertEquals(8, ImeDockedPositionEditor.actionGapPx(176, 1f))
        // The full row (floor division, no remainder overflow) fits.
        val size = ImeDockedPositionEditor.actionButtonSizePx(176, 1f)
        val gap = ImeDockedPositionEditor.actionGapPx(176, 1f)
        assertTrue(4 * size + 3 * gap <= 176)
    }

    @Test fun pureActionButtonSizeNeverOverflowsOrOverlaps() {
        // Sweep widths/densities: the row must always fit the available
        // width, buttons must be equal squares, height must cap the size.
        for (density in listOf(1f, 1.5f, 2f, 2.75f, 3f, 4f)) {
            for (widthDp in listOf(0, 40, 100, 176, 192, 320, 1080)) {
                val availPx = ImeDockedPositionEditor.dpToPxRounded(widthDp, density)
                val size = ImeDockedPositionEditor.actionButtonSizePx(availPx, density)
                val gap = ImeDockedPositionEditor.actionGapPx(availPx, density)
                assertTrue(
                    "row fits w=$widthDp d=$density size=$size gap=$gap",
                    if (availPx == 0) size == 0 else 4 * size + 3 * gap <= availPx,
                )
                assertTrue("gap within bounds w=$widthDp d=$density", gap in
                    ImeDockedPositionEditor.dpToPxRounded(ImeDockedPositionEditor.ACTION_GAP_MIN_DP, density)..ImeDockedPositionEditor.dpToPxRounded(ImeDockedPositionEditor.ACTION_GAP_DP, density) || availPx == 0)
            }
        }
        // Height cap keeps buttons circular on short panels.
        assertEquals(20, ImeDockedPositionEditor.actionButtonSizePx(1080, 1f, 20))
        assertEquals(0, ImeDockedPositionEditor.actionButtonSizePx(0, 1f))
        assertEquals(0, ImeDockedPositionEditor.actionButtonSizePx(176, 1f, 0))
    }

    @Test fun dpToPxRoundedRoundsInsteadOfTruncating() {
        // 10dp at 2.75x = 27.5px -> 28 (round), not 27 (truncation).
        assertEquals(28, ImeDockedPositionEditor.dpToPxRounded(10, 2.75f))
        assertEquals(56, ImeDockedPositionEditor.dpToPxRounded(56, 1f))
        assertEquals(0, ImeDockedPositionEditor.dpToPxRounded(0, 3f))
        // Screen dp at 2.75x: 1080px/2.75 = 392.7 -> 393, not 540 via density.toInt().
        assertEquals(393, (1080 / 2.75f).let { kotlin.math.round(it).toInt() })
    }

    @Test fun narrowScreenAtMaxInsetKeepsFourEqualNonOverlappingButtons() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(ImeDockedPositionEditor.SIDE_INSET_KEY, ImeDockedPositionEditor.MAX_SIDE_INSET_DP).commit()
            val editor = ImeDockedPositionEditor(act, prefs, {}, {}, palette = ImePalette.resolve(false))
            act.setContentView(editor)
            val density = act.resources.displayMetrics.density
            val widthPx = ImeDockedPositionEditor.dpToPxRounded(320, density)
            layout(editor, widthPx, ImeDockedPositionEditor.dpToPxRounded(400, density))
            val bar = editor.findViewWithTag<ViewGroup>("ime-position-actions")!!
            val buttons = (0 until bar.childCount).map { bar.getChildAt(it) }
            assertEquals(4, buttons.size)
            // All inside the bar / editor, equal squares, no overlap.
            for (b in buttons) {
                // Child coordinates are relative to the bar.
                assertTrue("button inside bar horizontally", b.left >= 0 && b.right <= bar.width)
                assertTrue("button inside bar vertically", b.top >= 0 && b.bottom <= bar.height)
                assertTrue("bar inside editor", bar.left >= 0 && bar.right <= editor.width)
                assertEquals("equal square buttons", buttons[0].width, b.width)
                assertEquals("equal square buttons", buttons[0].height, b.height)
            }
            for (i in 0 until buttons.size - 1) {
                assertTrue(
                    "buttons $i/${i + 1} must not overlap",
                    buttons[i].right <= buttons[i + 1].left,
                )
            }
            // Shrunk below the preferred 56dp: the old fixed 56dp + 10dp
            // margins row (304dp) could never fit ~176dp of available width.
            assertTrue("buttons shrink on narrow screens", buttons[0].width < dp(ImeDockedPositionEditor.ACTION_BUTTON_DP))
            assertTrue("buttons remain tappable", buttons[0].width >= dp(ImeDockedPositionEditor.ACTION_MIN_BUTTON_DP) - 1)
        }
    }

    @Test fun actionIconsDrawOnlyInsideTheirCircleForDarkAndLight() {
        for (dark in listOf(true, false)) {
            val palette = ImePalette.resolve(dark)
            val editor = ImeDockedPositionEditor(
                context,
                context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE),
                {}, {}, palette = palette,
            )
            layout(editor)
            val bitmap = android.graphics.Bitmap.createBitmap(editor.width, editor.height, android.graphics.Bitmap.Config.ARGB_8888)
            editor.draw(android.graphics.Canvas(bitmap))
            val bar = editor.findViewWithTag<ViewGroup>("ime-position-actions")!!
            for (tag in listOf("ime-position-cancel", "ime-position-reset", "ime-position-move", "ime-position-confirm")) {
                val button = editor.findViewWithTag<View>(tag)!!
                fun pixelAt(fx: Float, fy: Float): Int {
                    // Button coordinates are relative to the bar.
                    val x = (bar.left + button.left + button.width * fx).toInt().coerceIn(0, editor.width - 1)
                    val y = (bar.top + button.top + button.height * fy).toInt().coerceIn(0, editor.height - 1)
                    return bitmap.getPixel(x, y)
                }
                // Centre is painted (fill + icon), bounding-box corners stay
                // the bare translucent scrim: the icon is a circle, no frame.
                assertNotEquals("$tag centre painted dark=$dark", ImeDockedPositionEditor.SCRIM_COLOR, pixelAt(0.5f, 0.5f))
                assertEquals("$tag corner unpainted dark=$dark", ImeDockedPositionEditor.SCRIM_COLOR, pixelAt(0.02f, 0.02f))
            }
            bitmap.recycle()
        }
    }

    @Test fun moveButtonDragPreviewsRaiseAndCancelRestoresIt() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 10).commit()
            var previews = 0
            val editor = ImeDockedPositionEditor(act, prefs, { previews++ }, {}, palette = ImePalette.resolve(true))
            act.setContentView(editor)
            layout(editor)
            val move = editor.findViewWithTag<View>("ime-position-move")!!
            val bounds = android.graphics.Rect(0, 0, move.width, move.height)
            editor.offsetDescendantRectToMyCoords(move, bounds)
            val downY = bounds.exactCenterY()
            fun send(action: Int, y: Float) {
                val event = MotionEvent.obtain(0, 0, action, bounds.exactCenterX(), y, 0)
                try { editor.dispatchTouchEvent(event) } finally { event.recycle() }
            }
            // Drag up 30dp: raise/lift grows by 30, panel height untouched.
            send(MotionEvent.ACTION_DOWN, downY)
            send(MotionEvent.ACTION_MOVE, downY - dp(30).toFloat())
            assertEquals(40, editor.raiseDp)
            send(MotionEvent.ACTION_CANCEL, downY - dp(30).toFloat())
            assertEquals("cancel restores pre-drag raise", 10, editor.raiseDp)
            assertTrue("drag previewed", previews > 0)
            // Drag down past the minimum clamps to the IME raise floor.
            send(MotionEvent.ACTION_DOWN, downY)
            send(MotionEvent.ACTION_MOVE, downY + dp(500).toFloat())
            assertEquals(OpenLessImeService.MIN_KEYBOARD_RAISE_DP, editor.raiseDp)
            send(MotionEvent.ACTION_UP, downY + dp(500).toFloat())
        }
    }

    // --- Bottom drag = overall height, move button = raise (requirement 4) ---

    @Test fun bottomEdgeDragResizesOverallHeightAndLeavesRaiseUnchanged() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, 300)
                .putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 0).commit()
            var closed = 0
            val editor = ImeDockedPositionEditor(act, prefs, {}, { closed++ }, palette = ImePalette.resolve(false))
            act.setContentView(editor)
            layout(editor)
            val bottom = editor.findViewWithTag<View>("ime-position-raise")!!
            val centerY = (bottom.top + bottom.bottom) / 2f + editor.top
            val beforeHeight = editor.panelDp
            val beforeRaise = editor.raiseDp
            // Drag the bottom edge up by 60dp: overall height grows, raise stays.
            drag(editor, bottom, centerY, centerY - dp(60).toFloat())
            assertEquals("bottom drag grows overall height", beforeHeight + 60, editor.panelDp)
            assertEquals("bottom drag must not change raise/lift", beforeRaise, editor.raiseDp)
            // Confirm persists the new overall height, not a raise.
            editor.findViewWithTag<View>("ime-position-confirm")!!.performClick()
            assertEquals(1, closed)
            assertEquals(beforeHeight + 60, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, -1))
            assertEquals(beforeRaise, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, -1))
        }
    }

    @Test fun cancelRestoresPersistedHeightAndRaise() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, 300)
                .putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 20).commit()
            var closed = 0
            val editor = ImeDockedPositionEditor(act, prefs, {}, { closed++ }, palette = ImePalette.resolve(false))
            act.setContentView(editor)
            layout(editor)
            val bottom = editor.findViewWithTag<View>("ime-position-raise")!!
            val centerY = (bottom.top + bottom.bottom) / 2f + editor.top
            drag(editor, bottom, centerY, centerY - dp(50).toFloat())
            assertEquals(350, editor.panelDp)
            editor.findViewWithTag<View>("ime-position-cancel")!!.performClick()
            assertEquals(1, closed)
            assertEquals("cancel rolls back to persisted height", 300, editor.panelDp)
            assertEquals("cancel rolls back to persisted raise", 20, editor.raiseDp)
            assertEquals(300, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, -1))
            assertEquals(20, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, -1))
        }
    }

    @Test fun resetReturnsToDefaultsAndConfirmKeepsThem() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, 380)
                .putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 60).commit()
            var closed = 0
            val editor = ImeDockedPositionEditor(act, prefs, {}, { closed++ }, palette = ImePalette.resolve(false))
            act.setContentView(editor)
            layout(editor)
            editor.findViewWithTag<View>("ime-position-reset")!!.performClick()
            assertEquals(OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP, editor.panelDp)
            assertEquals(OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP, editor.raiseDp)
            assertEquals(0, editor.insetDp)
            editor.findViewWithTag<View>("ime-position-confirm")!!.performClick()
            assertEquals(1, closed)
            // Reset + confirm removes the explicit keys, falling back to defaults.
            assertEquals(OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP))
            assertEquals(0, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 0))
        }
    }

    // --- Regression: editor really runs inside an Activity -----------------
    // Guards the two compile fixes above: the bitmap config must resolve as
    // Bitmap.Config (not android.graphics.Config) and setContentView must
    // be called on a real Activity (the Application context from
    // RuntimeEnvironment has no setContentView).

    @Test fun regressionBitmapUsesBitmapConfigAndLeavesOutsideUnpainted() {
        val palette = ImePalette.resolve(false)
        val editor = ImeDockedPositionEditor(
            context,
            context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE),
            {}, {},
            palette = palette,
        )
        layout(editor)
        val bitmap = android.graphics.Bitmap.createBitmap(
            editor.width.coerceAtLeast(1), editor.height.coerceAtLeast(1),
            android.graphics.Bitmap.Config.ARGB_8888,
        )
        assertEquals(android.graphics.Bitmap.Config.ARGB_8888, bitmap.config)
        editor.draw(android.graphics.Canvas(bitmap))
        assertNotEquals(palette.accent, bitmap.getPixel(1, 1))
        bitmap.recycle()
    }

    @Test fun regressionEditorRunsInActivityAndBottomDragDownShrinksHeight() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val act = owner.get()
            assertTrue(
            "editor test must run on a real Activity",
            act is Activity,
            )
            val prefs = act.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, 300)
                .putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, 10).commit()
            var closed = 0
            val editor = ImeDockedPositionEditor(act, prefs, {}, { closed++ }, palette = ImePalette.resolve(false))
            act.setContentView(editor)
            assertSame(editor, act.findViewById<View>(android.R.id.content).let {
            (it as? ViewGroup)?.getChildAt(0)
            })
            assertSame(act, editor.context)
            layout(editor)
            val bottom = editor.findViewWithTag<View>("ime-position-raise")!!
            val centerY = (bottom.top + bottom.bottom) / 2f + editor.top
            val beforeHeight = editor.panelDp
            val beforeRaise = editor.raiseDp
            assertEquals(300, beforeHeight)
            assertEquals(10, beforeRaise)
            // Drag the bottom edge DOWN by 40dp: overall height shrinks,
            // raise stays (mirror of the up-drag in the test above).
            drag(editor, bottom, centerY, centerY + dp(40).toFloat())
            assertEquals("bottom edge pulled down shrinks overall height", beforeHeight - 40, editor.panelDp)
            assertEquals("raise must stay put on an overall-height drag", beforeRaise, editor.raiseDp)
            editor.findViewWithTag<View>("ime-position-confirm")!!.performClick()
            assertEquals(1, closed)
            assertEquals(beforeHeight - 40, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, -1))
            assertEquals(beforeRaise, prefs.getInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, -1))
            }
            }
            }
