package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Color
import android.graphics.Rect
import android.graphics.drawable.ColorDrawable
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.ViewFlipper
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeResizeToolbarPolishTest {
    private fun layout(v: View, w: Int = 1080, h: Int = 1600) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
    private fun event(v: View, action: Int, x: Float, y: Float) {
        MotionEvent.obtain(10, 20, action, x, y, 0).also { v.dispatchTouchEvent(it); it.recycle() }
    }
    private fun panel(c: Activity, dark: Boolean = false): ImeTypingPanel {
        val palette = ImePalette.resolve(dark)
        return ImeTypingPanel(c, palette, ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {}), {}, {}, { false }, {}).also {
            c.setContentView(it); shadowOf(Looper.getMainLooper()).idle()
            it.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            layout(it, h = 900)
        }
    }
    private fun prefs(c: android.content.Context) = c.getSharedPreferences("openless_ime_ui", 0)
    @Test fun insetShrinksOnlyKeysAndZeroReturnsToTheFullViewport() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            prefs(c).edit().clear().putInt("keyboard_side_inset_dp", 32).apply()
            val typing = panel(c)
            val body = typing.findViewWithTag<ViewGroup>("ime-keyboard-body")
            val grid = body.getChildAt(0)
            val inset = (32 * c.resources.displayMetrics.density).toInt()
            assertEquals(inset, grid.left)
            assertEquals(body.width - inset, grid.right)
            typing.openTool("customize"); layout(typing, h = 900)
            val page = body.getChildAt(body.childCount - 1)
            assertEquals(0, page.left); assertEquals(body.width, page.right)
            typing.closeTransientUi()
            prefs(c).edit().putInt("keyboard_side_inset_dp", 0).apply()
            layout(typing, h = 900)
            assertEquals(0, grid.left); assertEquals(body.width, grid.right)
        }
    }
    @Config(qualifiers = "w1080dp-h1600dp-mdpi")
    @Test fun mountedStripDoesNotMoveMainKeyboardOrChangeTheNumberRowBudget() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        prefs(service).edit().clear().putBoolean("ime_number_row", true).apply()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = service.onCreateInputView()
        layout(root)
        val shell = root.findViewWithTag<ImeFlexShell>("ime-flex-shell")
        val panel = requireNotNull(shell.mountedTypingPanel)
        val top = shell.mainKeyboardTop()
        val strip = ImeTypingPanel::class.java.getDeclaredField("aiPanelFrame").apply { isAccessible = true }.get(panel) as View
        strip.layoutParams.height = (ImeToolEditor.HEIGHT_DP * service.resources.displayMetrics.density).toInt()
        strip.visibility = View.VISIBLE
        layout(root)
        assertEquals(top, shell.mainKeyboardTop())
        assertEquals(top - strip.height, shell.touchBounds().top)
        strip.visibility = View.GONE
        for (layer in listOf(ImeKeyboardLayer.NUMBERS, ImeKeyboardLayer.SYMBOLS, ImeKeyboardLayer.LETTERS)) {
            panel.renderKeyboard(layer, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            layout(root)
            assertEquals(top, shell.touchBounds().top)
        }
    }
    @Test fun constrainedStripReclaimsTransparentSpaceBeforeCompressingTheKeys() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        prefs(service).edit().clear().putBoolean("ime_number_row", true).apply()
        service.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = service.onCreateInputView()
        layout(root, h = 422)
        val shell = root.findViewWithTag<ImeFlexShell>("ime-flex-shell")
        val panel = requireNotNull(shell.mountedTypingPanel)
        val before = shell.mainKeyboardTop()
        val strip = ImeTypingPanel::class.java.getDeclaredField("aiPanelFrame").apply { isAccessible = true }.get(panel) as View
        strip.layoutParams.height = (ImeToolEditor.HEIGHT_DP * service.resources.displayMetrics.density).toInt()
        strip.visibility = View.VISIBLE
        layout(root, h = 422)
        assertEquals(maxOf(before, strip.height), shell.mainKeyboardTop())
        assertEquals((before - strip.height).coerceAtLeast(0), shell.touchBounds().top)
        assertEquals(shell.height, shell.touchBounds().bottom)
    }
    @Test fun resizeRouteKeepsNonTypingRendererAndInputMode() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        prefs(service).edit().clear().apply()
        service.inputMode = OpenLessImeService.InputMode.STROKE
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        val header = View(service)
        val renderer = ImeStrokePanel(service, ImePalette.resolve(false), header, false, {}, {}, {})
        val shell = wrap.invoke(service, renderer) as ImeFlexShell
        layout(shell)
        val original = renderer.parent
        service.routeToolbarAction("resize")
        layout(shell)
        assertEquals(OpenLessImeService.InputMode.STROKE, service.inputMode)
        assertSame(original, renderer.parent)
        assertNotNull(shell.positionEditor)
        val first = renderer.findViewWithTag<View>("ime-stroke-key-1")
        fun left(): Int = Rect(0, 0, first.width, first.height).also {
            renderer.offsetDescendantRectToMyCoords(first, it)
        }.left
        val before = left()
        val handle = shell.findViewWithTag<View>("ime-position-left")
        event(handle, MotionEvent.ACTION_DOWN, 0f, 10f)
        event(handle, MotionEvent.ACTION_MOVE, 32f, 10f)
        event(handle, MotionEvent.ACTION_UP, 32f, 10f)
        layout(shell)
        assertTrue(left() > before)
        assertEquals(renderer.width, header.width)
        shell.findViewWithTag<View>("ime-position-cancel").performClick()
        layout(shell)
        assertEquals(before, left())
        assertNull(shell.positionEditor)
    }
    @Test fun floatingRailKeepsVoiceLeftAndDockRightEvenWithCornerTargets() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            prefs(c).edit().clear().putString("ime_keyboard_form", "Floating").apply()
            val shell = ImeFlexShell(c, View(c).apply { minimumHeight = 400 })
            c.setContentView(shell); layout(shell)
            val rail = shell.controls.rail
            assertEquals("voice", rail.getChildAt(0).tag)
            assertEquals("dock", rail.getChildAt(rail.childCount - 1).tag)
            val x = rail.right - 10f; val y = rail.top + 10f
            event(shell, MotionEvent.ACTION_DOWN, x, y)
            event(shell, MotionEvent.ACTION_UP, x, y)
            shadowOf(Looper.getMainLooper()).idle()
            assertFalse(shell.floating)
            assertFalse(prefs(c).contains("ime_floating_width_dp"))
        }
    }
    @Test fun allFourResizeCornersKeepOppositeCornerAndPersist() {
        for (top in listOf(false, true)) for (left in listOf(false, true)) Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            prefs(c).edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_y", 180).apply()
            val content = View(c).apply { minimumHeight = 600 }
            val shell = ImeFlexShell(c, content); c.setContentView(shell); layout(shell)
            var notifications = 0; shell.onBoundsChanged = { notifications++ }
            val before = shell.touchBounds()
            val x = if (left) before.left + 12f else before.right - 12f
            val y = if (top) shell.controls.rail.top + 10f else before.bottom - 10f
            event(shell, MotionEvent.ACTION_DOWN, x, y)
            event(shell, MotionEvent.ACTION_MOVE, x + if (left) 100f else -100f, y + if (top) 120f else -120f)
            layout(shell)
            val during = shell.touchBounds()
            assertTrue(during.width() < before.width()); assertTrue(during.height() < before.height())
            assertEquals(if (top) before.bottom else before.top, if (top) during.bottom else during.top)
            assertEquals(if (left) before.right else before.left, if (left) during.right else during.left)
            assertTrue(notifications > 0)
            event(shell, MotionEvent.ACTION_UP, x, y)
            layout(shell)
            assertTrue(prefs(c).getInt("ime_floating_width_dp", 0) > 0)
            assertTrue(prefs(c).getInt("ime_floating_height_dp", 0) > 0)
            val restored = ImeFlexShell(c, View(c)); layout(restored)
            assertEquals(shell.touchBounds().width(), restored.touchBounds().width())
            assertEquals(shell.touchBounds().height(), restored.touchBounds().height())
            assertTrue(kotlin.math.abs(shell.touchBounds().left - restored.touchBounds().left) <= 3)
        }
    }
    @Test fun resizeClampsExtremeMotionWithNoExtraTouchableArea() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); prefs(c).edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_y", 200).apply()
            val content = View(c).apply { minimumHeight = 600 }; val shell = ImeFlexShell(c, content)
            c.setContentView(shell); layout(shell)
            val r = shell.touchBounds(); event(shell, 0, r.right - 5f, r.bottom - 5f)
            event(shell, 2, -10000f, -10000f); layout(shell)
            assertTrue(shell.touchBounds().width() >= (240 * c.resources.displayMetrics.density).toInt())
            assertTrue(shell.touchBounds().height() >= (220 * c.resources.displayMetrics.density).toInt())
            assertEquals(content.top + (content.height * content.scaleY).toInt(), shell.touchBounds().bottom)
            assertNull(shell.findViewWithTag<View>("ime-floating-resize-rail"))
            event(shell, 2, 10000f, 10000f); layout(shell)
            assertTrue(shell.touchBounds().right <= shell.width); assertTrue(shell.touchBounds().bottom <= shell.height)
            event(shell, 3, 10000f, 10000f); layout(shell)
            assertFalse(prefs(c).contains("ime_floating_width_dp"))
            assertEquals(r, shell.touchBounds())
            // A cancelled stream releases ownership: the next normal tap is not a resize.
            assertFalse(shell.onTouchEvent(MotionEvent.obtain(0, 1, 2, 0f, 0f, 0)))
        }
    }
    @Test fun nonCornerKeyTapsAreNotResizeTargets() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); prefs(c).edit().clear().putString("ime_keyboard_form", "Floating").apply()
            val content = View(c).apply { minimumHeight = 400 }
            val shell = ImeFlexShell(c, content); c.setContentView(shell); layout(shell)
            val r = shell.touchBounds()
            for ((x, y) in listOf(r.exactCenterX() to r.bottom - 5f, r.exactCenterX() to r.exactCenterY())) {
                MotionEvent.obtain(0, 1, MotionEvent.ACTION_DOWN, x, y, 0).also {
                    assertFalse(shell.onInterceptTouchEvent(it)); it.recycle()
                }
            }
            for (corner in listOf("top-left", "top-right", "bottom-left", "bottom-right")) {
                val grip = shell.findViewWithTag<View>("ime-resize-$corner")
                val outer = Rect(r).apply { top = shell.controls.rail.top }
                assertTrue(outer.contains(Rect(grip.left, grip.top, grip.right, grip.bottom)))
                if (corner.startsWith("top")) assertEquals(outer.top, grip.top)
            }
        }
    }
    @Test fun floatingDimensionsNeverChangeDockedSizeAndClampOnRotation() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); prefs(c).edit().clear().putString("ime_keyboard_form", "Floating")
                .putInt("ime_floating_width_dp", 9999).putInt("ime_floating_height_dp", 9999).apply()
            val content = View(c).apply { minimumHeight = 400 }; val shell = ImeFlexShell(c, content)
            c.setContentView(shell); layout(shell, 600, 400)
            assertEquals(600, content.width); assertTrue(shell.touchBounds().bottom <= 400)
            prefs(c).edit().putString("ime_keyboard_form", "Normal").apply(); layout(shell, 1080, 900)
            assertEquals(1080, content.width)
            for (corner in listOf("top-left", "top-right", "bottom-left", "bottom-right"))
                assertEquals(View.GONE, shell.findViewWithTag<View>("ime-resize-$corner").visibility)
        }
    }
    @Test fun toolbarUsesPinnedSlotsGridAndPersistentTapAddRemoveSort() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val p = prefs(c); p.edit().clear().apply()
            var changes = 0
            val editor = ImeToolbarEditor(c, ImePalette.resolve(false), p) { changes++ }
            c.setContentView(editor); layout(editor, h = 700)
            assertNotNull(editor.findViewWithTag<View>("ime-toolbar-slots"))
            val catalog = editor.findViewWithTag<ViewFlipper>("ime-toolbar-catalog")
            assertEquals(2, catalog.childCount)
            assertEquals(0, catalog.displayedChild)
            val dots = editor.getChildAt(editor.childCount - 1) as ViewGroup
            assertTrue(dots.getChildAt(1).performClick())
            assertEquals(1, catalog.displayedChild)
            assertTrue(dots.getChildAt(1).isSelected)
            assertNotNull(catalog.currentView.findViewWithTag<View>("ime-toolbar-option-camera"))
            assertTrue(dots.getChildAt(0).performClick())
            assertEquals(0, catalog.displayedChild)
            editor.findViewWithTag<View>("ime-toolbar-delete-settings").performClick()
            editor.findViewWithTag<View>("ime-toolbar-option-clipboard").performClick()
            assertEquals("settings", ImeToolbarConfig.visible(p).last())
            assertNotNull(editor.findViewWithTag<View>("ime-toolbar-slot-clipboard"))
            assertNull(editor.findViewWithTag<View>("ime-toolbar-move-left"))
            assertNull(editor.findViewWithTag<View>("ime-toolbar-move-right"))
            assertNull(editor.findViewWithTag<View>("ime-toolbar-remove"))
            assertFalse(editor.clipChildren); assertFalse(editor.clipToPadding)
            assertEquals(0, changes)
            editor.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            assertEquals("clipboard", ImeToolbarConfig.visible(p).last())
            assertFalse("voice" in ImeToolbarConfig.visible(p))
            val restored = ImeToolbarEditor(c, ImePalette.resolve(true), p) {}
            assertNotNull(restored.findViewWithTag<View>("ime-toolbar-slot-clipboard"))
            assertNull(restored.findViewWithTag<View>("ime-toolbar-slot-voice"))
            assertEquals(1, changes)
        }
    }
    @Test fun middleSlotSurvivesSaveReopenAndReplacement() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val p = prefs(c)
            p.edit().clear().putString("ime_toolbar_order", "settings,translation,computer,polish").apply()
            fun editor() = ImeToolbarEditor(c, ImePalette.resolve(false), p) {}
            val draft = editor()
            draft.findViewWithTag<View>("ime-toolbar-delete-translation").performClick()
            assertEquals("translation", ImeToolbarConfig.slots(p)[1])
            draft.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            val expected = listOf("settings", null, "computer", "polish")
            assertEquals(expected, ImeToolbarConfig.slots(p))
            val restored = editor()
            val row = restored.findViewWithTag<ImeToolbarSlots>("ime-toolbar-slots")
            assertEquals("ime-toolbar-empty-slot-1", row.getChildAt(1).tag)
            assertEquals("ime-toolbar-slot-computer", row.getChildAt(2).tag)
            val header = ImeKeyboardHeader(c, ImePalette.resolve(false), View(c), null, {}, {}, {}, {})
            val live = header.findViewWithTag<ImeToolbarSlots>("ime-toolbar-fixed-slots")
            assertEquals(View.INVISIBLE, live.getChildAt(1).visibility)
            assertEquals("ime-toolbar-computer", live.getChildAt(2).tag)
            restored.findViewWithTag<View>("ime-toolbar-option-clipboard").performClick()
            restored.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            assertEquals(listOf("settings", "clipboard", "computer", "polish"), ImeToolbarConfig.slots(p))
            p.edit().putString("ime_toolbar_order", "polish,settings,computer,clipboard").apply()
            assertEquals(listOf("polish", "settings", "computer", "clipboard"), ImeToolbarConfig.slots(p))
        }
    }
    @Test fun toolbarLimitIsEnforcedAndCanRecoverAfterRemoval() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val p = prefs(c); p.edit().clear().putString("ime_toolbar_hidden", "").apply()
            val editor = ImeToolbarEditor(c, ImePalette.resolve(false), p) {}; c.setContentView(editor); layout(editor, h = 700)
            val before = ImeToolbarConfig.visible(p); assertEquals(4, before.size)
            editor.findViewWithTag<View>("ime-toolbar-option-system").performClick(); assertEquals(before, ImeToolbarConfig.visible(p))
            editor.findViewWithTag<View>("ime-toolbar-delete-polish").performClick()
            editor.findViewWithTag<View>("ime-toolbar-option-system").performClick()
            editor.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            assertEquals(4, ImeToolbarConfig.visible(p).size); assertEquals("system", ImeToolbarConfig.visible(p).first())
        }
    }
    @Test fun replacementPanelsKeepOpaqueFullViewportAtEveryScrollOffsetInBothThemes() {
        for (dark in listOf(false, true)) Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); prefs(c).edit().clear().apply(); val p = panel(c, dark)
            val body = p.findViewWithTag<ViewGroup>("ime-keyboard-body")
            val grid = body.getChildAt(0)
            for (tool in listOf("customize", "modes", "kaomoji")) {
                p.openTool(tool); layout(p, h = 900)
                assertEquals("$tool must hide keys", View.INVISIBLE, grid.visibility)
                val page = body.getChildAt(body.childCount - 1)
                assertEquals(body.width, page.width); assertEquals(body.height, page.height)
                assertNotNull(page.background)
                assertEquals(255, Color.alpha((page.background as ColorDrawable).color))
                // Force scrolling past both ends: even if Android/OEM overscroll
                // translates the child, there is no visible key layer underneath.
                val child = (page as? ViewGroup)?.getChildAt(0)
                for (scroll in listOf(-200, 0, 10000)) {
                    child?.scrollTo(0, scroll)
                    assertEquals(View.INVISIBLE, grid.visibility)
                    assertEquals(ImePalette.resolve(dark).surface, (body.background as ColorDrawable).color)
                }
                p.closeTransientUi(); layout(p, h = 900); assertEquals(View.VISIBLE, grid.visibility)
            }
        }
    }
    @Test fun serviceResizeChangesActualKeysAndInsetsNotJustOuterBox() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        for (name in listOf("mInputFrame", "mCandidatesFrame")) InputMethodService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, android.widget.FrameLayout(service))
        prefs(service).edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_width_dp", 300).putInt("ime_floating_height_dp", 400).putInt("ime_floating_y", 120).apply()
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        val content = View(service)
        val shell = wrap.invoke(service, content) as ImeFlexShell; layout(shell)
        assertEquals((400 * service.resources.displayMetrics.density).toInt(), shell.touchBounds().height())
        val before = Rect(shell.touchBounds())
        val x = before.right - 5f; val y = before.bottom - 5f
        event(shell, 0, x, y); event(shell, 2, x - 50, y - 80); layout(shell)
        val insets = InputMethodService.Insets(); service.onComputeInsets(insets)
        assertEquals(shell.touchBounds(), insets.touchableRegion.bounds)
        assertTrue(shell.touchBounds().height() < before.height())
        val host = content.parent as View
        assertEquals((content.height * host.scaleY).toInt(), shell.touchBounds().height())
        assertEquals(shell.height, insets.contentTopInsets)
    }
    @Test fun raisedSpacerMatchesKeyboardGradientBottomInLightAndDark() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        for (dark in listOf(false, true)) {
            service.resources.configuration.uiMode = if (dark) android.content.res.Configuration.UI_MODE_NIGHT_YES else android.content.res.Configuration.UI_MODE_NIGHT_NO
            prefs(service).edit().clear().putInt("keyboard_raise_dp", 80).putString("theme_mode", if (dark) "dark" else "light").apply()
            val palette = ImePalette.resolve(dark)
            val typing = ImeTypingPanel(service, palette, View(service), {}, {}, { false }, {})
            typing.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            val shell = wrap.invoke(service, typing) as ImeFlexShell; layout(shell)
            val spacer = shell.findViewWithTag<View>("ime-keyboard-raise-spacer")
            assertEquals(palette.gradientEnd, (spacer.background as ColorDrawable).color)
            assertTrue(spacer.height > 0)
            typing.openTool("customize"); layout(shell)
            assertEquals(palette.surface, (spacer.background as ColorDrawable).color)
            typing.closeTransientUi(); layout(shell)
            assertEquals(palette.gradientEnd, (spacer.background as ColorDrawable).color)
            val solid = wrap.invoke(service, View(service)) as ImeFlexShell; layout(solid)
            assertEquals(palette.surface, (solid.findViewWithTag<View>("ime-keyboard-raise-spacer").background as ColorDrawable).color)
        }
    }
}
