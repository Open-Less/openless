package com.openless.app

import android.app.Activity
import android.app.Application
import android.text.InputType
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = Application::class)
class ImeClipboardShowResetTest {
    private fun layout(v: View, width: Int = 1080, height: Int = 900) {
        v.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
        v.layout(0, 0, width, height)
    }

    private fun field(target: Any, name: String): Any? {
        var type: Class<*>? = target.javaClass
        while (type != null) {
            val f = runCatching { type.getDeclaredField(name) }.getOrNull()
            if (f != null) {
                f.isAccessible = true
                return f.get(target)
            }
            type = type.superclass
        }
        error("Missing field $name")
    }

    @Test fun clipboardPanelKeepsLeftBackVisibleAndHidesOnlyCloseAndShortcuts() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        service.inputMode = OpenLessImeService.InputMode.CLIPBOARD
        val root = service.onCreateInputView()
        layout(root)
        val header = field(service, "keyboardHeader") as ImeKeyboardHeader
        val back = header.findViewWithTag<View>("ime-toolbar-more")
        assertNotNull(back)
        assertEquals(View.VISIBLE, back.visibility)
        assertEquals(View.GONE, header.findViewWithTag<View>("ime-toolbar-hide").visibility)
        assertNotEquals(View.VISIBLE, header.findViewWithTag<View>("ime-toolbar-fixed-slots").visibility)
        back.performClick()
        assertEquals(OpenLessImeService.InputMode.ENGLISH, service.inputMode)
    }

    @Test fun windowShownAndStartInputViewForceMainKeyboardAndCloseClipboardPanel() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        service.getSharedPreferences("openless_ime_ui", 0).edit().putString("input_mode", "clipboard").commit()
        service.javaClass.getDeclaredMethod("restoreInputMode").apply { isAccessible = true }.invoke(service)
        assertEquals(OpenLessImeService.InputMode.ENGLISH, service.inputMode)
        service.inputMode = OpenLessImeService.InputMode.CLIPBOARD
        service.onCreateInputView()
        assertNotNull(field(service, "clipboardPanel"))
        service.onWindowShown()
        assertEquals(OpenLessImeService.InputMode.ENGLISH, service.inputMode)
        assertNull(field(service, "clipboardPanel"))
        assertNotNull(field(service, "typingPanel"))

        service.inputMode = OpenLessImeService.InputMode.STROKE
        service.onStartInputView(EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT }, false)
        assertEquals(OpenLessImeService.InputMode.ENGLISH, service.inputMode)
        assertNotNull(field(service, "typingPanel"))
        shadowOf(android.os.Looper.getMainLooper()).idle()
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun clipboardRowPreviewEllipsizesOnWholeGraphemeClustersWithoutChangingLogicalText() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val entries = listOf(
                "a".repeat(200) + "👨‍👩‍👧‍👦" + "👍🏽".repeat(80) + "🇨🇳" + "z".repeat(80),
                "😀".repeat(300),
            )
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false, {}, { _, _, _ -> })
            c.setContentView(panel)
            panel.render(1, entries)
            layout(panel, 420, 600)
            for (index in entries.indices) {
                val card = panel.findViewWithTag<TextView>("ime-clip-item-$index")
                assertTrue(card is ImeGraphemePreviewView)
                // The stored/logical text remains the bounded source preview.
                assertEquals(ImeGraphemeText.clipboardPreview(entries[index], 3, 96), card.text.toString())
                val logical = card.text.toString()
                val layout = requireNotNull(card.layout)
                assertTrue(layout.lineCount <= 3)
                for (line in 0 until layout.lineCount) assertEquals(0, layout.getEllipsisCount(line))
                val displayed = layout.text.toString()
                assertTrue(index.toString(), displayed.endsWith("…"))
                assertTrue(displayed.length <= logical.length) // 3-line fit may keep the already-ellipsized logical preview whole
                assertNoBrokenCluster(displayed)
                val prefix = displayed.removeSuffix("…").trimEnd()
                assertEquals(logical.substring(0, prefix.length), prefix)
                assertTrue("cut inside a grapheme cluster", ImeSelectionPolicy.isBoundary(logical, prefix.length))
            }
        }
    }

    private fun assertNoBrokenCluster(value: String) {
        var index = 0
        while (index < value.length) {
            val high = value[index]
            if (high.isHighSurrogate()) {
                assertTrue("lone high surrogate at $index in $value", index + 1 < value.length && value[index + 1].isLowSurrogate())
                index += 2
            } else {
                assertFalse("lone low surrogate at $index in $value", high.isLowSurrogate())
                index++
            }
        }
        assertFalse("dangling ZWJ in $value", value.dropLast(1).endsWith("\u200D"))
    }
}
