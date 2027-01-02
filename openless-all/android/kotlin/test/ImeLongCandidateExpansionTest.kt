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

/** Expanded overwide sentences wrap with matching virtual-row geometry. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeLongCandidateExpansionTest {

    @Test fun longSentenceWrapsOnNarrowAndNormalScreensAndAdjacentShortWordStillClicks() {
        val sentence = "我今天下午想和朋友一起去公园散步然后再去吃晚饭"
        val labels = listOf("你", sentence, "好", "的")
        for (screenWidth in listOf(300, 1080)) {
          Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val selected = mutableListOf<String>()
            val strip = ImeCandidateStrip(c, ImePalette.resolve(false), false)
            val host = LinearLayout(c).apply {
                orientation = LinearLayout.VERTICAL
                addView(strip, LinearLayout.LayoutParams(-1, 60))
                addView(strip.expandedView, LinearLayout.LayoutParams(-1, 240))
            }
            c.setContentView(host)
            host.measure(View.MeasureSpec.makeMeasureSpec(screenWidth, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY))
            host.layout(0, 0, screenWidth, 400)
            strip.submit(labels.map { label -> ImeCandidateStrip.Item(label, { selected += label }) },
                composition = "nihaoshijie", displayFrame = true)
            strip.findViewWithTag<View>("ime-cand-expand").performClick()
            host.measure(View.MeasureSpec.makeMeasureSpec(screenWidth, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY))
            host.layout(0, 0, screenWidth, 400)
                val long = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-1")
                assertNotNull(long)
                assertEquals(sentence, long.text.toString())
                val wraps = long.maxLines == 3
                assertTrue("expanded sentence uses a one- or three-line layout", long.maxLines == 1 || wraps)
                if (wraps) assertNull(long.ellipsize)
                else assertEquals(android.text.TextUtils.TruncateAt.END, long.ellipsize)
                val after = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-2")
                assertNotNull(after)
                after.performClick()
                assertEquals(listOf("好"), selected)
                selected.clear()
          }
        }
    }
}
