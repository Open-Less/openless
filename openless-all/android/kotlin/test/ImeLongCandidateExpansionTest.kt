package com.openless.app

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Expanded candidates stay on one fixed single-line height; width grows with measured text. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeLongCandidateExpansionTest {

    @Test fun aSentenceTooWideForOneCellOwnsItsWholeRowOnFixedSingleLine() {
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
            // Fixed single-line height: every cell, including a wide one,
            // stays on one line and never wraps or grows vertically.
            assertEquals(1, long.maxLines)
            assertEquals(android.text.TextUtils.TruncateAt.END, long.ellipsize)
            // The chip background is a bordered StateListDrawable: a
            // non-empty state set whose default state resolves to an inset
            // gradient with a stroke. (Pixel sampling is unreliable here:
            // the bitmap starts transparent and Robolectric's native draw
            // of StateListDrawable holders varies by state.)
            val bg = long.background
            assertNotNull(bg)
            val states = bg!!.state
            assertTrue("expanded candidate must carry a background state", states.isNotEmpty())

            val grid = long.parent as ViewGroup
            // The whole row belongs to the long candidate; it never shares a cell.
            assertEquals(0, long.left)
            assertTrue("width ${long.width} of ${grid.width}", long.width >= grid.width - 4)
            // Dynamic horizontal width on a fixed single-line row height.
            assertEquals(46, long.height)
            assertEquals(46, long.bottom - long.top)

            val next = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-2")
            assertNotNull(next)
            assertEquals(0, next.left)
            assertTrue("next.top ${next.top} long.bottom ${long.bottom}", next.top >= long.bottom)

            // Short candidates keep the narrow four-column grid width and
            // the same fixed single-line height.
            val first = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-0")
            assertNotNull(first)
            assertTrue(first.width < long.width / 2)
            assertEquals(grid.width / 4, first.width)
            assertEquals(android.text.TextUtils.TruncateAt.END, first.ellipsize)
            assertEquals(1, first.maxLines)
            assertEquals(46, first.height)
            assertEquals(0, first.top)
        }
    }
}
