package com.openless.app.mainui.screens

import android.content.res.Configuration
import android.view.View
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.time.LocalDate

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class NativeOverviewViewTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun layout(view: View, width: Int) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
    }
    @Test fun heroCardsComeFirstAndMetricsRemainThreeAcrossBeforeTwoByTwoShortcuts() {
        val taps = mutableListOf<Int>()
        val view = NativeOverviewView(context, {}, {}, { taps += it })
        layout(view, 288)
        val pager = view.getChildAt(0) as HorizontalScrollView
        val heroes = pager.getChildAt(0) as ViewGroup
        assertEquals(5, heroes.childCount) // Three logical cards plus identical seam duplicates.
        assertTrue(heroes.width > pager.width)
        val values = all(view).filterIsInstance<TextView>().filter { it.fontFeatureSettings == "tnum" }
        assertEquals(3, values.size)
        val cells = values.map { it.parent as View }
        assertEquals(1, cells.map { it.parent }.distinct().size)
        assertTrue(cells.zipWithNext().all { (a, b) -> a.right <= b.left })
        assertTrue((cells.first().parent as View).top >= pager.bottom)
        val firstGrid = view.getChildAt(view.childCount - 2) as ViewGroup
        val secondGrid = view.getChildAt(view.childCount - 1) as ViewGroup
        assertEquals(2, firstGrid.childCount); assertEquals(2, secondGrid.childCount)
        assertTrue(firstGrid.bottom <= secondGrid.top)
        firstGrid.getChildAt(0).performClick(); secondGrid.getChildAt(1).performClick()
        assertEquals(listOf(0, 3), taps)
    }
    @Test fun cumulativeMetricsUseTheLedgerAndTimeSavedIsExplicitlyEstimated() {
        val today = LocalDate.of(2026, 3, 10)
        fun day(date: String, chars: Long, count: Int) = JSONObject().put("date", date).put("chars", chars).put("count", count).put("durationMs", 60000)
        val data = NativeScreenData.overviewActivity(JSONArray().put(day("2026-01-01", 120, 2))
            .put(day("2026-03-10", 80, 1)).put(day("2026-03-11", 999, 99)), today)
        assertEquals(200L, data.totalChars); assertEquals(3L, data.totalCount)
        assertEquals(3L, data.estimatedSavedMinutes)
        val view = NativeOverviewView(context, {}, {}, {})
        assertEquals(3, all(view).filterIsInstance<TextView>().count { it.text == "—" })
        view.bindActivity(data)
        assertTrue(all(view).filterIsInstance<TextView>().any { it.text == "200" })
        assertTrue(all(view).filterIsInstance<TextView>().any { it.text == "≈3" })
    }
    @Test fun largeFontAndNarrowPortraitDoNotClipMetricsOrRecreateHeroesOnBind() {
        val large = context.createConfigurationContext(Configuration(context.resources.configuration).apply { fontScale = 2f })
        val view = NativeOverviewView(large, {}, {}, {})
        layout(view, 288)
        val heroes = (view.getChildAt(0) as ViewGroup).getChildAt(0) as ViewGroup
        val first = heroes.getChildAt(0)
        view.bindActivity(NativeScreenData.overviewActivity(JSONArray()))
        layout(view, 288)
        assertSame(first, heroes.getChildAt(0))
        all(view).filterIsInstance<TextView>().filter { it.fontFeatureSettings == "tnum" }.forEach {
            assertTrue(it.width > 0); assertTrue(it.height > 0)
            assertTrue(it.right <= (it.parent as View).width)
        }
    }
}
