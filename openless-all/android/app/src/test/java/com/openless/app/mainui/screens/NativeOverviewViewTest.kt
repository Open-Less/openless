package com.openless.app.mainui.screens

import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import com.openless.app.mainui.components.MainProductRow
import com.openless.app.mainui.components.MainUiTheme
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.time.LocalDate
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class NativeOverviewViewTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun texts(view: View) = all(view).filterIsInstance<TextView>().map { it.text.toString() }
    private fun activity() = NativeScreenData.overviewActivity(JSONArray().put(JSONObject()
        .put("date", "2026-03-10").put("count", 2).put("chars", 123).put("durationMs", 126000)), LocalDate.of(2026, 3, 10))

    @Test fun independentBindingsNeverInferRetainedCountFromActivityOrRecentHistory() {
        val previous = Locale.getDefault()
        try {
            Locale.setDefault(Locale.US)
            val view = NativeOverviewView(context, {}, {})
            assertEquals(5, texts(view).count { it == "—" })
            assertFalse(all(view).filterIsInstance<Button>().single { it.text == "Last 30 days" }.isEnabled)
            view.bindActivity(activity())
            assertTrue(texts(view).containsAll(listOf("123", "2 min 6 s", "1 min 3 s")))
            assertEquals(1, texts(view).count { it == "—" })
            view.bindRecent(emptyList())
            assertEquals(1, texts(view).count { it == "—" })
            view.bindRetained(17)
            assertTrue(texts(view).contains("17"))
            assertFalse(texts(view).any { it.contains("lifetime", ignoreCase = true) })
            val chart = all(view).filterIsInstance<NativeActivityChart>().single()
            assertTrue(chart.contentDescription.contains("2026-03-10: 2"))
        } finally { Locale.setDefault(previous) }
    }

    @Test fun recentRowsStayBoundedKeepOriginalFallbackAndNavigateOnlyOnTap() {
        var historyTaps = 0
        val detailTaps = mutableListOf<String>()
        val view = NativeOverviewView(context, { historyTaps++ }, { detailTaps += it.id })
        val raw = "a".repeat(199) + "😀suffix"
        view.bindRecent((0..4).map { NativeHistoryRecord("h$it", "timestamp", raw, "", null) })
        val rows = all(view).filterIsInstance<MainProductRow>()
        assertEquals(3, rows.size)
        assertTrue(rows.first().contentDescription.startsWith("a".repeat(199) + "😀"))
        assertEquals(0, historyTaps)
        assertTrue(detailTaps.isEmpty())
        rows[1].performClick()
        assertEquals(listOf("h1"), detailTaps)
        assertEquals(0, historyTaps)
    }

    @Test fun largeFontMetricsStackAndChartCanRedrawTheCachedSnapshot() {
        val config = Configuration(context.resources.configuration).apply { fontScale = 2f }
        val largeContext = context.createConfigurationContext(config)
        val view = NativeOverviewView(largeContext, {}, {})
        val snapshot = activity()
        view.bindActivity(snapshot)
        view.bindRetained(17)
        view.measure(View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
        // Every metric is a vertically stacked cell rather than two columns at 2x font scale.
        val values = all(view).filterIsInstance<TextView>().filter { it.fontFeatureSettings == "tnum" }
        assertEquals(4, values.size)
        val cells = values.map { it.parent as View }
        assertEquals(1, cells.map { it.parent }.distinct().size)
        assertTrue(cells.zipWithNext().all { (first, second) -> first.bottom <= second.top })
        for (value in values) {
            assertTrue(value.height > 0)
            assertEquals(0, value.layout.getEllipsisCount(value.lineCount - 1))
        }
        val chart = NativeActivityChart(context, MainUiTheme.light())
        chart.bind(snapshot.week.points, "Cached week")
        chart.layout(0, 0, 300, 144)
        val bitmap = Bitmap.createBitmap(300, 144, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        repeat(10) { chart.draw(canvas) }
        assertEquals("Cached week", chart.contentDescription)
        assertEquals(2L, snapshot.week.totalCount)
        assertEquals(7, snapshot.week.points.size)
        bitmap.recycle()
    }
}
