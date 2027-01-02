package com.openless.app

import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import android.graphics.drawable.ColorDrawable
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Uses an isolated preference namespace; never changes the user's IME setup. */
@RunWith(AndroidJUnit4::class)
class ImeResizeToolbarPolishInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private class IsolatedContext(base: Context) : ContextWrapper(base) {
        override fun getSharedPreferences(name: String?, mode: Int): SharedPreferences =
            super.getSharedPreferences("resize_toolbar_acceptance__$name", mode)
    }
    private fun dp(n: Int) = (n * context.resources.displayMetrics.density).toInt()
    private fun layout(v: View, height: Int = dp(700)) {
        val w = context.resources.displayMetrics.widthPixels
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, height)
    }
    private fun service(): OpenLessImeService {
        val service = OpenLessImeService()
        ContextWrapper::class.java.getDeclaredMethod("attachBaseContext", Context::class.java).apply { isAccessible = true }.invoke(service, IsolatedContext(context))
        return service
    }
    @Test fun resizeBothCornersUpdatesKeysAndRestoresSizeWithoutTouchingDockedHeight() = instrumentation.runOnMainSync {
        val service = service(); val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        for (left in listOf(false, true)) {
            prefs.edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_y", 150).commit()
            val keys = ImeStrokePanel(service, ImePalette.resolve(false), service.buildKeyboardHeader(), false, {}, {}, {})
            val shell = wrap.invoke(service, keys) as ImeFlexShell; layout(shell)
            val before = shell.touchBounds(); val originalHeight = before.height()
            val x = if (left) before.left + dp(10).toFloat() else before.right - dp(10).toFloat()
            val y = before.bottom - dp(10).toFloat()
            fun send(action: Int, dx: Float, dy: Float) {
                MotionEvent.obtain(10, 20, action, x + dx, y + dy, 0).also { shell.dispatchTouchEvent(it); it.recycle() }
            }
            send(0, 0f, 0f); send(2, dp(if (left) 30 else -30).toFloat(), -dp(40).toFloat()); layout(shell)
            assertTrue(shell.touchBounds().height() < originalHeight); assertTrue(shell.touchBounds().width() < before.width())
            val host = keys.parent as View
            assertEquals(shell.touchBounds().height().toFloat(), keys.height * host.scaleY, 1f)
            assertEquals(before.top, shell.touchBounds().top)
            assertEquals(if (left) before.right else before.left, if (left) shell.touchBounds().right else shell.touchBounds().left)
            send(1, 0f, 0f); layout(shell)
            val restored = wrap.invoke(service, View(service)) as ImeFlexShell; layout(restored)
            assertEquals(shell.touchBounds().width(), restored.touchBounds().width())
            assertEquals(shell.touchBounds().height(), restored.touchBounds().height())
            assertEquals(300, prefs.getInt("keyboard_height_dp", 300))
        }
    }
    @Test fun toolbarCardsSortPersistAndScrollablePagesHideKeysInBothThemes() = instrumentation.runOnMainSync {
        val c = IsolatedContext(context); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
        for (dark in listOf(false, true)) {
            prefs.edit().clear().commit()
            val palette = ImePalette.resolve(dark)
            val panel = ImeTypingPanel(c, palette, View(c), {}, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            layout(panel, dp(300)); panel.openTool("customize"); layout(panel, dp(300))
            panel.findViewWithTag<View>("ime-toolbar-delete-settings").performClick()
            panel.findViewWithTag<View>("ime-toolbar-option-clipboard").performClick()
            assertNotNull(panel.findViewWithTag<View>("ime-toolbar-slot-clipboard"))
            assertEquals("settings", ImeToolbarConfig.visible(prefs).last())
            assertNotNull(panel.findViewWithTag<View>("ime-toolbar-catalog"))
            layout(panel, dp(300))
            val bitmap = android.graphics.Bitmap.createBitmap(panel.width, panel.height, android.graphics.Bitmap.Config.ARGB_8888)
            panel.draw(android.graphics.Canvas(bitmap))
            c.cacheDir.resolve("ime-toolbar-polished-${if (dark) "dark" else "light"}.png").outputStream().use {
                bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }
            bitmap.recycle()
            panel.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            assertEquals(listOf("polish", "translation", "clipboard"), ImeToolbarConfig.visible(prefs))
            val body = panel.findViewWithTag<ViewGroup>("ime-keyboard-body")
            for (id in listOf("customize", "resize", "modes", "kaomoji")) {
                panel.openTool(id); layout(panel, dp(300))
                // The docked position editor intentionally dims real keys for
                // live preview; replacement list pages must hide them instead.
                if (id == "resize") {
                    assertEquals(View.VISIBLE, body.getChildAt(0).visibility)
                    assertNotNull(panel.findViewWithTag<View>("ime-position-editor"))
                    panel.closeTransientUi(); continue
                }
                assertEquals(id, View.INVISIBLE, body.getChildAt(0).visibility)
                val page = body.getChildAt(body.childCount - 1)
                assertEquals(body.height, page.height); assertEquals(body.width, page.width)
                assertEquals(palette.surface, (page.background as ColorDrawable).color)
                (page as? ViewGroup)?.getChildAt(0)?.scrollTo(0, 10000)
                assertEquals(View.INVISIBLE, body.getChildAt(0).visibility)
                panel.closeTransientUi(); layout(panel, dp(300))
                assertEquals(View.VISIBLE, body.getChildAt(0).visibility)
            }
        }
    }
    @Test fun pinyinExtensionAndNumericGridRenderAndEditOnDevice() = instrumentation.runOnMainSync {
        val c = IsolatedContext(context); c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
        val palette = ImePalette.resolve(false)
        var cursor = -1
        val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {})
        val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {}, onPreeditCursor = { cursor = it; true })
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Return", false)
        panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao", displayFrame = true)
        layout(panel, dp(300))
        val label = panel.findViewWithTag<android.widget.TextView>("ime-cand-preedit")
        val compactSize = label.textSize
        val x = label.paddingLeft + label.layout.getPrimaryHorizontal(2)
        MotionEvent.obtain(10, 20, MotionEvent.ACTION_UP, x, label.height / 2f, 0).also { label.dispatchTouchEvent(it); it.recycle() }
        assertEquals(2, cursor)
        layout(panel, dp(300))
        assertEquals(View.INVISIBLE, header.visibility)
        assertTrue(label.textSize > compactSize)
        assertTrue(panel.findViewWithTag<View>("ime-preedit-pill").width >= panel.width * .97f)
        assertNotNull(panel.findViewWithTag<View>("ime-key-syllable_separator"))
        for ((name, action) in listOf("pinyin" to {}, "numbers" to {
            panel.renderKeyboard(ImeKeyboardLayer.NUMBERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Return", false)
        }, "tools" to {
            panel.submitCandidates(emptyList(), null, displayFrame = true)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Return", false)
            panel.findViewWithTag<View>("ime-toolbar-more").performClick(); Unit
        })) {
            action(); layout(panel, dp(300))
            if (name == "numbers") {
                val bottom = listOf("mode_symbols", "space", "number_0", "mode_numbers", "enter").map { panel.findViewWithTag<View>("ime-key-$it") }
                assertEquals(1, bottom.map { it.top }.distinct().size)
                assertEquals(1, bottom.map { it.bottom }.distinct().size)
                assertEquals(panel.findViewWithTag<View>("ime-key-number_9").bottom.toFloat(), panel.findViewWithTag<View>("ime-key-numeric_symbol_/").bottom.toFloat(), 1f)
            }
            val bitmap = android.graphics.Bitmap.createBitmap(panel.width, panel.height, android.graphics.Bitmap.Config.ARGB_8888)
            panel.draw(android.graphics.Canvas(bitmap))
            c.cacheDir.resolve("ime-seven-$name.png").outputStream().use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        }
    }

    @Test fun raisedBlankMatchesGradientEndpointInBothThemes() = instrumentation.runOnMainSync {
        val service = service(); val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
        for (dark in listOf(false, true)) {
            prefs.edit().clear().putString("theme_mode", if (dark) "dark" else "light").putInt("keyboard_raise_dp", 80).commit()
            val palette = ImePalette.resolve(dark)
            val typing = ImeTypingPanel(service, palette, View(service), {}, {}, { false }, {})
            typing.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            val shell = wrap.invoke(service, typing) as ImeFlexShell; layout(shell)
            val spacer = shell.findViewWithTag<View>("ime-keyboard-raise-spacer")
            assertEquals(palette.gradientEnd, (spacer.background as ColorDrawable).color)
            assertEquals(dp(80), spacer.height)
            typing.openTool("customize"); layout(shell)
            assertEquals(palette.surface, (spacer.background as ColorDrawable).color)
            typing.closeTransientUi(); layout(shell)
            assertEquals(palette.gradientEnd, (spacer.background as ColorDrawable).color)
        }
    }
}
