package com.openless.app

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** An expanded long-sentence candidate is shown in full; it is never elided. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeLongCandidateExpansionTest {

    @Test fun aSentenceTooWideForOneCellOwnsItsWholeRowWithoutEllipsis() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val strip = ImeCandidateStrip(c, ImePalette.resolve(false), false)
            val host = LinearLayout(c).apply {
                orientation = LinearLayout.VERTICAL
                addView(strip, LinearLayout.LayoutParams(-1, 60))
                addView(strip.expandedView, LinearLayout.LayoutParams(-1, 240))
            }
            c.setContentView(host)
            val sentence = "This candidate is a whole long sentence that cannot fit inside a single " +
                "cell of the expanded grid so it takes one entire row and wraps onto several lines " +
                "instead of being shortened with a trailing ellipsis character."
            val labels = listOf("你", sentence, "好", "的")
            strip.submit(labels.map { ImeCandidateStrip.Item(it, {}) }, composition = "nihaoshijie", displayFrame = true)
            strip.findViewWithTag<View>("ime-cand-expand").performClick()
            host.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY))
            host.layout(0, 0, 1080, 400)

            val long = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-1")
            assertNotNull(long)
            assertEquals(sentence, long.text.toString())
            assertNull(long.ellipsize)
            assertTrue(long.maxLines > 1)

            val grid = long.parent as ViewGroup
            // The whole row belongs to the long candidate; it never shares a cell.
            assertEquals(0, long.left)
            assertTrue("width ${long.width} of ${grid.width}", long.width >= grid.width - 4)
            assertTrue("height ${long.height}", long.height > 46)

            val next = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-2")
            assertNotNull(next)
            assertEquals(0, next.left)
            assertTrue("next.top ${next.top} long.bottom ${long.bottom}", next.top >= long.bottom)

            // Short candidates keep the four-column grid.
            val first = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-0")
            assertNotNull(first)
            assertTrue(first.width < long.width / 2)
            assertNull(first.ellipsize)
            assertEquals(46, first.height)
            assertEquals(0, first.top)
        }
    }
}
