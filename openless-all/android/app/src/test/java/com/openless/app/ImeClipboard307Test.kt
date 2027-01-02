package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream

/** Synthetic-data verification: clipboard single-line preview + emoji dedup. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeClipboard307Test {
    private fun layout(v: View, w: Int = 720, h: Int = 900) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }

    private val short = "hello synthetic"
    private val multi = "line one\nline two\nline three ünïcode"
    private val long = "word ".repeat(120).trim() + " natural tail beyond preview"
    private val entries = listOf(short, multi, long)

    @Test fun clipboardPreviewThreeLinesKeepsBreaksEllipsizesLongAndClickCommitsFullText() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var pasted: String? = null
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false,
                { pasted = it }, { _, _, _ -> })
            c.setContentView(panel)
            panel.render(1, entries)
            layout(panel)
            for (i in entries.indices) {
                val row = panel.findViewWithTag<TextView>("ime-clip-item-$i")
                assertNotNull("row $i", row)
                // Three-line cap, original breaks preserved (never collapsed).
                assertEquals(3, row.maxLines)
                assertEquals(ImeGraphemeText.clipboardPreview(entries[i], 3, 96), row.text.toString())
                assertTrue("row $i must show at most 3 lines", requireNotNull(row.layout).lineCount <= 3)
                if (i == 0) {
                    assertEquals(short, row.text.toString())
                    assertEquals(1, row.layout.lineCount)
                }
                if (i == 1) {
                    assertEquals(multi, row.text.toString()) // raw newlines kept
                    assertEquals(listOf("line one", "line two", "line three ünïcode"), row.text.toString().split('\n'))
                }
                if (i == 2) {
                    assertTrue(row.text.toString().endsWith("\u2026"))
                    val displayed = row.layout.text.toString()
                    assertTrue("long preview ellipsized: $displayed", displayed.endsWith("\u2026"))
                    assertTrue(displayed.length < long.length)
                    assertTrue(row.layout.lineCount <= 3)
                }
                assertTrue(row.performClick())
                assertEquals("click commits full entry $i", entries[i], pasted)
                pasted = null
            }
        }
    }

    @Test fun clipboardPreviewBeyondThreeLinesEllipsizesButClickCommitsFullOriginal() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var pasted: String? = null
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false,
                { pasted = it }, { _, _, _ -> })
            c.setContentView(panel)
            val four = "one\ntwo\nthree\nfour SECRET_TAIL"
            panel.render(1, listOf(four))
            layout(panel)
            val row = panel.findViewWithTag<TextView>("ime-clip-item-0")!!
            assertEquals("one\ntwo\nthree\u2026", row.text.toString())
            assertFalse(row.text.toString().contains("SECRET_TAIL"))
            assertTrue(row.layout.lineCount <= 3)
            assertTrue(row.performClick())
            assertEquals(four, pasted)
        }
    }

    @Test fun emojiDedupRemovesExactButPreservesModifierVariantAndCategory() {
        val thumbs = "👍"; val thumbsTone = "👍🏽"; val thumbsDark = "👍🏿"
        val sun = "☀"; val sunVS = "☀️"; val heart = "❤"; val heartVS = "❤️"
        val input = listOf(thumbs, thumbsTone, thumbs, sun, sunVS, sunVS, thumbsDark, heart, heartVS, heart)
        assertEquals(listOf(thumbs, thumbsTone, sun, sunVS, thumbsDark, heart, heartVS),
            ImeKaomojiPanel.dedupeEmojiCategory(input))
        // Cross-category repeat preserved: dedup is per-category only.
        assertEquals(listOf(thumbs), ImeKaomojiPanel.dedupeEmojiCategory(listOf(thumbs, thumbs)))
    }

    @Test fun renderClipboardPanelToBitmapAndWritePng() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false,
                {}, { _, _, _ -> })
            c.setContentView(panel)
            panel.render(1, entries + listOf("😀 synthetic emoji 👍🏽 ☀️ entry"))
            layout(panel, 720, 900)
            val bmp = Bitmap.createBitmap(panel.width, panel.height, Bitmap.Config.ARGB_8888)
            panel.draw(Canvas(bmp))
            val out = ByteArrayOutputStream()
            assertTrue(bmp.compress(Bitmap.CompressFormat.PNG, 100, out))
            assertTrue("png rendered", out.size() > 1000)
        }
    }
}
